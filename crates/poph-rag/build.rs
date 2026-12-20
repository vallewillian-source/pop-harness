use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

const LINUX_SHIM: &str = r#"
typedef __SIZE_TYPE__ poph_size;
typedef __WCHAR_TYPE__ poph_wchar;

extern void *memmove(void *, const void *, poph_size);
extern poph_wchar *wmemmove(poph_wchar *, const poph_wchar *, poph_size);
extern long strtol(const char *, char **, int);
extern long long strtoll(const char *, char **, int);
extern unsigned long strtoul(const char *, char **, int);
extern unsigned long long strtoull(const char *, char **, int);

static void replace_cold(void *self, char *p, poph_size len1, const char *s, poph_size len2, poph_size how_much) {
    (void)self;
    if (len2 && len2 <= len1) memmove(p, s, len2);
    if (how_much && len1 != len2) memmove(p + len2, p + len1, how_much);
    if (len2 > len1) {
        if (s + len2 <= p + len1) memmove(p, s, len2);
        else if (s >= p + len1) {
            const poph_size poff = (poph_size)(s - p) + (len2 - len1);
            memmove(p, p + poff, len2);
        } else {
            const poph_size nleft = (poph_size)((p + len1) - s);
            memmove(p, s, nleft);
            memmove(p + nleft, p + len2, len2 - nleft);
        }
    }
}

static void replace_cold_wide(void *self, poph_wchar *p, poph_size len1, const poph_wchar *s, poph_size len2, poph_size how_much) {
    (void)self;
    if (len2 && len2 <= len1) wmemmove(p, s, len2);
    if (how_much && len1 != len2) wmemmove(p + len2, p + len1, how_much);
    if (len2 > len1) {
        if (s + len2 <= p + len1) wmemmove(p, s, len2);
        else if (s >= p + len1) {
            const poph_size poff = (poph_size)(s - p) + (len2 - len1);
            wmemmove(p, p + poff, len2);
        } else {
            const poph_size nleft = (poph_size)((p + len1) - s);
            wmemmove(p, s, nleft);
            wmemmove(p + nleft, p + len2, len2 - nleft);
        }
    }
}

extern void poph_replace_cold_char(void *, char *, poph_size, const char *, poph_size, poph_size)
    __asm__("_ZNSt7__cxx1112basic_stringIcSt11char_traitsIcESaIcEE15_M_replace_coldEPcmPKcmm");
void poph_replace_cold_char(void *self, char *p, poph_size len1, const char *s, poph_size len2, poph_size how_much) {
    replace_cold(self, p, len1, s, len2, how_much);
}

extern void poph_replace_cold_wide(void *, poph_wchar *, poph_size, const poph_wchar *, poph_size, poph_size)
    __asm__("_ZNSt7__cxx1112basic_stringIwSt11char_traitsIwESaIwEE15_M_replace_coldEPwmPKwmm");
void poph_replace_cold_wide(void *self, poph_wchar *p, poph_size len1, const poph_wchar *s, poph_size len2, poph_size how_much) {
    replace_cold_wide(self, p, len1, s, len2, how_much);
}

long __isoc23_strtol(const char *s, char **end, int base) {
    return strtol(s, end, base);
}

long long __isoc23_strtoll(const char *s, char **end, int base) {
    return strtoll(s, end, base);
}

unsigned long __isoc23_strtoul(const char *s, char **end, int base) {
    return strtoul(s, end, base);
}

unsigned long long __isoc23_strtoull(const char *s, char **end, int base) {
    return strtoull(s, end, base);
}
"#;

const MAC_SHIM: &str = r#"
typedef __SIZE_TYPE__ poph_size;
typedef __UINT32_TYPE__ poph_u32;
typedef __INT32_TYPE__ poph_i32;

extern int sysctlbyname(const char *, void *, poph_size *, void *, poph_size);

static poph_u32 parse_component(const char *text, poph_size *cursor) {
    poph_u32 value = 0;
    while (text[*cursor] >= '0' && text[*cursor] <= '9') {
        value = value * 10 + (poph_u32)(text[*cursor] - '0');
        *cursor += 1;
    }
    if (text[*cursor] == '.') {
        *cursor += 1;
    }
    return value;
}

poph_i32 __isPlatformVersionAtLeast(poph_u32 platform, poph_u32 major, poph_u32 minor, poph_u32 patch) {
    if (platform != 1) {
        return 1;
    }
    char buffer[64];
    poph_size size = sizeof(buffer) - 1;
    buffer[0] = 0;
    if (sysctlbyname("kern.osproductversion", buffer, &size, 0, 0) != 0) {
        return 1;
    }
    buffer[size < sizeof(buffer) ? size : sizeof(buffer) - 1] = 0;
    poph_size cursor = 0;
    const poph_u32 running_major = parse_component(buffer, &cursor);
    const poph_u32 running_minor = parse_component(buffer, &cursor);
    const poph_u32 running_patch = parse_component(buffer, &cursor);
    if (running_major != major) {
        return running_major > major;
    }
    if (running_minor != minor) {
        return running_minor > minor;
    }
    return running_patch >= patch;
}
"#;

fn build_shim(out: &Path, source_text: &str) {
    let source = out.join("poph_compat.c");
    let object = out.join("poph_compat.o");
    let archive = out.join("libpoph_compat.a");
    fs::write(&source, source_text).expect("write the compatibility shim source");
    let compiler = env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let status = Command::new(&compiler)
        .args(["-O2", "-fPIC", "-c", "-o"])
        .arg(&object)
        .arg(&source)
        .status()
        .expect("run the C compiler for the compatibility shim");
    assert!(
        status.success(),
        "the C compiler failed on the compatibility shim"
    );
    let archiver = env::var("AR").unwrap_or_else(|_| "ar".to_owned());
    let status = Command::new(&archiver)
        .args(["crs"])
        .arg(&archive)
        .arg(&object)
        .status()
        .expect("run ar for the compatibility shim");
    assert!(status.success(), "ar failed on the compatibility shim");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static:+whole-archive=poph_compat");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "linux" && target_env == "gnu" {
        let out = std::path::PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        build_shim(&out, LINUX_SHIM);
    } else if target_os == "macos" {
        let out = std::path::PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
        build_shim(&out, MAC_SHIM);
    }
}
