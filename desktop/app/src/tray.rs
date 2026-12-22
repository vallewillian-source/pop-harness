use crate::background;
use crate::shell_glue::AppState;
use poph_desktop_tauri_core::local::paths::ServerPlatform;
use poph_desktop_tauri_core::tray::{
    DEFAULT_TRAY_LABELS, TRAY_ID, TrayAction, TrayActionHandler, action_for_menu_id,
    dispatch_tray_action, resolve_tray_icon_path, tray_config, tray_menu_items, tray_tooltip,
};
use std::fs;
use std::io::Cursor;
use std::path::Path;
use tauri::image::Image;
use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const BUNDLED_ICON: &[u8] = include_bytes!("../icons/32x32.png");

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
    let tooltip = tray_tooltip(&state.shell.profile().product_name);
    let config = tray_config(ServerPlatform::current());
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(config.show_menu_on_left_click);
    let builder = if config.icon_as_template {
        builder.icon_templated(image)
    } else {
        builder.icon(image)
    };
    let _ = builder.build(app_handle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_icon_decodes_to_rgba_pixels() {
        let (rgba, width, height) = decode_png_rgba(BUNDLED_ICON).expect("bundled icon decodes");
        assert_eq!(width, 32);
        assert_eq!(height, 32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
    }
}
