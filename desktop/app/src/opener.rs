use poph_desktop_tauri_core::local::paths::ServerPlatform;
use poph_desktop_tauri_core::opener::open_command;
use std::process::{Command, Stdio};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn open_path(target: &str) -> Result<(), String> {
    open_path_linux(target)
}

#[cfg(target_os = "macos")]
pub fn open_path(target: &str) -> Result<(), String> {
    open_path_macos(target)
}

#[cfg(target_os = "windows")]
pub fn open_path(target: &str) -> Result<(), String> {
    open_path_windows(target)
}

fn spawn_plan(platform: ServerPlatform, target: &str) -> Result<(), String> {
    let plan = open_command(platform, target);
    Command::new(plan.program)
        .args(&plan.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn open_path_linux(target: &str) -> Result<(), String> {
    spawn_plan(ServerPlatform::Linux, target)
}

#[cfg(target_os = "macos")]
pub fn open_path_macos(target: &str) -> Result<(), String> {
    spawn_plan(ServerPlatform::Macos, target)
}

#[cfg(target_os = "windows")]
pub fn open_path_windows(target: &str) -> Result<(), String> {
    spawn_plan(ServerPlatform::Windows, target)
}
