use crate::background;
use crate::shell_glue::AppState;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use tauri::image::Image;
use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub const TRAY_ID: &str = "poph-tray";
pub const MENU_OPEN_ID: &str = "tray-open";
pub const MENU_LOCAL_SERVER_ID: &str = "tray-local-server";
pub const MENU_QUIT_ID: &str = "tray-quit";
pub const TRAY_ICON_FILENAME: &str = "tray.png";
pub const TRAY_FALLBACK_ICON_FILENAME: &str = "icon.png";
const BUNDLED_ICON: &[u8] = include_bytes!("../icons/32x32.png");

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

fn convert_to_rgba(
    color_type: png::ColorType,
    bit_depth: png::BitDepth,
    buffer: &[u8],
    pixel_count: usize,
) -> Option<Vec<u8>> {
    if bit_depth != png::BitDepth::Eight {
        return None;
    }
    let mut rgba = Vec::with_capacity(pixel_count * 4);
    match color_type {
        png::ColorType::Rgba => {
            if buffer.len() < pixel_count * 4 {
                return None;
            }
            rgba.extend_from_slice(&buffer[..pixel_count * 4]);
        }
        png::ColorType::Rgb => {
            if buffer.len() < pixel_count * 3 {
                return None;
            }
            for pixel in buffer[..pixel_count * 3].as_chunks::<3>().0 {
                rgba.extend_from_slice(pixel);
                rgba.push(255);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            if buffer.len() < pixel_count * 2 {
                return None;
            }
            for pixel in buffer[..pixel_count * 2].as_chunks::<2>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        png::ColorType::Grayscale => {
            if buffer.len() < pixel_count {
                return None;
            }
            for value in &buffer[..pixel_count] {
                rgba.extend_from_slice(&[*value, *value, *value, 255]);
            }
        }
        png::ColorType::Indexed => return None,
    }
    Some(rgba)
}

pub fn decode_png_rgba(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    let mut buffer = vec![0u8; size];
    let info = reader.next_frame(&mut buffer).ok()?;
    let pixel_count = usize::try_from(u64::from(info.width) * u64::from(info.height)).ok()?;
    let rgba = convert_to_rgba(
        info.color_type,
        info.bit_depth,
        &buffer[..info.buffer_size()],
        pixel_count,
    )?;
    Some((rgba, info.width, info.height))
}

fn load_tray_image(profile_dir: &Path) -> Option<Image<'static>> {
    if let Some(path) = resolve_tray_icon_path(profile_dir, &|candidate| candidate.exists())
        && let Ok(bytes) = fs::read(&path)
        && let Some((rgba, width, height)) = decode_png_rgba(&bytes)
    {
        return Some(Image::new_owned(rgba, width, height));
    }
    let (rgba, width, height) = decode_png_rgba(BUNDLED_ICON)?;
    Some(Image::new_owned(rgba, width, height))
}

struct AppTrayHandler<'a> {
    app_handle: &'a AppHandle,
}

impl TrayActionHandler for AppTrayHandler<'_> {
    fn on_open(&self) {
        background::present_or_reopen(self.app_handle);
    }

    fn on_open_local_server(&self) {
        background::present_or_reopen(self.app_handle);
        let Some(state) = self.app_handle.try_state::<AppState>() else {
            return;
        };
        let shell = state.shell.clone();
        tauri::async_runtime::spawn(async move {
            shell.open_local_from_menu().await;
        });
    }

    fn on_quit(&self) {
        self.app_handle.exit(0);
    }
}

pub fn install(app_handle: &AppHandle) {
    app_handle.on_menu_event(|app, event| {
        if let Some(action) = action_for_menu_id(event.id().as_ref()) {
            let handler = AppTrayHandler { app_handle: app };
            dispatch_tray_action(&handler, action);
        }
    });
    app_handle.on_tray_icon_event(|tray, event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let handler = AppTrayHandler {
                app_handle: tray.app_handle(),
            };
            dispatch_tray_action(&handler, TrayAction::Open);
        }
    });
}

pub fn sync_tray(app_handle: &AppHandle, visible: bool) {
    if !visible {
        if let Some(tray) = app_handle.remove_tray_by_id(TRAY_ID) {
            drop(tray);
        }
        return;
    }
    if app_handle.tray_by_id(TRAY_ID).is_some() {
        return;
    }
    let Some(state) = app_handle.try_state::<AppState>() else {
        return;
    };
    let Some(image) = load_tray_image(&state.profile_dir) else {
        return;
    };
    let items = tray_menu_items(DEFAULT_TRAY_LABELS);
    let mut builder = MenuBuilder::new(app_handle);
    for item in items {
        builder = builder.text(item.id, item.label);
    }
    let Ok(menu) = builder.build() else {
        return;
    };
    let tooltip = state.shell.profile().product_name.clone();
    let _ = TrayIconBuilder::with_id(TRAY_ID)
        .icon(image)
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .build(app_handle);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeHandler {
        calls: RefCell<Vec<&'static str>>,
    }

    impl FakeHandler {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl TrayActionHandler for FakeHandler {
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
    fn tray_menu_model_matches_electron() {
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
    }

    #[test]
    fn tray_actions_dispatch_to_the_expected_handlers() {
        let handler = FakeHandler::new();
        dispatch_tray_action(&handler, TrayAction::Open);
        dispatch_tray_action(&handler, TrayAction::LocalServer);
        dispatch_tray_action(&handler, TrayAction::Quit);
        assert_eq!(
            handler.calls.borrow().as_slice(),
            &["open", "local-server", "quit"]
        );
    }

    #[test]
    fn tray_icon_resolution_prefers_profile_icons_then_resource() {
        let root = std::env::temp_dir().join(format!(
            "poph-tauri-tray-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let icons = root.join("icons");
        fs::create_dir_all(&icons).expect("icons dir");
        let tray = icons.join(TRAY_ICON_FILENAME);
        let fallback = icons.join(TRAY_FALLBACK_ICON_FILENAME);
        let resource = root.join(TRAY_ICON_FILENAME);
        let exists = |path: &Path| path.exists();
        assert_eq!(resolve_tray_icon_path(&root, &exists), None);
        fs::write(&fallback, b"icon").expect("fallback");
        assert_eq!(
            resolve_tray_icon_path(&root, &exists),
            Some(fallback.clone())
        );
        fs::write(&tray, b"tray").expect("tray");
        assert_eq!(resolve_tray_icon_path(&root, &exists), Some(tray.clone()));
        fs::remove_file(&tray).expect("remove tray");
        fs::remove_file(&fallback).expect("remove fallback");
        fs::write(&resource, b"resource").expect("resource");
        assert_eq!(resolve_tray_icon_path(&root, &exists), Some(resource));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn bundled_icon_decodes_to_rgba_pixels() {
        let (rgba, width, height) = decode_png_rgba(BUNDLED_ICON).expect("bundled icon decodes");
        assert_eq!(width, 32);
        assert_eq!(height, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
    }
}
