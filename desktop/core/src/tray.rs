use crate::local::paths::ServerPlatform;
use std::path::{Path, PathBuf};

pub const TRAY_ID: &str = "poph-tray";
pub const MENU_OPEN_ID: &str = "tray-open";
pub const MENU_LOCAL_SERVER_ID: &str = "tray-local-server";
pub const MENU_QUIT_ID: &str = "tray-quit";
pub const TRAY_ICON_FILENAME: &str = "tray.png";
pub const TRAY_FALLBACK_ICON_FILENAME: &str = "icon.png";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
    Open,
    LocalServer,
    Quit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrayMenuLabels {
    pub open: &'static str,
    pub local_server: &'static str,
    pub quit: &'static str,
}

pub const DEFAULT_TRAY_LABELS: TrayMenuLabels = TrayMenuLabels {
    open: "Open",
    local_server: "Local server…",
    quit: "Quit",
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrayMenuItem {
    pub id: &'static str,
    pub label: &'static str,
    pub action: TrayAction,
}

pub trait TrayActionHandler {
    fn on_open(&self);
    fn on_open_local_server(&self);
    fn on_quit(&self);
}

pub fn tray_menu_items(labels: TrayMenuLabels) -> [TrayMenuItem; 3] {
    [
        TrayMenuItem {
            id: MENU_OPEN_ID,
            label: labels.open,
            action: TrayAction::Open,
        },
        TrayMenuItem {
            id: MENU_LOCAL_SERVER_ID,
            label: labels.local_server,
            action: TrayAction::LocalServer,
        },
        TrayMenuItem {
            id: MENU_QUIT_ID,
            label: labels.quit,
            action: TrayAction::Quit,
        },
    ]
}

pub fn action_for_menu_id(id: &str) -> Option<TrayAction> {
    tray_menu_items(DEFAULT_TRAY_LABELS)
        .into_iter()
        .find(|item| item.id == id)
        .map(|item| item.action)
}

pub fn dispatch_tray_action(handler: &dyn TrayActionHandler, action: TrayAction) {
    match action {
        TrayAction::Open => handler.on_open(),
        TrayAction::LocalServer => handler.on_open_local_server(),
        TrayAction::Quit => handler.on_quit(),
    }
}

pub fn resolve_tray_icon_path(
    profile_dir: &Path,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let tray_path = profile_dir.join("icons").join(TRAY_ICON_FILENAME);
    if exists(&tray_path) {
        return Some(tray_path);
    }
    let fallback_path = profile_dir.join("icons").join(TRAY_FALLBACK_ICON_FILENAME);
    if exists(&fallback_path) {
        return Some(fallback_path);
    }
    let resource_path = profile_dir.join(TRAY_ICON_FILENAME);
    if exists(&resource_path) {
        return Some(resource_path);
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrayPlatformConfig {
    pub show_menu_on_left_click: bool,
    pub icon_as_template: bool,
}

pub fn tray_config(platform: ServerPlatform) -> TrayPlatformConfig {
    match platform {
        ServerPlatform::Macos => TrayPlatformConfig {
            show_menu_on_left_click: true,
            icon_as_template: false,
        },
        ServerPlatform::Windows => TrayPlatformConfig {
            show_menu_on_left_click: true,
            icon_as_template: false,
        },
        ServerPlatform::Linux => TrayPlatformConfig {
            show_menu_on_left_click: true,
            icon_as_template: false,
        },
    }
}

pub fn tray_should_be_visible(backgrounded: bool, server_active: bool) -> bool {
    backgrounded || server_active
}

pub fn tray_tooltip(product_name: &str) -> String {
    product_name.to_string()
}
