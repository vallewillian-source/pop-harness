use crate::local::paths::ServerPlatform;

pub const WINDOWS_CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn windows_hidden_console_flags() -> u32 {
    WINDOWS_CREATE_NO_WINDOW
}

#[cfg(target_os = "windows")]
pub fn hide_console(command: &mut tokio::process::Command) {
    command.creation_flags(WINDOWS_CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
pub fn hide_console(_command: &mut tokio::process::Command) {}

#[cfg(target_os = "windows")]
pub fn hide_console_std(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(WINDOWS_CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
pub fn hide_console_std(_command: &mut std::process::Command) {}

#[cfg(target_os = "windows")]
pub fn kill_process_tree(pid: u32) {
    let mut command = std::process::Command::new("taskkill");
    command
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    hide_console_std(&mut command);
    let _ = command.status();
}

#[cfg(not(target_os = "windows"))]
pub fn kill_process_tree(_pid: u32) {}

fn non_empty(value: Option<String>) -> Option<String> {
    let raw = value?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn parse_passwd_home(content: &str, uid: u32) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = trimmed.split(':').collect();
        if fields.len() < 7 {
            continue;
        }
        if let Ok(entry_uid) = fields[2].parse::<u32>()
            && entry_uid == uid
        {
            let home = fields[5].trim();
            if !home.is_empty() {
                return Some(home.to_string());
            }
        }
    }
    None
}

#[cfg(unix)]
fn passwd_home_for_current_user() -> Option<String> {
    let uid = rustix::process::getuid().as_raw();
    let content = std::fs::read_to_string("/etc/passwd").ok()?;
    parse_passwd_home(&content, uid)
}

#[cfg(not(unix))]
fn passwd_home_for_current_user() -> Option<String> {
    None
}

fn join_drive_home(drive: Option<String>, path: Option<String>) -> Option<String> {
    let drive = non_empty(drive)?;
    let path = non_empty(path)?;
    let mut joined = drive.trim_end_matches(['\\', '/']).to_string();
    let rest = path.trim_start_matches(['\\', '/']);
    if !rest.is_empty() {
        joined.push('\\');
        joined.push_str(rest);
    }
    Some(joined)
}

pub fn windows_home_dir(lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    non_empty(lookup("USERPROFILE"))
        .or_else(|| join_drive_home(lookup("HOMEDRIVE"), lookup("HOMEPATH")))
        .or_else(|| non_empty(lookup("HOME")))
}

pub fn posix_home_dir(lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    non_empty(lookup("HOME")).or_else(passwd_home_for_current_user)
}

pub fn home_dir_for(
    platform: ServerPlatform,
    lookup: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    match platform {
        ServerPlatform::Windows => windows_home_dir(lookup),
        ServerPlatform::Linux | ServerPlatform::Macos => posix_home_dir(lookup),
    }
}

pub fn home_dir(lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    home_dir_for(ServerPlatform::current(), lookup)
}

pub fn system_home_dir() -> Option<String> {
    home_dir(&|name| std::env::var(name).ok())
}
