use poph_desktop_tauri_core::geometry::{Rect, default_window_bounds, restore_window_bounds_typed};
use poph_desktop_tauri_core::settings::{Settings, SettingsStore, WindowState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent};

pub const THEME_DARK_BACKGROUND: Color = Color(0x15, 0x17, 0x19, 0xff);
pub const THEME_LIGHT_BACKGROUND: Color = Color(0xff, 0xff, 0xff, 0xff);
const SAVE_DEBOUNCE_MS: u64 = 300;

pub fn theme_background(dark: bool) -> Color {
    if dark {
        THEME_DARK_BACKGROUND
    } else {
        THEME_LIGHT_BACKGROUND
    }
}

pub fn logical_work_areas(app_handle: &AppHandle) -> (Vec<Rect>, Option<Rect>) {
    let monitors = app_handle.available_monitors().unwrap_or_default();
    let mut areas = Vec::new();
    for monitor in &monitors {
        areas.push(monitor_to_rect(monitor));
    }
    let primary = app_handle
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| monitor_to_rect(&monitor));
    (areas, primary)
}

fn monitor_to_rect(monitor: &tauri::Monitor) -> Rect {
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let scale = if scale > 0.0 { scale } else { 1.0 };
    Rect {
        x: f64::from(area.position.x) / scale,
        y: f64::from(area.position.y) / scale,
        width: f64::from(area.size.width) / scale,
        height: f64::from(area.size.height) / scale,
    }
}

pub fn initial_geometry(
    settings: &Settings,
    work_areas: &[Rect],
    primary_work_area: Option<&Rect>,
) -> (Rect, bool) {
    let maximized = settings.window.maximized;
    if let Some(saved) = &settings.window.bounds
        && let Some(restored) = restore_window_bounds_typed(saved, work_areas)
    {
        return (restored, maximized);
    }
    let fallback = primary_work_area.or_else(|| work_areas.first());
    (default_window_bounds(fallback), maximized)
}

pub fn initial_geometry_for_app(app_handle: &AppHandle, settings: &Settings) -> (Rect, bool) {
    let (areas, primary) = logical_work_areas(app_handle);
    initial_geometry(settings, &areas, primary.as_ref())
}

struct Tracker {
    settings: Arc<Mutex<SettingsStore>>,
    last_normal: Mutex<Option<Rect>>,
    generation: AtomicU64,
}

pub fn attach(window: &WebviewWindow, settings: Arc<Mutex<SettingsStore>>) {
    let tracker = Arc::new(Tracker {
        settings,
        last_normal: Mutex::new(None),
        generation: AtomicU64::new(0),
    });
    if let Some(state) = capture_state(window, &tracker.last_normal)
        && !state.maximized
    {
        *tracker.last_normal.lock().unwrap() = state.bounds;
    }
    {
        let current = tracker.settings.lock().unwrap().load();
        if current.window.maximized {
            let _ = window.maximize();
        }
    }
    apply_theme_background(window);
    if crate::single_instance::take_pending_present() {
        crate::single_instance::present_main_window(window.app_handle());
    }
    focus_webview(window);
    let event_tracker = tracker.clone();
    let event_window = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            schedule_save(&event_tracker, &event_window);
        }
        WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed => {
            save_now(&event_window, &event_tracker);
        }
        WindowEvent::Focused(true) => focus_webview(&event_window),
        _ => {}
    });
}

fn schedule_save(tracker: &Arc<Tracker>, window: &WebviewWindow) {
    let generation = tracker.generation.fetch_add(1, Ordering::SeqCst) + 1;
    let tracker = tracker.clone();
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(SAVE_DEBOUNCE_MS));
        if tracker.generation.load(Ordering::SeqCst) == generation {
            save_now(&window, &tracker);
        }
    });
}

fn save_now(window: &WebviewWindow, tracker: &Tracker) {
    let Some(state) = capture_state(window, &tracker.last_normal) else {
        return;
    };
    let _ = tracker.settings.lock().unwrap().set_window_state(state);
}

pub fn capture_state(
    window: &WebviewWindow,
    last_normal: &Mutex<Option<Rect>>,
) -> Option<WindowState> {
    let scale = window.scale_factor().ok()?;
    if scale <= 0.0 {
        return None;
    }
    let position = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let bounds = Rect {
        x: f64::from(position.x) / scale,
        y: f64::from(position.y) / scale,
        width: f64::from(size.width) / scale,
        height: f64::from(size.height) / scale,
    };
    let maximized = window.is_maximized().unwrap_or(false);
    let minimized = window.is_minimized().unwrap_or(false);
    if maximized {
        return Some(WindowState {
            bounds: *last_normal.lock().unwrap(),
            maximized: true,
        });
    }
    if minimized {
        return Some(WindowState {
            bounds: *last_normal.lock().unwrap(),
            maximized: false,
        });
    }
    *last_normal.lock().unwrap() = Some(bounds);
    Some(WindowState {
        bounds: Some(bounds),
        maximized: false,
    })
}

pub fn detect_dark(window: &WebviewWindow) -> bool {
    #[cfg(target_os = "linux")]
    if let Some(dark) = gtk_prefer_dark() {
        return dark;
    }
    window
        .theme()
        .map(|theme| theme == tauri::Theme::Dark)
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn gtk_prefer_dark() -> Option<bool> {
    use gtk::prelude::*;
    let settings = gtk::Settings::default()?;
    settings
        .property::<bool>("gtk-application-prefer-dark-theme")
        .into()
}

pub fn apply_theme_background(window: &WebviewWindow) {
    let color = theme_background(detect_dark(window));
    let _ = window.set_background_color(Some(color));
}

pub fn focus_webview(window: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    {
        let done = window.with_webview(|platform| {
            use gtk::prelude::*;
            platform.inner().grab_focus();
        });
        if done.is_ok() {
            return;
        }
    }
    let _ = window.set_focus();
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_desktop_tauri_core::geometry::{
        WINDOW_DEFAULT_HEIGHT, WINDOW_DEFAULT_WIDTH, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH,
    };
    use poph_desktop_tauri_core::settings::empty_settings;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn theme_backgrounds_match_electron_constants() {
        assert_eq!(THEME_DARK_BACKGROUND, Color(0x15, 0x17, 0x19, 0xff));
        assert_eq!(THEME_LIGHT_BACKGROUND, Color(0xff, 0xff, 0xff, 0xff));
        assert_eq!(theme_background(true), THEME_DARK_BACKGROUND);
        assert_eq!(theme_background(false), THEME_LIGHT_BACKGROUND);
    }

    #[test]
    fn saved_visible_bounds_are_restored() {
        let mut settings = empty_settings();
        settings.window.bounds = Some(rect(100.0, 80.0, 1200.0, 800.0));
        settings.window.maximized = true;
        let areas = vec![rect(0.0, 0.0, 1920.0, 1040.0)];
        let (bounds, maximized) = initial_geometry(&settings, &areas, areas.first());
        assert_eq!(bounds, rect(100.0, 80.0, 1200.0, 800.0));
        assert!(maximized);
    }

    #[test]
    fn offscreen_bounds_fall_back_to_centered_default() {
        let mut settings = empty_settings();
        settings.window.bounds = Some(rect(9000.0, 9000.0, 1200.0, 800.0));
        let areas = vec![rect(0.0, 0.0, 1920.0, 1040.0)];
        let (bounds, _) = initial_geometry(&settings, &areas, areas.first());
        assert_eq!(bounds.width, WINDOW_DEFAULT_WIDTH);
        assert_eq!(bounds.height, WINDOW_DEFAULT_HEIGHT);
        assert!(bounds.x >= 0.0 && bounds.y >= 0.0);
        assert!(bounds.x + bounds.width <= 1920.0);
        assert!(bounds.y + bounds.height <= 1040.0);
    }

    #[test]
    fn missing_bounds_use_default_and_small_saved_clamps_to_minimum() {
        let settings = empty_settings();
        let (bounds, maximized) = initial_geometry(&settings, &[], None);
        assert_eq!(
            bounds,
            rect(0.0, 0.0, WINDOW_DEFAULT_WIDTH, WINDOW_DEFAULT_HEIGHT)
        );
        assert!(!maximized);
        let mut settings = empty_settings();
        settings.window.bounds = Some(rect(10.0, 10.0, 500.0, 300.0));
        let areas = vec![rect(0.0, 0.0, 1920.0, 1040.0)];
        let (bounds, _) = initial_geometry(&settings, &areas, areas.first());
        assert_eq!(bounds.width, WINDOW_MIN_WIDTH);
        assert_eq!(bounds.height, WINDOW_MIN_HEIGHT);
    }
}
