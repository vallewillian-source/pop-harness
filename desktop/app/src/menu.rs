use poph_desktop_tauri_core::product::ProductProfile;
use std::sync::Mutex;
use tauri::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, WebviewWindow};

pub const MENU_ID_QUIT: &str = "quit";
pub const MENU_ID_CHANGE_SERVER: &str = "change-server";
pub const MENU_ID_LOCAL_SERVER: &str = "local-server";
pub const MENU_ID_RELOAD: &str = "reload";
pub const MENU_ID_FORCE_RELOAD: &str = "force-reload";
pub const MENU_ID_ZOOM_RESET: &str = "zoom-reset";
pub const MENU_ID_ZOOM_IN: &str = "zoom-in";
pub const MENU_ID_ZOOM_OUT: &str = "zoom-out";
pub const MENU_ID_FULLSCREEN: &str = "fullscreen";
pub const MENU_ID_TOGGLE_DEVELOPER_TOOLS: &str = "toggle-developer-tools";
pub const MENU_ID_MINIMIZE: &str = "minimize";
pub const MENU_ID_CLOSE: &str = "close";

const LABEL_CHANGE_SERVER: &str = "Change server…";
const LABEL_LOCAL_SERVER: &str = "Local server…";
const LABEL_TOGGLE_DEVELOPER_TOOLS: &str = "Toggle Developer Tools";

pub const ZOOM_MIN: f64 = 0.25;
pub const ZOOM_MAX: f64 = 5.0;
pub const ZOOM_STEP: f64 = 0.1;

static CURRENT_ZOOM: Mutex<f64> = Mutex::new(1.0);

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Submenu {
        label: &'static str,
        items: Vec<MenuEntry>,
    },
    Role(&'static str),
    Item {
        id: &'static str,
        label: &'static str,
    },
    Separator,
}

pub fn build_menu_model(profile: &ProductProfile) -> Vec<MenuEntry> {
    let mut items = vec![MenuEntry::Submenu {
        label: "File",
        items: vec![MenuEntry::Role("quit")],
    }];
    items.push(MenuEntry::Submenu {
        label: "Edit",
        items: vec![
            MenuEntry::Role("undo"),
            MenuEntry::Role("redo"),
            MenuEntry::Separator,
            MenuEntry::Role("cut"),
            MenuEntry::Role("copy"),
            MenuEntry::Role("paste"),
            MenuEntry::Role("selectAll"),
        ],
    });
    if profile.server.is_prompt() {
        let mut server_items = vec![MenuEntry::Item {
            id: MENU_ID_CHANGE_SERVER,
            label: LABEL_CHANGE_SERVER,
        }];
        if profile.server.local_enabled() {
            server_items.push(MenuEntry::Item {
                id: MENU_ID_LOCAL_SERVER,
                label: LABEL_LOCAL_SERVER,
            });
        }
        items.push(MenuEntry::Submenu {
            label: "Server",
            items: server_items,
        });
    }
    items.push(MenuEntry::Submenu {
        label: "View",
        items: vec![
            MenuEntry::Item {
                id: MENU_ID_RELOAD,
                label: "Reload",
            },
            MenuEntry::Item {
                id: MENU_ID_FORCE_RELOAD,
                label: "Force Reload",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_ZOOM_RESET,
                label: "Actual Size",
            },
            MenuEntry::Item {
                id: MENU_ID_ZOOM_IN,
                label: "Zoom In",
            },
            MenuEntry::Item {
                id: MENU_ID_ZOOM_OUT,
                label: "Zoom Out",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_FULLSCREEN,
                label: "Toggle Full Screen",
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                id: MENU_ID_TOGGLE_DEVELOPER_TOOLS,
                label: LABEL_TOGGLE_DEVELOPER_TOOLS,
            },
        ],
    });
    items.push(MenuEntry::Submenu {
        label: "Window",
        items: vec![MenuEntry::Role("minimize"), MenuEntry::Role("close")],
    });
    items
}

#[cfg(test)]
pub fn find_entry<'a>(items: &'a [MenuEntry], id: &str) -> Option<&'a MenuEntry> {
    for item in items {
        match item {
            MenuEntry::Item { id: item_id, .. } if *item_id == id => return Some(item),
            MenuEntry::Submenu {
                items: children, ..
            } => {
                if let Some(found) = find_entry(children, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
pub fn find_submenu<'a>(items: &'a [MenuEntry], label: &str) -> Option<&'a MenuEntry> {
    items
        .iter()
        .find(|item| matches!(item, MenuEntry::Submenu { label: value, .. } if *value == label))
}

#[cfg(test)]
pub fn collect_roles(items: &[MenuEntry]) -> Vec<&'static str> {
    let mut roles = Vec::new();
    for item in items {
        match item {
            MenuEntry::Role(role) => roles.push(*role),
            MenuEntry::Submenu {
                items: children, ..
            } => {
                roles.extend(collect_roles(children));
            }
            _ => {}
        }
    }
    roles
}

fn round_zoom(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

pub fn zoom_in(current: f64) -> f64 {
    round_zoom(current + ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX)
}

pub fn zoom_out(current: f64) -> f64 {
    round_zoom(current - ZOOM_STEP).clamp(ZOOM_MIN, ZOOM_MAX)
}

pub fn current_zoom() -> f64 {
    *CURRENT_ZOOM.lock().unwrap()
}

pub fn menu_visible_after_toggle_press(visible: bool, repeat: bool) -> bool {
    if repeat { visible } else { !visible }
}

pub fn is_menu_toggle_key(alt: bool, ctrl: bool, keyval_name: &str) -> bool {
    alt && !ctrl && (keyval_name == "c" || keyval_name == "C")
}

pub fn install(app_handle: &AppHandle, profile: &ProductProfile) {
    let model = build_menu_model(profile);
    let Ok(menu) = build_tauri_menu(app_handle, &model) else {
        return;
    };
    let _ = app_handle.set_menu(menu);
    let Some(window) = app_handle.get_webview_window("main") else {
        return;
    };
    #[cfg(target_os = "linux")]
    {
        let _ = window.hide_menu();
        install_menu_toggle_shortcut(&window);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = &window;
}

fn build_tauri_menu(
    app_handle: &AppHandle,
    model: &[MenuEntry],
) -> tauri::Result<Menu<tauri::Wry>> {
    let items = build_entries(app_handle, model)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = items.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(app_handle, &refs)
}

fn build_entries(
    app_handle: &AppHandle,
    entries: &[MenuEntry],
) -> tauri::Result<Vec<Box<dyn IsMenuItem<tauri::Wry>>>> {
    let mut items = Vec::new();
    for entry in entries {
        items.push(build_entry(app_handle, entry)?);
    }
    Ok(items)
}

fn build_entry(
    app_handle: &AppHandle,
    entry: &MenuEntry,
) -> tauri::Result<Box<dyn IsMenuItem<tauri::Wry>>> {
    match entry {
        MenuEntry::Separator => {
            Ok(Box::new(PredefinedMenuItem::separator(app_handle)?)
                as Box<dyn IsMenuItem<tauri::Wry>>)
        }
        MenuEntry::Role(role) => build_role(app_handle, role),
        MenuEntry::Item { id, label } => {
            Ok(Box::new(menu_item(app_handle, id, label)?) as Box<dyn IsMenuItem<tauri::Wry>>)
        }
        MenuEntry::Submenu { label, items } => {
            let children = build_entries(app_handle, items)?;
            let refs: Vec<&dyn IsMenuItem<tauri::Wry>> =
                children.iter().map(|item| item.as_ref()).collect();
            let submenu = Submenu::with_items(app_handle, label, true, &refs)?;
            Ok(Box::new(submenu) as Box<dyn IsMenuItem<tauri::Wry>>)
        }
    }
}

fn build_role(
    app_handle: &AppHandle,
    role: &str,
) -> tauri::Result<Box<dyn IsMenuItem<tauri::Wry>>> {
    let item: Box<dyn IsMenuItem<tauri::Wry>> = match role {
        "undo" => Box::new(PredefinedMenuItem::undo(app_handle, None)?),
        "redo" => Box::new(PredefinedMenuItem::redo(app_handle, None)?),
        "cut" => Box::new(PredefinedMenuItem::cut(app_handle, None)?),
        "copy" => Box::new(PredefinedMenuItem::copy(app_handle, None)?),
        "paste" => Box::new(PredefinedMenuItem::paste(app_handle, None)?),
        "selectAll" => Box::new(PredefinedMenuItem::select_all(app_handle, None)?),
        "quit" => Box::new(menu_item(app_handle, MENU_ID_QUIT, "Quit")?),
        "minimize" => Box::new(menu_item(app_handle, MENU_ID_MINIMIZE, "Minimize")?),
        "close" => Box::new(menu_item(app_handle, MENU_ID_CLOSE, "Close")?),
        _ => Box::new(PredefinedMenuItem::separator(app_handle)?),
    };
    Ok(item)
}

fn accelerator_for(id: &str) -> Option<&'static str> {
    match id {
        MENU_ID_RELOAD => Some("CmdOrCtrl+R"),
        MENU_ID_FORCE_RELOAD => Some("CmdOrCtrl+Shift+R"),
        MENU_ID_ZOOM_RESET => Some("CmdOrCtrl+0"),
        MENU_ID_ZOOM_IN => Some("CmdOrCtrl+Plus"),
        MENU_ID_ZOOM_OUT => Some("CmdOrCtrl+Minus"),
        MENU_ID_FULLSCREEN => Some("F11"),
        MENU_ID_QUIT => Some("CmdOrCtrl+Q"),
        MENU_ID_MINIMIZE => Some("CmdOrCtrl+M"),
        MENU_ID_CLOSE => Some("CmdOrCtrl+W"),
        _ => None,
    }
}

fn menu_item(app_handle: &AppHandle, id: &str, label: &str) -> tauri::Result<MenuItem<tauri::Wry>> {
    if let Some(accelerator) = accelerator_for(id)
        && let Ok(item) = MenuItem::with_id(app_handle, id, label, true, Some(accelerator))
    {
        return Ok(item);
    }
    MenuItem::with_id(app_handle, id, label, true, None::<&str>)
}

pub fn handle_menu_event(app_handle: &AppHandle, event: MenuEvent) {
    dispatch_menu_id(app_handle, event.id().as_ref());
}

pub fn dispatch_menu_id(app_handle: &AppHandle, id: &str) {
    match id {
        MENU_ID_QUIT => app_handle.exit(0),
        MENU_ID_CHANGE_SERVER => spawn_shell_action(app_handle, ShellAction::ChangeServer),
        MENU_ID_LOCAL_SERVER => spawn_shell_action(app_handle, ShellAction::LocalServer),
        MENU_ID_RELOAD => {
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.reload();
            }
        }
        MENU_ID_FORCE_RELOAD => force_reload(app_handle),
        MENU_ID_ZOOM_IN => apply_zoom(app_handle, zoom_in(current_zoom())),
        MENU_ID_ZOOM_OUT => apply_zoom(app_handle, zoom_out(current_zoom())),
        MENU_ID_ZOOM_RESET => apply_zoom(app_handle, 1.0),
        MENU_ID_FULLSCREEN => {
            if let Some(window) = app_handle.get_webview_window("main")
                && let Ok(fullscreen) = window.is_fullscreen()
            {
                let _ = window.set_fullscreen(!fullscreen);
            }
        }
        MENU_ID_TOGGLE_DEVELOPER_TOOLS => toggle_devtools(app_handle),
        MENU_ID_MINIMIZE => {
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.minimize();
            }
        }
        MENU_ID_CLOSE => {
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.close();
            }
        }
        _ => {}
    }
}

pub fn describe_menu_model(profile: &ProductProfile) -> serde_json::Value {
    fn collect(items: &[MenuEntry], labels: &mut Vec<String>, ids: &mut Vec<String>) {
        for entry in items {
            match entry {
                MenuEntry::Submenu { label, items } => {
                    labels.push((*label).to_string());
                    collect(items, labels, ids);
                }
                MenuEntry::Role(role) => labels.push((*role).to_string()),
                MenuEntry::Item { id, label } => {
                    labels.push((*label).to_string());
                    ids.push((*id).to_string());
                }
                MenuEntry::Separator => {}
            }
        }
    }
    let model = build_menu_model(profile);
    let mut top_level: Vec<String> = Vec::new();
    for entry in &model {
        if let MenuEntry::Submenu { label, .. } = entry {
            top_level.push((*label).to_string());
        }
    }
    let mut labels: Vec<String> = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    collect(&model, &mut labels, &mut ids);
    serde_json::json!({
        "topLevel": top_level,
        "labels": labels,
        "ids": ids,
    })
}

#[derive(Clone, Copy)]
enum ShellAction {
    ChangeServer,
    LocalServer,
}

fn spawn_shell_action(app_handle: &AppHandle, action: ShellAction) {
    let Some(state) = app_handle.try_state::<crate::shell_glue::AppState>() else {
        return;
    };
    let shell = state.shell.clone();
    tauri::async_runtime::spawn(async move {
        match action {
            ShellAction::ChangeServer => shell.open_change_server_from_menu().await,
            ShellAction::LocalServer => shell.open_local_from_menu().await,
        }
    });
}

fn apply_zoom(app_handle: &AppHandle, zoom: f64) {
    let zoom = round_zoom(zoom).clamp(ZOOM_MIN, ZOOM_MAX);
    *CURRENT_ZOOM.lock().unwrap() = zoom;
    if let Some(window) = app_handle.get_webview_window("main") {
        let _ = window.set_zoom(zoom);
    }
}

fn force_reload(app_handle: &AppHandle) {
    #[cfg(target_os = "linux")]
    {
        if let Some(window) = app_handle.get_webview_window("main") {
            let done = window.with_webview(|platform| {
                use webkit2gtk::WebViewExt;
                platform.inner().reload_bypass_cache();
            });
            if done.is_ok() {
                return;
            }
        }
    }
    if let Some(window) = app_handle.get_webview_window("main") {
        let _ = window.reload();
    }
}

fn toggle_devtools(app_handle: &AppHandle) {
    if let Some(window) = app_handle.get_webview_window("main") {
        if window.is_devtools_open() {
            window.close_devtools();
        } else {
            window.open_devtools();
        }
    }
}

pub fn toggle_menu_visibility(app_handle: &AppHandle) {
    let Some(window) = app_handle.get_webview_window("main") else {
        return;
    };
    toggle_window_menu(&window);
}

fn toggle_window_menu(window: &WebviewWindow) {
    let visible = window.is_menu_visible().unwrap_or(false);
    if menu_visible_after_toggle_press(visible, false) {
        let _ = window.show_menu();
    } else {
        let _ = window.hide_menu();
    }
}

#[cfg(target_os = "linux")]
fn install_menu_toggle_shortcut(window: &WebviewWindow) {
    use std::sync::Arc;
    use std::time::Instant;
    let last_toggle = Arc::new(Mutex::new(None::<Instant>));
    let app_handle = window.app_handle().clone();
    let _ = window.with_webview(move |platform| {
        use gtk::prelude::*;
        let webview = platform.inner();
        let handle = app_handle.clone();
        let last = last_toggle.clone();
        webview.connect_key_press_event(move |_, event| {
            if let Some(zoom) = zoom_key_action(event) {
                match zoom {
                    ZoomKey::In => apply_zoom(&handle, zoom_in(current_zoom())),
                    ZoomKey::Out => apply_zoom(&handle, zoom_out(current_zoom())),
                    ZoomKey::Reset => apply_zoom(&handle, 1.0),
                }
                return gtk::glib::Propagation::Stop;
            }
            if !is_menu_toggle_press(event) {
                return gtk::glib::Propagation::Proceed;
            }
            let now = Instant::now();
            let mut slot = last.lock().unwrap();
            if let Some(previous) = *slot
                && now.duration_since(previous) < std::time::Duration::from_millis(300)
            {
                return gtk::glib::Propagation::Stop;
            }
            *slot = Some(now);
            drop(slot);
            toggle_menu_visibility(&handle);
            gtk::glib::Propagation::Stop
        });
    });
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoomKey {
    In,
    Out,
    Reset,
}

#[cfg(target_os = "linux")]
pub fn zoom_key_action(event: &gtk::gdk::EventKey) -> Option<ZoomKey> {
    use gtk::gdk::keys::Key;
    if !event.state().contains(gtk::gdk::ModifierType::CONTROL_MASK) {
        return None;
    }
    let keyval = event.keyval();
    if keyval == Key::from_name("plus") || keyval == Key::from_name("equal") {
        Some(ZoomKey::In)
    } else if keyval == Key::from_name("minus") {
        Some(ZoomKey::Out)
    } else if keyval == Key::from_name("0") {
        Some(ZoomKey::Reset)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn is_menu_toggle_press(event: &gtk::gdk::EventKey) -> bool {
    let state = event.state();
    let alt = state.contains(gtk::gdk::ModifierType::MOD1_MASK);
    let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
    let Some(name) = event.keyval().name() else {
        return false;
    };
    is_menu_toggle_key(alt, ctrl, name.as_str())
}

#[cfg(not(target_os = "linux"))]
fn install_menu_toggle_shortcut(_window: &WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_desktop_tauri_core::product::ProductServerConfig;

    fn profile(server: ProductServerConfig) -> ProductProfile {
        ProductProfile {
            schema: 1,
            id: "test-profile".to_string(),
            app_id: "io.example.test".to_string(),
            product_name: "Test".to_string(),
            executable_name: "test".to_string(),
            description: "Test profile".to_string(),
            linux_category: "Utility".to_string(),
            server,
        }
    }

    fn prompt_profile() -> ProductProfile {
        profile(ProductServerConfig::Prompt { local: Some(true) })
    }

    fn fixed_profile() -> ProductProfile {
        profile(ProductServerConfig::Fixed {
            url: "http://127.0.0.1:1".to_string(),
        })
    }

    #[test]
    fn prompt_local_profile_has_server_menu_with_both_entries() {
        let model = build_menu_model(&prompt_profile());
        let change = find_entry(&model, MENU_ID_CHANGE_SERVER);
        let local = find_entry(&model, MENU_ID_LOCAL_SERVER);
        assert!(matches!(
            change,
            Some(MenuEntry::Item {
                label: "Change server…",
                ..
            })
        ));
        assert!(matches!(
            local,
            Some(MenuEntry::Item {
                label: "Local server…",
                ..
            })
        ));
        assert!(find_submenu(&model, "Server").is_some());
    }

    #[test]
    fn prompt_without_local_has_no_local_server_entry() {
        let model = build_menu_model(&profile(ProductServerConfig::Prompt { local: None }));
        assert!(find_entry(&model, MENU_ID_CHANGE_SERVER).is_some());
        assert!(find_entry(&model, MENU_ID_LOCAL_SERVER).is_none());
        let model = build_menu_model(&profile(ProductServerConfig::Prompt { local: Some(false) }));
        assert!(find_entry(&model, MENU_ID_LOCAL_SERVER).is_none());
    }

    #[test]
    fn fixed_profile_has_no_server_menu() {
        let model = build_menu_model(&fixed_profile());
        assert!(find_submenu(&model, "Server").is_none());
        assert!(find_entry(&model, MENU_ID_CHANGE_SERVER).is_none());
        assert!(find_entry(&model, MENU_ID_LOCAL_SERVER).is_none());
    }

    #[test]
    fn standard_roles_are_present_on_linux_profiles() {
        for model in [
            build_menu_model(&prompt_profile()),
            build_menu_model(&fixed_profile()),
        ] {
            let roles = collect_roles(&model);
            for role in [
                "quit",
                "undo",
                "redo",
                "cut",
                "copy",
                "paste",
                "selectAll",
                "minimize",
                "close",
            ] {
                assert!(roles.contains(&role), "missing role {role}");
            }
            let view = find_submenu(&model, "View").expect("view menu");
            let MenuEntry::Submenu { items, .. } = view else {
                panic!("view must be a submenu");
            };
            for id in [
                MENU_ID_RELOAD,
                MENU_ID_FORCE_RELOAD,
                MENU_ID_ZOOM_RESET,
                MENU_ID_ZOOM_IN,
                MENU_ID_ZOOM_OUT,
                MENU_ID_FULLSCREEN,
                MENU_ID_TOGGLE_DEVELOPER_TOOLS,
            ] {
                assert!(find_entry(items, id).is_some(), "missing view item {id}");
            }
            let devtools = find_entry(items, MENU_ID_TOGGLE_DEVELOPER_TOOLS);
            assert!(matches!(
                devtools,
                Some(MenuEntry::Item {
                    label: "Toggle Developer Tools",
                    ..
                })
            ));
            let window = find_submenu(&model, "Window").expect("window menu");
            let MenuEntry::Submenu { items, .. } = window else {
                panic!("window must be a submenu");
            };
            assert_eq!(
                items,
                &vec![MenuEntry::Role("minimize"), MenuEntry::Role("close")]
            );
        }
    }

    #[test]
    fn zoom_steps_and_clamps() {
        assert_eq!(zoom_in(1.0), 1.1);
        assert_eq!(zoom_out(1.0), 0.9);
        assert_eq!(zoom_in(0.95), 1.05);
        assert_eq!(zoom_in(ZOOM_MAX), ZOOM_MAX);
        assert_eq!(zoom_out(ZOOM_MIN), ZOOM_MIN);
    }

    #[test]
    fn toggle_press_toggles_and_repeat_does_not() {
        assert!(menu_visible_after_toggle_press(false, false));
        assert!(!menu_visible_after_toggle_press(true, false));
        assert!(menu_visible_after_toggle_press(true, true));
        assert!(!menu_visible_after_toggle_press(false, true));
    }

    #[test]
    fn alt_c_is_the_menu_toggle_key() {
        assert!(is_menu_toggle_key(true, false, "c"));
        assert!(is_menu_toggle_key(true, false, "C"));
        assert!(!is_menu_toggle_key(true, false, "Alt_L"));
        assert!(!is_menu_toggle_key(true, false, "Alt_R"));
        assert!(!is_menu_toggle_key(false, false, "c"));
        assert!(!is_menu_toggle_key(false, true, "C"));
        assert!(!is_menu_toggle_key(true, true, "c"));
        assert!(!is_menu_toggle_key(true, true, "C"));
        assert!(!is_menu_toggle_key(true, false, "x"));
        assert!(!is_menu_toggle_key(true, false, "cc"));
        assert!(!is_menu_toggle_key(true, false, ""));
    }
}
