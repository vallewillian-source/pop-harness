use poph_desktop_tauri_core::background::{
    ApplyLoginItemDeps, BACKGROUND_ARG, BackgroundMode, BackgroundModeDeps, BackgroundPlatform,
    LoginItemErrorCode, LoginItemSettings, apply_login_item, autostart_file_path,
    login_item_settings_for, macos_launch_agent_path, macos_login_item_enabled_content,
    parse_background_arg, quote_desktop_exec_value, render_autostart_desktop_entry,
    render_macos_launch_agent_plist, render_windows_run_command, resolve_background_exec_path,
    should_hide_on_close, uses_login_item_settings, windows_run_entry_enabled_content,
    windows_run_value_name,
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use poph_desktop_tauri_core::background::{LoginItemQueryDeps, login_item_enabled};
use poph_desktop_tauri_core::settings::ServerKind;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn env_map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect()
}

fn lookup<'a>(map: &'a BTreeMap<String, String>) -> impl Fn(&str) -> Option<String> + 'a {
    move |name: &str| map.get(name).cloned()
}

fn empty_env() -> impl Fn(&str) -> Option<String> {
    |_name: &str| None
}

fn login_deps<'a>(
    platform: BackgroundPlatform,
    enabled: bool,
    env: &'a dyn Fn(&str) -> Option<String>,
) -> ApplyLoginItemDeps<'a> {
    ApplyLoginItemDeps {
        platform,
        enabled,
        home_dir: "/home/test",
        env,
        executable_path: "/opt/pop-harness/pop-harness",
        executable_name: "pop-harness",
        product_name: "POP Harness",
        app_id: "io.example.test",
        set_login_item_settings: None,
        write_autostart_file: None,
        remove_autostart_file: None,
    }
}

#[test]
fn parse_background_arg_detects_flag_and_ignores_others() {
    assert!(parse_background_arg(&["pop-harness", "--background"]));
    assert!(!parse_background_arg(&[
        "pop-harness",
        "--pop-user-data=/tmp/x"
    ]));
    assert!(!parse_background_arg::<&str>(&[]));
}

#[test]
fn should_hide_on_close_table() {
    assert!(should_hide_on_close(Some(ServerKind::Local), true, true));
    assert!(!should_hide_on_close(Some(ServerKind::Local), false, true));
    assert!(!should_hide_on_close(Some(ServerKind::Local), true, false));
    assert!(!should_hide_on_close(Some(ServerKind::Remote), true, true));
    assert!(!should_hide_on_close(None, true, true));
}

#[test]
fn login_item_settings_use_background_arg() {
    assert_eq!(
        login_item_settings_for(true),
        LoginItemSettings {
            open_at_login: true,
            args: vec![BACKGROUND_ARG.to_string()],
        }
    );
    assert_eq!(
        login_item_settings_for(false),
        LoginItemSettings {
            open_at_login: false,
            args: vec![BACKGROUND_ARG.to_string()],
        }
    );
    assert!(uses_login_item_settings(&BackgroundPlatform::Macos));
    assert!(uses_login_item_settings(&BackgroundPlatform::Windows));
    assert!(!uses_login_item_settings(&BackgroundPlatform::Linux));
}

#[test]
fn apply_login_item_sets_login_item_on_macos_and_windows() {
    let env = empty_env();
    let calls: RefCell<Vec<LoginItemSettings>> = RefCell::new(Vec::new());
    let setter = |settings: LoginItemSettings| {
        calls.borrow_mut().push(settings);
        Ok(())
    };
    let mut deps = login_deps(BackgroundPlatform::Macos, true, &env);
    deps.set_login_item_settings = Some(&setter);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert_eq!(
        calls.borrow().as_slice(),
        &[LoginItemSettings {
            open_at_login: true,
            args: vec!["--background".to_string()],
        }]
    );

    calls.borrow_mut().clear();
    let mut deps = login_deps(BackgroundPlatform::Windows, false, &env);
    deps.set_login_item_settings = Some(&setter);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert_eq!(
        calls.borrow().as_slice(),
        &[LoginItemSettings {
            open_at_login: false,
            args: vec!["--background".to_string()],
        }]
    );
}

#[test]
fn apply_login_item_reports_write_failed_when_setter_fails() {
    let env = empty_env();
    let setter = |_settings: LoginItemSettings| Err("denied".to_string());
    let mut deps = login_deps(BackgroundPlatform::Macos, true, &env);
    deps.set_login_item_settings = Some(&setter);
    let result = apply_login_item(&deps);
    assert_eq!(result.error_code(), Some(LoginItemErrorCode::WriteFailed));
}

#[test]
fn apply_login_item_reports_exec_unavailable_for_blank_executable() {
    let env = empty_env();
    let mut deps = login_deps(BackgroundPlatform::Macos, true, &env);
    deps.executable_path = "  ";
    let temp = temp_home("mac-exec-missing");
    deps.home_dir = temp.to_str().expect("utf8 path");
    let result = apply_login_item(&deps);
    assert_eq!(
        result.error_code(),
        Some(LoginItemErrorCode::ExecUnavailable)
    );
    let mut windows = login_deps(BackgroundPlatform::Windows, true, &env);
    windows.executable_path = "";
    let result = apply_login_item(&windows);
    assert_eq!(
        result.error_code(),
        Some(LoginItemErrorCode::ExecUnavailable)
    );
    let _ = fs::remove_dir_all(&temp);
}

fn temp_home(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "poph-tauri-bg-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&root).expect("temp home");
    root
}

#[test]
fn macos_login_item_plist_contains_expected_program_arguments() {
    let args = vec![BACKGROUND_ARG.to_string()];
    let content = render_macos_launch_agent_plist(
        "io.example.test",
        "/Applications/POP Harness.app/Contents/MacOS/pop-harness",
        &args,
    );
    assert!(content.contains("<key>Label</key>"));
    assert!(content.contains("<string>io.example.test</string>"));
    assert!(content.contains("<key>RunAtLoad</key>"));
    assert!(content.contains("<true/>"));
    assert!(
        content.contains(
            "<array><string>/Applications/POP Harness.app/Contents/MacOS/pop-harness</string><string>--background</string></array>"
        )
    );
    assert!(macos_login_item_enabled_content(
        &content,
        "/Applications/POP Harness.app/Contents/MacOS/pop-harness",
        &args
    ));
    assert!(!macos_login_item_enabled_content(&content, "/other", &args));
    assert_eq!(
        macos_launch_agent_path("/Users/ana", "io.example.test", "pop-harness"),
        "/Users/ana/Library/LaunchAgents/io.example.test.plist"
    );
}

#[test]
fn windows_run_entry_contains_quoted_program_and_background_arg() {
    let command = render_windows_run_command(
        "C:\\Program Files\\POP Harness\\pop-harness.exe",
        &[BACKGROUND_ARG.to_string()],
    );
    assert_eq!(
        command,
        "\"C:\\Program Files\\POP Harness\\pop-harness.exe\" --background"
    );
    assert!(windows_run_entry_enabled_content(Some(&command)));
    assert!(!windows_run_entry_enabled_content(Some("other.exe")));
    assert!(!windows_run_entry_enabled_content(None));
    assert_eq!(
        windows_run_value_name("POP Harness", "pop-harness"),
        "POP Harness"
    );
    assert_eq!(windows_run_value_name("", "pop-harness"), "pop-harness");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_login_item_writes_and_removes_launch_agent() {
    let home = temp_home("mac-launch-agent");
    let env = empty_env();
    let executable = "/Applications/POP Harness.app/Contents/MacOS/pop-harness";
    let mut deps = login_deps(BackgroundPlatform::Macos, true, &env);
    deps.home_dir = home.to_str().expect("utf8 path");
    deps.executable_path = executable;
    deps.app_id = "io.example.macos.test";
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    let plist = home
        .join("Library")
        .join("LaunchAgents")
        .join("io.example.macos.test.plist");
    assert!(plist.is_file());
    let content = fs::read_to_string(&plist).expect("plist");
    assert!(content.contains("<string>--background</string>"));
    let query = LoginItemQueryDeps {
        platform: BackgroundPlatform::Macos,
        home_dir: deps.home_dir,
        env: &env,
        executable_path: executable,
        executable_name: deps.executable_name,
        product_name: deps.product_name,
        app_id: deps.app_id,
    };
    assert!(login_item_enabled(&query));
    deps.enabled = false;
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert!(!plist.exists());
    assert!(!login_item_enabled(&query));
    let _ = fs::remove_dir_all(&home);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_login_item_writes_reads_and_removes_run_entry() {
    let env = empty_env();
    let executable = std::env::current_exe().expect("current exe");
    let executable_text = executable.to_string_lossy().into_owned();
    let product_name = format!("POP Harness UNI09 Test {}", std::process::id());
    let cleanup = deps_with_cleanup(&product_name, &env, &executable_text);
    let _ = apply_login_item(&cleanup);
    let mut deps = deps_with_cleanup(&product_name, &env, &executable_text);
    deps.enabled = true;
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    let query = LoginItemQueryDeps {
        platform: BackgroundPlatform::Windows,
        home_dir: deps.home_dir,
        env: &env,
        executable_path: &executable_text,
        executable_name: deps.executable_name,
        product_name: &product_name,
        app_id: deps.app_id,
    };
    assert!(login_item_enabled(&query));
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
        let current_user = RegKey::predef(HKEY_CURRENT_USER);
        let key = current_user
            .open_subkey_with_flags(
                poph_desktop_tauri_core::background::WINDOWS_RUN_KEY,
                KEY_READ,
            )
            .expect("run key");
        let value: String = key.get_value(&product_name).expect("run value");
        assert!(value.contains("--background"));
    }
    deps.enabled = false;
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert!(!login_item_enabled(&query));
}

#[cfg(target_os = "windows")]
fn deps_with_cleanup<'a>(
    product_name: &'a str,
    env: &'a dyn Fn(&str) -> Option<String>,
    executable_path: &'a str,
) -> ApplyLoginItemDeps<'a> {
    ApplyLoginItemDeps {
        platform: BackgroundPlatform::Windows,
        enabled: false,
        home_dir: "/home/test",
        env,
        executable_path,
        executable_name: "pop-harness",
        product_name,
        app_id: "io.example.test",
        set_login_item_settings: None,
        write_autostart_file: None,
        remove_autostart_file: None,
    }
}

#[test]
fn apply_login_item_linux_writes_autostart_with_appimage_path() {
    let env = env_map(&[("APPIMAGE", "/home/test/Applications/pop-harness.AppImage")]);
    let get = lookup(&env);
    let written: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let writer = |path: &str, content: &str| {
        written
            .borrow_mut()
            .push((path.to_string(), content.to_string()));
        Ok(())
    };
    let remove_hook = |_path: &str| Ok(());
    let mut deps = login_deps(BackgroundPlatform::Linux, true, &get);
    deps.executable_path = "/usr/bin/pop-harness";
    deps.write_autostart_file = Some(&writer);
    deps.remove_autostart_file = Some(&remove_hook);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    let entries = written.borrow();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].0,
        "/home/test/.config/autostart/pop-harness.desktop"
    );
    assert!(
        entries[0]
            .1
            .contains("Exec=/home/test/Applications/pop-harness.AppImage --background")
    );
    assert!(entries[0].1.contains("[Desktop Entry]"));
    assert!(entries[0].1.contains("Name=POP Harness"));
}

#[test]
fn apply_login_item_linux_falls_back_to_executable_and_honors_xdg() {
    let env = env_map(&[("XDG_CONFIG_HOME", "/home/test/xdg-config")]);
    let get = lookup(&env);
    let written: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let writer = |path: &str, content: &str| {
        written
            .borrow_mut()
            .push((path.to_string(), content.to_string()));
        Ok(())
    };
    let remove_hook = |_path: &str| Ok(());
    let mut deps = login_deps(BackgroundPlatform::Linux, true, &get);
    deps.write_autostart_file = Some(&writer);
    deps.remove_autostart_file = Some(&remove_hook);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    let entries = written.borrow();
    assert_eq!(
        entries[0].0,
        "/home/test/xdg-config/autostart/pop-harness.desktop"
    );
    assert!(
        entries[0]
            .1
            .contains("Exec=/opt/pop-harness/pop-harness --background")
    );
}

#[test]
fn apply_login_item_linux_removes_entry_when_disabled() {
    let env = empty_env();
    let removed: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let remove_hook = |path: &str| {
        removed.borrow_mut().push(path.to_string());
        Ok(())
    };
    let mut deps = login_deps(BackgroundPlatform::Linux, false, &env);
    deps.remove_autostart_file = Some(&remove_hook);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert_eq!(
        result.autostart_path(),
        Some("/home/test/.config/autostart/pop-harness.desktop")
    );
    assert_eq!(
        removed.borrow().as_slice(),
        &["/home/test/.config/autostart/pop-harness.desktop".to_string()]
    );
}

#[test]
fn apply_login_item_linux_reports_exec_unavailable_for_blank_path() {
    let env = empty_env();
    let writer = |_path: &str, _content: &str| Ok(());
    let remove_hook = |_path: &str| Ok(());
    let mut deps = login_deps(BackgroundPlatform::Linux, true, &env);
    deps.executable_path = "  ";
    deps.write_autostart_file = Some(&writer);
    deps.remove_autostart_file = Some(&remove_hook);
    let result = apply_login_item(&deps);
    assert_eq!(
        result.error_code(),
        Some(LoginItemErrorCode::ExecUnavailable)
    );
}

#[test]
fn apply_login_item_reports_unsupported_platform() {
    let env = empty_env();
    let deps = login_deps(BackgroundPlatform::from_name("freebsd"), true, &env);
    let result = apply_login_item(&deps);
    assert_eq!(
        result.error_code(),
        Some(LoginItemErrorCode::UnsupportedPlatform)
    );
}

#[test]
fn apply_login_item_writes_and_removes_real_files() {
    let root = std::env::temp_dir().join(format!(
        "poph-tauri-bg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&root).expect("temp root");
    let env = env_map(&[
        ("XDG_CONFIG_HOME", root.to_str().expect("utf8 path")),
        ("APPIMAGE", "/home/test/My Apps/pop-harness.AppImage"),
    ]);
    let get = lookup(&env);
    let mut deps = login_deps(BackgroundPlatform::Linux, true, &get);
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    let path = root.join("autostart").join("pop-harness.desktop");
    let content = fs::read_to_string(&path).expect("autostart file");
    assert!(content.contains("Exec=\"/home/test/My Apps/pop-harness.AppImage\" --background"));
    assert!(content.contains("X-GNOME-Autostart-enabled=true"));
    assert!(content.contains("NoDisplay=false"));
    assert!(content.ends_with("NoDisplay=false\n"));
    deps.enabled = false;
    let result = apply_login_item(&deps);
    assert!(result.is_ok());
    assert!(!path.exists());
    let _ = fs::remove_dir_all(&root);
    let rooted = PathBuf::from(&root);
    assert!(!rooted.exists());
}

#[test]
fn autostart_helpers_resolve_appimage_and_executable() {
    let appimage = env_map(&[("APPIMAGE", "/home/test/app.AppImage")]);
    let get_appimage = lookup(&appimage);
    assert_eq!(
        resolve_background_exec_path(&get_appimage, "/usr/bin/pop-harness").as_deref(),
        Some("/home/test/app.AppImage")
    );
    let blank = env_map(&[("APPIMAGE", " ")]);
    let get_blank = lookup(&blank);
    assert_eq!(
        resolve_background_exec_path(&get_blank, "/usr/bin/pop-harness").as_deref(),
        Some("/usr/bin/pop-harness")
    );
    assert_eq!(resolve_background_exec_path(&empty_env(), ""), None);
    assert_eq!(
        autostart_file_path(
            &BackgroundPlatform::Linux,
            "/home/test",
            &empty_env(),
            "pop-harness"
        ),
        "/home/test/.config/autostart/pop-harness.desktop"
    );
    assert_eq!(
        quote_desktop_exec_value("/opt/pop-harness/pop-harness"),
        "/opt/pop-harness/pop-harness"
    );
    assert_eq!(
        quote_desktop_exec_value("/home/test/My Apps/pop-harness"),
        "\"/home/test/My Apps/pop-harness\""
    );
    assert_eq!(
        quote_desktop_exec_value("/home/test/$weird/pop-harness"),
        "\"/home/test/\\$weird/pop-harness\""
    );
    let entry = render_autostart_desktop_entry(
        "POP Harness",
        "/home/test/Applications/pop-harness.AppImage",
    );
    assert!(entry.contains("[Desktop Entry]\nType=Application\n"));
    assert!(entry.contains("Exec=/home/test/Applications/pop-harness.AppImage --background\n"));
}

struct FakeModeState {
    server_kind: Option<ServerKind>,
    keep_running: bool,
    server_active: bool,
    has_window: bool,
    hide: AtomicUsize,
    present: AtomicUsize,
    reopen: AtomicUsize,
    tray: Mutex<Vec<bool>>,
}

struct FakeModeDeps {
    state: Arc<FakeModeState>,
}

impl BackgroundModeDeps for FakeModeDeps {
    fn server_kind(&self) -> Option<ServerKind> {
        self.state.server_kind
    }

    fn is_keep_running(&self) -> bool {
        self.state.keep_running
    }

    fn is_server_active(&self) -> bool {
        self.state.server_active
    }

    fn hide_window(&self) {
        self.state.hide.fetch_add(1, Ordering::SeqCst);
    }

    fn present_window(&self) {
        self.state.present.fetch_add(1, Ordering::SeqCst);
    }

    fn reopen_window(&self) {
        self.state.reopen.fetch_add(1, Ordering::SeqCst);
    }

    fn has_window(&self) -> bool {
        self.state.has_window
    }

    fn sync_tray(&self, visible: bool) {
        self.state.tray.lock().expect("tray").push(visible);
    }
}

fn mode_setup(
    server_kind: Option<ServerKind>,
    keep_running: bool,
    server_active: bool,
    has_window: bool,
) -> (Arc<FakeModeState>, BackgroundMode) {
    let state = Arc::new(FakeModeState {
        server_kind,
        keep_running,
        server_active,
        has_window,
        hide: AtomicUsize::new(0),
        present: AtomicUsize::new(0),
        reopen: AtomicUsize::new(0),
        tray: Mutex::new(Vec::new()),
    });
    let mode = BackgroundMode::new(Arc::new(FakeModeDeps {
        state: state.clone(),
    }));
    (state, mode)
}

#[test]
fn background_mode_hides_window_and_shows_tray_on_close() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), true, true, true);
    assert!(mode.close_interceptor());
    assert_eq!(state.hide.load(Ordering::SeqCst), 1);
    assert!(mode.is_backgrounded());
    assert_eq!(state.tray.lock().expect("tray").as_slice(), &[true]);
}

#[test]
fn background_mode_allows_close_without_keep_running_or_active_server() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), false, true, true);
    assert!(!mode.close_interceptor());
    assert_eq!(state.hide.load(Ordering::SeqCst), 0);
    let (_state, mode) = mode_setup(Some(ServerKind::Remote), true, true, true);
    assert!(!mode.close_interceptor());
    let (_state, mode) = mode_setup(Some(ServerKind::Local), true, false, true);
    assert!(!mode.close_interceptor());
}

#[test]
fn background_mode_presents_window_on_activate_and_second_instance() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), true, true, true);
    assert!(mode.close_interceptor());
    mode.handle_activate();
    assert_eq!(state.present.load(Ordering::SeqCst), 1);
    assert_eq!(state.reopen.load(Ordering::SeqCst), 0);
    assert!(!mode.is_backgrounded());
    mode.handle_second_instance();
    assert_eq!(state.present.load(Ordering::SeqCst), 2);
}

#[test]
fn background_mode_handles_dock_reopen_like_activate() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), true, true, true);
    assert!(mode.close_interceptor());
    assert!(mode.is_backgrounded());
    mode.handle_dock_reopen();
    assert_eq!(state.present.load(Ordering::SeqCst), 1);
    assert_eq!(state.reopen.load(Ordering::SeqCst), 0);
    assert!(!mode.is_backgrounded());
    assert_eq!(state.tray.lock().expect("tray").as_slice(), &[true, true]);
}

#[test]
fn background_mode_reopens_window_when_none_exists() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), true, true, false);
    mode.handle_activate();
    assert_eq!(state.present.load(Ordering::SeqCst), 0);
    assert_eq!(state.reopen.load(Ordering::SeqCst), 1);
}

#[test]
fn background_mode_keeps_tray_visible_while_server_active() {
    let (state, mode) = mode_setup(Some(ServerKind::Local), true, true, true);
    mode.present_or_reopen();
    assert_eq!(state.tray.lock().expect("tray").as_slice(), &[true]);
    let (stopped_state, stopped_mode) = mode_setup(Some(ServerKind::Local), true, false, true);
    stopped_mode.present_or_reopen();
    assert_eq!(
        stopped_state.tray.lock().expect("tray").as_slice(),
        &[false]
    );
}
