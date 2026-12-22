use poph_desktop_tauri_core::background::BackgroundPlatform;
use poph_desktop_tauri_core::downloads::{
    DOWNLOADS_DIR_NAME, resolve_download_dir_for, saved_notice_for, unique_download_path,
};
use poph_desktop_tauri_core::local::paths::ServerPlatform;
use poph_desktop_tauri_core::menu::{
    MENU_ID_CHANGE_SERVER, MENU_ID_FORCE_RELOAD, MENU_ID_FULLSCREEN, MENU_ID_LOCAL_SERVER,
    MENU_ID_MINIMIZE, MENU_ID_QUIT, MENU_ID_RELOAD, MENU_ID_ZOOM_IN, MENU_ID_ZOOM_OUT,
    MENU_ID_ZOOM_RESET, MenuEntry, accelerator_for, accelerator_for_platform, build_menu_model,
    edit_shortcut_plan, edit_shortcut_roles,
};
use poph_desktop_tauri_core::opener::{open_command, uses_shell};
use poph_desktop_tauri_core::product::{ProductProfile, ProductServerConfig};
use poph_desktop_tauri_core::single_instance::{AcquireOutcome, acquire};
use poph_desktop_tauri_core::tray::{
    DEFAULT_TRAY_LABELS, MENU_LOCAL_SERVER_ID, MENU_OPEN_ID, MENU_QUIT_ID, TRAY_ID, TrayAction,
    TrayActionHandler, action_for_menu_id, dispatch_tray_action, resolve_tray_icon_path,
    tray_config, tray_menu_items, tray_should_be_visible, tray_tooltip,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_root(label: &str) -> PathBuf {
    let serial = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "poph-os-integration-{label}-{}-{serial}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp root");
    path
}

fn profile(server: ProductServerConfig) -> ProductProfile {
    ProductProfile {
        schema: 1,
        id: "test-profile".to_string(),
        app_id: "io.example.test".to_string(),
        product_name: "POP Harness".to_string(),
        executable_name: "pop-harness".to_string(),
        description: "Test profile".to_string(),
        linux_category: "Utility".to_string(),
        server,
    }
}

fn prompt_profile() -> ProductProfile {
    profile(ProductServerConfig::Prompt { local: Some(true) })
}

#[test]
fn opener_builds_direct_commands_without_a_shell_on_every_platform() {
    let linux = open_command(ServerPlatform::Linux, "https://example.test/a");
    assert_eq!(linux.program, "xdg-open");
    assert_eq!(linux.args, vec!["https://example.test/a".to_string()]);
    let macos = open_command(ServerPlatform::Macos, "/Users/ana/Documents/a b.pdf");
    assert_eq!(macos.program, "/usr/bin/open");
    assert_eq!(macos.args, vec!["/Users/ana/Documents/a b.pdf".to_string()]);
    let windows = open_command(ServerPlatform::Windows, "https://example.test/a");
    assert_eq!(windows.program, "explorer.exe");
    assert_eq!(windows.args, vec!["https://example.test/a".to_string()]);
    for command in [&linux, &macos, &windows] {
        assert!(!uses_shell(command.program));
        assert!(!command.args.iter().any(|arg| arg == "/C" || arg == "-c"));
    }
    assert!(uses_shell("cmd"));
    assert!(uses_shell("C:\\Windows\\System32\\cmd.exe"));
    assert!(uses_shell("/bin/sh"));
    assert!(uses_shell("powershell"));
    assert!(!uses_shell("explorer.exe"));
    assert!(!uses_shell("/usr/bin/open"));
}

#[test]
fn downloads_resolve_per_platform_directories() {
    let home = Path::new("/home/tester");
    let macos = resolve_download_dir_for(
        ServerPlatform::Macos,
        Some("/ignored"),
        Some("XDG_DOWNLOAD_DIR=\"$HOME/Other\""),
        Some(home),
        Some(Path::new("/known")),
    );
    assert_eq!(macos, home.join(DOWNLOADS_DIR_NAME));
    let windows_known = temp_root("known-downloads");
    let known = windows_known.join("CustomDownloads");
    let windows = resolve_download_dir_for(
        ServerPlatform::Windows,
        None,
        None,
        Some(home),
        Some(&known),
    );
    assert_eq!(windows, known);
    let windows_fallback =
        resolve_download_dir_for(ServerPlatform::Windows, None, None, Some(home), None);
    assert_eq!(windows_fallback, home.join(DOWNLOADS_DIR_NAME));
    let linux = resolve_download_dir_for(
        ServerPlatform::Linux,
        None,
        Some("XDG_DOWNLOAD_DIR=\"$HOME/LinuxDownloads\""),
        Some(home),
        Some(&known),
    );
    assert_eq!(linux, home.join("LinuxDownloads"));
    let _ = std::fs::remove_dir_all(&windows_known);
}

#[test]
fn saved_file_notice_names_the_file_and_targets_its_folder() {
    let dir = temp_root("saved-notice");
    let file = unique_download_path(&dir, "report.pdf");
    std::fs::write(&file, b"data").expect("write");
    let notice = saved_notice_for(&file);
    assert_eq!(notice.title, "Saved report.pdf");
    assert_eq!(notice.folder, dir);
    let fallback = saved_notice_for(Path::new("bare-file"));
    assert_eq!(fallback.title, "Saved bare-file");
    assert_eq!(fallback.folder, PathBuf::from("."));
    let _ = std::fs::remove_dir_all(&dir);
}

fn find_entry<'a>(items: &'a [MenuEntry], id: &str) -> Option<&'a MenuEntry> {
    for item in items {
        match item {
            MenuEntry::Item { id: item_id, .. } if *item_id == id => return Some(item),
            MenuEntry::Submenu { items, .. } => {
                if let Some(found) = find_entry(items, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_roles(items: &[MenuEntry], roles: &mut Vec<&'static str>) {
    for item in items {
        match item {
            MenuEntry::Role(role) => roles.push(*role),
            MenuEntry::Submenu { items, .. } => collect_roles(items, roles),
            _ => {}
        }
    }
}

#[test]
fn macos_menu_has_app_menu_edit_shortcuts_and_dock_quit() {
    let model = build_menu_model(&prompt_profile(), ServerPlatform::Macos);
    let MenuEntry::Submenu { label, items } = &model[0] else {
        panic!("first macOS menu entry must be the app menu");
    };
    assert_eq!(label, "POP Harness");
    let mut roles = Vec::new();
    collect_roles(&model, &mut roles);
    for role in [
        "about",
        "services",
        "hide",
        "hideOthers",
        "showAll",
        "quit",
        "undo",
        "redo",
        "cut",
        "copy",
        "paste",
        "selectAll",
    ] {
        assert!(roles.contains(&role), "missing macOS menu role {role}");
    }
    assert!(
        items
            .iter()
            .any(|entry| matches!(entry, MenuEntry::Role("quit")))
    );
    assert!(find_entry(&model, MENU_ID_QUIT).is_none());
    assert_eq!(accelerator_for(MENU_ID_QUIT), Some("CmdOrCtrl+Q"));
    assert_eq!(
        accelerator_for_platform(ServerPlatform::Macos, MENU_ID_QUIT).as_deref(),
        Some("Cmd+Q")
    );
    assert_eq!(
        accelerator_for_platform(ServerPlatform::Macos, MENU_ID_RELOAD).as_deref(),
        Some("Cmd+R")
    );
    let shortcuts = edit_shortcut_plan(ServerPlatform::Macos);
    assert_eq!(shortcuts[0].0, "undo");
    assert_eq!(shortcuts[0].1, "Cmd+Z");
    let copy = shortcuts
        .iter()
        .find(|(role, _)| *role == "copy")
        .expect("copy");
    assert_eq!(copy.1, "Cmd+C");
    let select_all = shortcuts
        .iter()
        .find(|(role, _)| *role == "selectAll")
        .expect("selectAll");
    assert_eq!(select_all.1, "Cmd+A");
    assert_eq!(edit_shortcut_roles().len(), 6);
}

#[test]
fn windows_and_linux_menus_keep_edit_roles_and_control_accelerators() {
    for platform in [ServerPlatform::Windows, ServerPlatform::Linux] {
        let model = build_menu_model(&prompt_profile(), platform);
        let mut roles = Vec::new();
        collect_roles(&model, &mut roles);
        for role in ["quit", "undo", "redo", "cut", "copy", "paste", "selectAll"] {
            assert!(roles.contains(&role), "missing role {role}");
        }
        for id in [
            MENU_ID_CHANGE_SERVER,
            MENU_ID_LOCAL_SERVER,
            MENU_ID_RELOAD,
            MENU_ID_FORCE_RELOAD,
            MENU_ID_ZOOM_RESET,
            MENU_ID_ZOOM_IN,
            MENU_ID_ZOOM_OUT,
            MENU_ID_FULLSCREEN,
        ] {
            assert!(find_entry(&model, id).is_some(), "missing menu id {id}");
        }
        assert_eq!(
            accelerator_for_platform(platform, MENU_ID_QUIT).as_deref(),
            Some("Ctrl+Q")
        );
        assert_eq!(
            accelerator_for_platform(platform, MENU_ID_MINIMIZE).as_deref(),
            Some("Ctrl+M")
        );
        let shortcuts = edit_shortcut_plan(platform);
        let paste = shortcuts
            .iter()
            .find(|(role, _)| *role == "paste")
            .expect("paste");
        assert_eq!(paste.1, "Ctrl+V");
    }
}

struct FakeTrayHandler {
    calls: RefCell<Vec<&'static str>>,
}

impl TrayActionHandler for FakeTrayHandler {
    fn on_open(&self) {
        self.calls.borrow_mut().push("open");
    }

    fn on_open_local_server(&self) {
        self.calls.borrow_mut().push("local-server");
    }

    fn on_quit(&self) {
        self.calls.borrow_mut().push("quit");
    }
}

#[test]
fn tray_presence_menu_actions_and_icons_work_on_macos_and_windows() {
    for platform in [ServerPlatform::Macos, ServerPlatform::Windows] {
        let config = tray_config(platform);
        assert!(config.show_menu_on_left_click);
        assert!(!config.icon_as_template);
    }
    assert_eq!(TRAY_ID, "poph-tray");
    assert_eq!(tray_tooltip("POP Harness"), "POP Harness");
    let items = tray_menu_items(DEFAULT_TRAY_LABELS);
    assert_eq!(
        items.map(|item| (item.id, item.label, item.action)),
        [
            (MENU_OPEN_ID, "Open", TrayAction::Open),
            (
                MENU_LOCAL_SERVER_ID,
                "Local server…",
                TrayAction::LocalServer
            ),
            (MENU_QUIT_ID, "Quit", TrayAction::Quit),
        ]
    );
    assert_eq!(action_for_menu_id(MENU_OPEN_ID), Some(TrayAction::Open));
    assert_eq!(
        action_for_menu_id(MENU_LOCAL_SERVER_ID),
        Some(TrayAction::LocalServer)
    );
    assert_eq!(action_for_menu_id(MENU_QUIT_ID), Some(TrayAction::Quit));
    assert_eq!(action_for_menu_id("other"), None);
    let handler = FakeTrayHandler {
        calls: RefCell::new(Vec::new()),
    };
    dispatch_tray_action(&handler, TrayAction::Open);
    dispatch_tray_action(&handler, TrayAction::LocalServer);
    dispatch_tray_action(&handler, TrayAction::Quit);
    assert_eq!(
        handler.calls.borrow().as_slice(),
        &["open", "local-server", "quit"]
    );
    assert!(tray_should_be_visible(false, true));
    assert!(tray_should_be_visible(true, false));
    assert!(!tray_should_be_visible(false, false));
    let root = temp_root("tray-icons");
    let icons = root.join("icons");
    std::fs::create_dir_all(&icons).expect("icons");
    let tray = icons.join("tray.png");
    let fallback = icons.join("icon.png");
    let exists = |path: &Path| path.exists();
    assert_eq!(resolve_tray_icon_path(&root, &exists), None);
    std::fs::write(&fallback, b"icon").expect("fallback");
    assert_eq!(
        resolve_tray_icon_path(&root, &exists),
        Some(fallback.clone())
    );
    std::fs::write(&tray, b"tray").expect("tray");
    assert_eq!(resolve_tray_icon_path(&root, &exists), Some(tray));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn background_platform_names_cover_three_systems() {
    assert_eq!(
        BackgroundPlatform::from_name("macos"),
        BackgroundPlatform::Macos
    );
    assert_eq!(
        BackgroundPlatform::from_name("windows"),
        BackgroundPlatform::Windows
    );
    assert_eq!(
        BackgroundPlatform::from_name("linux"),
        BackgroundPlatform::Linux
    );
}

#[test]
fn second_process_forwards_present_to_the_first_process() {
    let dir = temp_root("second-process");
    let marker = dir.join("marker.log");
    let executable = env!("CARGO_BIN_EXE_instance-probe");
    let mut first = Command::new(executable)
        .arg("primary")
        .arg(&dir)
        .arg(&marker)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn primary");
    let ready_file = if cfg!(target_os = "linux") {
        dir.join("instance.sock")
    } else {
        dir.join("instance.port")
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready_file.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ready_file.exists(), "primary did not create its listener");
    let output = Command::new(executable)
        .arg("secondary")
        .arg(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("spawn secondary");
    assert!(
        output.status.success(),
        "secondary exited with {:?}",
        output.status
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("FORWARDED"));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut delivered = false;
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(&marker)
            && text.contains("present")
        {
            delivered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if !delivered {
        let _ = first.kill();
        let _ = first.wait();
        panic!("first process did not receive the present message");
    }
    let _ = first.kill();
    let _ = first.wait();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_process_second_acquire_forwards_present_without_stealing_the_lock() {
    let dir = temp_root("same-process");
    let flag = Arc::new(AtomicBool::new(false));
    let flag_primary = flag.clone();
    let primary = acquire(&dir, move || {
        flag_primary.store(true, Ordering::SeqCst);
    });
    assert!(matches!(primary, AcquireOutcome::Primary(_)));
    let second = acquire(&dir, || {});
    assert!(matches!(second, AcquireOutcome::Secondary));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !flag.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(flag.load(Ordering::SeqCst));
    drop(primary);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn second_acquire_in_a_different_dir_is_primary() {
    let first = temp_root("dir-one");
    let second = temp_root("dir-two");
    let primary = acquire(&first, || {});
    assert!(matches!(primary, AcquireOutcome::Primary(_)));
    let other = acquire(&second, || {});
    assert!(matches!(other, AcquireOutcome::Primary(_)));
    drop(primary);
    drop(other);
    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}
