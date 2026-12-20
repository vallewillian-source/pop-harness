use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

const SHIM: &str = r#"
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

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=CC");
    println!("cargo:rerun-if-env-changed=AR");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "linux" || target_env != "gnu" {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let source = out.join("poph_compat.c");
    let object = out.join("poph_compat.o");
    let archive = out.join("libpoph_compat.a");
    fs::write(&source, SHIM).expect("write the compatibility shim source");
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
