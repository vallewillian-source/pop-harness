use tauri::{AppHandle, RunEvent, Window, WindowEvent};

pub fn handle_window_event(_window: &Window, _event: &WindowEvent) {}

pub fn handle_run_event(_app_handle: &AppHandle, _event: &RunEvent) {}
