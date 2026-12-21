use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const WINDOW_DEFAULT_WIDTH: f64 = 1440.0;
pub const WINDOW_DEFAULT_HEIGHT: f64 = 900.0;
pub const WINDOW_MIN_WIDTH: f64 = 960.0;
pub const WINDOW_MIN_HEIGHT: f64 = 640.0;

const MIN_VISIBLE_WIDTH: f64 = 100.0;
const MIN_VISIBLE_HEIGHT: f64 = 50.0;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub type WindowBounds = Rect;

fn finite_number(value: Option<&Value>) -> Option<f64> {
    let number = value?.as_f64()?;
    if number.is_finite() {
        Some(number)
    } else {
        None
    }
}

pub fn normalize_window_bounds(input: &Value) -> Option<WindowBounds> {
    let record = input.as_object()?;
    let x = finite_number(record.get("x"))?;
    let y = finite_number(record.get("y"))?;
    let width = finite_number(record.get("width"))?;
    let height = finite_number(record.get("height"))?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(WindowBounds {
        x,
        y,
        width,
        height,
    })
}

pub fn normalize_window_bounds_value(bounds: &WindowBounds) -> Option<WindowBounds> {
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.width.is_finite()
        || !bounds.height.is_finite()
        || bounds.width <= 0.0
        || bounds.height <= 0.0
    {
        return None;
    }
    Some(*bounds)
}

fn intersection_size(a: &Rect, b: &Rect) -> (f64, f64) {
    let left = a.x.max(b.x);
    let right = (a.x + a.width).min(b.x + b.width);
    let top = a.y.max(b.y);
    let bottom = (a.y + a.height).min(b.y + b.height);
    ((right - left).max(0.0), (bottom - top).max(0.0))
}

pub fn is_bounds_visible(bounds: &WindowBounds, work_areas: &[Rect]) -> bool {
    for area in work_areas {
        let (width, height) = intersection_size(bounds, area);
        if width >= MIN_VISIBLE_WIDTH && height >= MIN_VISIBLE_HEIGHT {
            return true;
        }
    }
    false
}

pub fn restore_window_bounds(saved: &Value, work_areas: &[Rect]) -> Option<WindowBounds> {
    let normalized = normalize_window_bounds(saved)?;
    let clamped = WindowBounds {
        x: normalized.x,
        y: normalized.y,
        width: WINDOW_MIN_WIDTH.max(normalized.width.round()),
        height: WINDOW_MIN_HEIGHT.max(normalized.height.round()),
    };
    if !is_bounds_visible(&clamped, work_areas) {
        return None;
    }
    Some(clamped)
}

pub fn restore_window_bounds_typed(
    saved: &WindowBounds,
    work_areas: &[Rect],
) -> Option<WindowBounds> {
    let normalized = normalize_window_bounds_value(saved)?;
    let clamped = WindowBounds {
        x: normalized.x,
        y: normalized.y,
        width: WINDOW_MIN_WIDTH.max(normalized.width.round()),
        height: WINDOW_MIN_HEIGHT.max(normalized.height.round()),
    };
    if !is_bounds_visible(&clamped, work_areas) {
        return None;
    }
    Some(clamped)
}

pub fn default_window_bounds(primary_work_area: Option<&Rect>) -> WindowBounds {
    let width = WINDOW_DEFAULT_WIDTH;
    let height = WINDOW_DEFAULT_HEIGHT;
    let Some(area) = primary_work_area else {
        return WindowBounds {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
    };
    let usable_width = WINDOW_MIN_WIDTH.max(width.min(area.width));
    let usable_height = WINDOW_MIN_HEIGHT.max(height.min(area.height));
    WindowBounds {
        x: (area.x + ((area.width - usable_width) / 2.0).max(0.0)).round(),
        y: (area.y + ((area.height - usable_height) / 2.0).max(0.0)).round(),
        width: usable_width,
        height: usable_height,
    }
}

pub fn choose_initial_bounds(
    saved: &Value,
    work_areas: &[Rect],
    primary_work_area: Option<&Rect>,
) -> WindowBounds {
    if let Some(restored) = restore_window_bounds(saved, work_areas) {
        return restored;
    }
    let fallback = primary_work_area.or_else(|| work_areas.first());
    default_window_bounds(fallback)
}
