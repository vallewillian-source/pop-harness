use poph_desktop_tauri_core::geometry::{
    WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
};
use poph_desktop_tauri_core::settings::Settings;
use tauri::WebviewWindow;

pub fn initial_size(settings: &Settings) -> (f64, f64) {
    match &settings.window.bounds {
        Some(bounds) => (
            bounds.width.max(WINDOW_MIN_WIDTH),
            bounds.height.max(WINDOW_MIN_HEIGHT),
        ),
        None => (WINDOW_DEFAULT_WIDTH, WINDOW_DEFAULT_HEIGHT),
    }
}

pub fn attach(_window: &WebviewWindow) {}
