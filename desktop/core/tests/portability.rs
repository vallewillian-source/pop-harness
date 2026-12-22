use poph_desktop_tauri_core::background::BackgroundPlatform;
use poph_desktop_tauri_core::local::paths::ServerPlatform;
use poph_desktop_tauri_core::local::platform::{
    WINDOWS_CREATE_NO_WINDOW, hide_console, hide_console_std, home_dir_for, parse_passwd_home,
    windows_hidden_console_flags, windows_home_dir,
};
use poph_desktop_tauri_core::local::private_fs::{
    PRIVATE_DIR_MODE, ensure_private_dir, windows_per_user_dir,
};
#[cfg(unix)]
use poph_desktop_tauri_core::local::private_fs::{
    PRIVATE_FILE_MODE, open_private_append, open_private_new, set_file_mode, write_file_atomic,
    write_file_with_mode,
};
use poph_desktop_tauri_core::locale::{Locale, detect_locale, resolve_locale, system_locale};
use std::collections::BTreeMap;
use std::fs;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_root(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "poph-portability-{}-{}-{}",
        label,
        std::process::id(),
        serial
    ));
    fs::create_dir_all(&path).expect("temp root");
    path
}

fn env_lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: BTreeMap<String, String> = pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();
    move |name: &str| map.get(name).cloned()
}

fn empty_env() -> impl Fn(&str) -> Option<String> {
    |_name: &str| None
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn private_helper_creates_folders_on_every_platform() {
    let root = temp_root("private-dir");
    let nested = root.join("profile").join("local");
    ensure_private_dir(&nested, PRIVATE_DIR_MODE).expect("create private dir");
    assert!(nested.is_dir());
    #[cfg(unix)]
    assert_eq!(mode_of(&nested), PRIVATE_DIR_MODE);
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn private_helper_enforces_unix_mode_bits() {
    let root = temp_root("private-modes");
    let folder = root.join("nested").join("data");
    ensure_private_dir(&folder, PRIVATE_DIR_MODE).expect("dir");
    assert_eq!(mode_of(&folder), 0o700);
    let atomic = folder.join("state.json");
    write_file_atomic(
        &atomic,
        b"{\"ok\":true}\n",
        PRIVATE_DIR_MODE,
        PRIVATE_FILE_MODE,
    )
    .expect("atomic write");
    assert_eq!(mode_of(&atomic), 0o600);
    assert_eq!(
        fs::read_to_string(&atomic).expect("content"),
        "{\"ok\":true}\n"
    );
    let fresh = folder.join("fresh.bin");
    let mut file = open_private_new(&fresh, PRIVATE_FILE_MODE).expect("new file");
    use std::io::Write;
    file.write_all(b"fresh").expect("write");
    drop(file);
    assert_eq!(mode_of(&fresh), 0o600);
    let appended = folder.join("log.txt");
    let mut log = open_private_append(&appended, PRIVATE_FILE_MODE).expect("append");
    log.write_all(b"line\n").expect("append write");
    drop(log);
    assert_eq!(mode_of(&appended), 0o600);
    let shared = folder.join("autostart.desktop");
    write_file_with_mode(&shared, b"[Desktop Entry]\n", 0o644).expect("write shared");
    assert_eq!(mode_of(&shared), 0o644);
    set_file_mode(&shared, 0o640).expect("set mode");
    assert_eq!(mode_of(&shared), 0o640);
    let names: Vec<String> = fs::read_dir(&folder)
        .expect("dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names.len(), 4);
    assert!(names.iter().all(|name| !name.contains(".tmp-")));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn windows_per_user_folder_paths_follow_the_user_profile() {
    let direct = env_lookup(&[("LOCALAPPDATA", "C:\\Users\\ana\\AppData\\Local")]);
    assert_eq!(
        windows_per_user_dir(false, &direct).as_deref(),
        Some("C:\\Users\\ana\\AppData\\Local")
    );
    let roaming = env_lookup(&[("APPDATA", "C:\\Users\\ana\\AppData\\Roaming")]);
    assert_eq!(
        windows_per_user_dir(true, &roaming).as_deref(),
        Some("C:\\Users\\ana\\AppData\\Roaming")
    );
    let profile = env_lookup(&[("USERPROFILE", "C:\\Users\\ana")]);
    assert_eq!(
        windows_per_user_dir(false, &profile).as_deref(),
        Some("C:\\Users\\ana\\AppData\\Local")
    );
    assert_eq!(
        windows_per_user_dir(true, &profile).as_deref(),
        Some("C:\\Users\\ana\\AppData\\Roaming")
    );
    let drive = env_lookup(&[("HOMEDRIVE", "D:"), ("HOMEPATH", "\\Users\\ana")]);
    assert_eq!(
        windows_per_user_dir(false, &drive).as_deref(),
        Some("D:\\Users\\ana\\AppData\\Local")
    );
    let blank = env_lookup(&[("LOCALAPPDATA", "   "), ("USERPROFILE", "C:\\Users\\ana")]);
    assert_eq!(
        windows_per_user_dir(false, &blank).as_deref(),
        Some("C:\\Users\\ana\\AppData\\Local")
    );
    assert_eq!(windows_per_user_dir(false, &empty_env()), None);
    #[cfg(windows)]
    {
        let resolved = windows_per_user_dir(false, &|name| std::env::var(name).ok());
        assert!(resolved.is_some_and(|value| value.contains(":\\")));
    }
}

#[test]
fn home_directory_resolves_without_home_or_lang() {
    let windows_profile = env_lookup(&[("USERPROFILE", "C:\\Users\\ana")]);
    assert_eq!(
        home_dir_for(ServerPlatform::Windows, &windows_profile).as_deref(),
        Some("C:\\Users\\ana")
    );
    let windows_drive = env_lookup(&[("HOMEDRIVE", "C:"), ("HOMEPATH", "\\Users\\ana")]);
    assert_eq!(
        windows_home_dir(&windows_drive).as_deref(),
        Some("C:\\Users\\ana")
    );
    let windows_home = env_lookup(&[("HOME", "C:\\Users\\ana\\home")]);
    assert_eq!(
        windows_home_dir(&windows_home).as_deref(),
        Some("C:\\Users\\ana\\home")
    );
    let posix_home = env_lookup(&[("HOME", "/home/ana")]);
    assert_eq!(
        home_dir_for(ServerPlatform::Linux, &posix_home).as_deref(),
        Some("/home/ana")
    );
    assert_eq!(
        home_dir_for(ServerPlatform::Macos, &posix_home).as_deref(),
        Some("/home/ana")
    );
    let passwd = "root:x:0:0:root:/root:/bin/sh\nana:x:1000:1000:Ana:/home/ana:/bin/bash\n";
    assert_eq!(
        parse_passwd_home(passwd, 1000).as_deref(),
        Some("/home/ana")
    );
    assert_eq!(parse_passwd_home(passwd, 9999), None);
    let resolver = poph_desktop_tauri_core::background::resolve_home_dir(
        &BackgroundPlatform::Windows,
        &windows_profile,
    );
    assert_eq!(resolver.as_deref(), Some("C:\\Users\\ana"));
    let _ = poph_desktop_tauri_core::settings::system_home_dir();
}

#[test]
fn locale_uses_system_language_without_lang() {
    assert_eq!(detect_locale(&empty_env(), Some("pt-BR")), Locale::PtBr);
    assert_eq!(
        detect_locale(&empty_env(), Some("pt_BR.UTF-8")),
        Locale::PtBr
    );
    assert_eq!(detect_locale(&empty_env(), Some("en-US")), Locale::EnUs);
    assert_eq!(detect_locale(&empty_env(), None), Locale::EnUs);
    let blank = env_lookup(&[("LANG", "  "), ("LC_ALL", "")]);
    assert_eq!(detect_locale(&blank, Some("pt-BR")), Locale::PtBr);
    let env_pt = env_lookup(&[("LANG", "pt_BR.UTF-8")]);
    assert_eq!(detect_locale(&env_pt, Some("en-US")), Locale::PtBr);
    let lc_all = env_lookup(&[("LC_ALL", "en-US"), ("LANG", "pt-BR")]);
    assert_eq!(detect_locale(&lc_all, None), Locale::EnUs);
    let language = env_lookup(&[("LANGUAGE", "pt-BR:en")]);
    assert_eq!(detect_locale(&language, None), Locale::PtBr);
    assert_eq!(resolve_locale("pt_BR"), Locale::PtBr);
    assert!(matches!(system_locale(), Locale::EnUs | Locale::PtBr));
}

#[test]
fn windows_hidden_console_flag_is_constructed() {
    assert_eq!(WINDOWS_CREATE_NO_WINDOW, 0x0800_0000);
    assert_eq!(windows_hidden_console_flags(), 0x0800_0000);
    let mut tokio_command = tokio::process::Command::new("poph");
    tokio_command.arg("--version");
    hide_console(&mut tokio_command);
    let mut std_command = Command::new("poph");
    std_command.arg("--version");
    hide_console_std(&mut std_command);
}

#[test]
#[allow(clippy::zombie_processes)]
fn closed_stdin_stops_the_server_on_this_platform() {
    let root = temp_root("closed-stdin");
    let trace_path = root.join("trace.jsonl");
    let mut command = Command::new(env!("CARGO_BIN_EXE_fake-serve"));
    command
        .args(["serve", "--stop-on-stdin-eof"])
        .env(
            "FAKE_SERVE_TRACE",
            trace_path.to_string_lossy().into_owned(),
        )
        .env("FAKE_SERVE_PORT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    hide_console_std(&mut command);
    let mut child = command.spawn().expect("spawn fake server");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut listening = false;
    while Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(&trace_path)
            && text.contains("\"listen\"")
        {
            listening = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !listening {
        let _ = child.kill();
        let _ = child.wait();
        panic!("fake server did not start");
    }
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut status = None;
    while Instant::now() < deadline {
        match child.try_wait().expect("try_wait") {
            Some(value) => {
                status = Some(value);
                break;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("fake server did not stop after stdin closed");
    }
    let status = status.expect("exit status");
    assert!(status.success());
    let trace = fs::read_to_string(&trace_path).expect("trace");
    assert!(trace.contains("\"stdin-eof\""));
    assert!(trace.contains("\"shutdown\""));
    let _ = fs::remove_dir_all(&root);
}
