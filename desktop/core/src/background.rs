use crate::local::paths::ServerPlatform;
use crate::local::private_fs;
use crate::settings::ServerKind;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const BACKGROUND_ARG: &str = "--background";
pub const MACOS_LAUNCH_AGENTS_DIR: &str = "Library/LaunchAgents";
pub const WINDOWS_RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BackgroundPlatform {
    Linux,
    Macos,
    Windows,
    Other(String),
}

impl BackgroundPlatform {
    pub fn from_name(name: &str) -> Self {
        match name {
            "linux" => Self::Linux,
            "macos" | "darwin" => Self::Macos,
            "windows" | "win32" => Self::Windows,
            other => Self::Other(other.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Other(name) => name,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoginItemSettings {
    pub open_at_login: bool,
    pub args: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoginItemErrorCode {
    UnsupportedPlatform,
    ExecUnavailable,
    WriteFailed,
}

impl LoginItemErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedPlatform => "unsupported_platform",
            Self::ExecUnavailable => "exec_unavailable",
            Self::WriteFailed => "write_failed",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoginItemResult {
    Ok {
        platform: BackgroundPlatform,
        autostart_path: Option<String>,
    },
    Err {
        code: LoginItemErrorCode,
        message: String,
    },
}

impl LoginItemResult {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok { .. })
    }

    pub fn autostart_path(&self) -> Option<&str> {
        match self {
            Self::Ok { autostart_path, .. } => autostart_path.as_deref(),
            Self::Err { .. } => None,
        }
    }

    pub fn error_code(&self) -> Option<LoginItemErrorCode> {
        match self {
            Self::Ok { .. } => None,
            Self::Err { code, .. } => Some(*code),
        }
    }
}

pub type EnvLookup<'a> = &'a dyn Fn(&str) -> Option<String>;

pub type SetLoginItemFn<'a> = &'a dyn Fn(LoginItemSettings) -> Result<(), String>;

pub type WriteAutostartFn<'a> = &'a dyn Fn(&str, &str) -> Result<(), String>;

pub type RemoveAutostartFn<'a> = &'a dyn Fn(&str) -> Result<(), String>;

pub struct ApplyLoginItemDeps<'a> {
    pub platform: BackgroundPlatform,
    pub enabled: bool,
    pub home_dir: &'a str,
    pub env: EnvLookup<'a>,
    pub executable_path: &'a str,
    pub executable_name: &'a str,
    pub product_name: &'a str,
    pub app_id: &'a str,
    pub set_login_item_settings: Option<SetLoginItemFn<'a>>,
    pub write_autostart_file: Option<WriteAutostartFn<'a>>,
    pub remove_autostart_file: Option<RemoveAutostartFn<'a>>,
}

pub struct LoginItemQueryDeps<'a> {
    pub platform: BackgroundPlatform,
    pub home_dir: &'a str,
    pub env: EnvLookup<'a>,
    pub executable_path: &'a str,
    pub executable_name: &'a str,
    pub product_name: &'a str,
    pub app_id: &'a str,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    let raw = value?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub fn parse_background_arg<S: AsRef<str>>(argv: &[S]) -> bool {
    argv.iter().any(|arg| arg.as_ref() == BACKGROUND_ARG)
}

pub fn should_hide_on_close(
    server_kind: Option<ServerKind>,
    keep_running: bool,
    server_active: bool,
) -> bool {
    server_kind == Some(ServerKind::Local) && keep_running && server_active
}

pub fn login_item_settings_for(enabled: bool) -> LoginItemSettings {
    LoginItemSettings {
        open_at_login: enabled,
        args: vec![BACKGROUND_ARG.to_string()],
    }
}

pub fn uses_login_item_settings(platform: &BackgroundPlatform) -> bool {
    matches!(
        platform,
        BackgroundPlatform::Macos | BackgroundPlatform::Windows
    )
}

pub fn resolve_background_exec_path(env: EnvLookup<'_>, executable_path: &str) -> Option<String> {
    let appimage = non_empty(env("APPIMAGE").as_deref());
    if appimage.is_some() {
        return appimage;
    }
    non_empty(Some(executable_path))
}

fn join_path(platform: &BackgroundPlatform, parts: &[&str]) -> String {
    if matches!(platform, BackgroundPlatform::Windows) {
        let mut joined = String::new();
        for part in parts {
            if part.is_empty() {
                continue;
            }
            if joined.is_empty() {
                joined.push_str(part);
            } else {
                if !joined.ends_with('\\') && !joined.ends_with('/') {
                    joined.push('\\');
                }
                joined.push_str(part.trim_start_matches(['\\', '/']));
            }
        }
        joined
    } else {
        let mut joined = String::new();
        for part in parts {
            if part.is_empty() {
                continue;
            }
            if joined.is_empty() {
                joined.push_str(part);
            } else {
                if !joined.ends_with('/') {
                    joined.push('/');
                }
                joined.push_str(part.trim_start_matches('/'));
            }
        }
        joined
    }
}

pub fn resolve_home_dir(platform: &BackgroundPlatform, env: EnvLookup<'_>) -> Option<String> {
    let server_platform = match platform {
        BackgroundPlatform::Windows => ServerPlatform::Windows,
        BackgroundPlatform::Macos => ServerPlatform::Macos,
        BackgroundPlatform::Linux => ServerPlatform::Linux,
        BackgroundPlatform::Other(_) => ServerPlatform::Linux,
    };
    crate::local::platform::home_dir_for(server_platform, env)
}

pub fn autostart_file_path(
    platform: &BackgroundPlatform,
    home_dir: &str,
    env: EnvLookup<'_>,
    executable_name: &str,
) -> String {
    let home = if home_dir.trim().is_empty() {
        resolve_home_dir(platform, env).unwrap_or_default()
    } else {
        home_dir.to_string()
    };
    let xdg_config_home = non_empty(env("XDG_CONFIG_HOME").as_deref());
    let config_home = xdg_config_home.unwrap_or_else(|| join_path(platform, &[&home, ".config"]));
    join_path(
        platform,
        &[
            &config_home,
            "autostart",
            &format!("{executable_name}.desktop"),
        ],
    )
}

fn needs_quoting(value: &str) -> bool {
    value
        .chars()
        .any(|character| matches!(character, ' ' | '\t' | '"' | '\\' | '$' | '`'))
}

fn escaped_desktop_exec(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '"' | '$' | '\\' | '`') {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

pub fn quote_desktop_exec_value(value: &str) -> String {
    if !needs_quoting(value) {
        return value.to_string();
    }
    format!("\"{}\"", escaped_desktop_exec(value))
}

pub fn render_autostart_desktop_entry(product_name: &str, exec_path: &str) -> String {
    let exec = format!("{} {}", quote_desktop_exec_value(exec_path), BACKGROUND_ARG);
    let lines = [
        "[Desktop Entry]".to_string(),
        "Type=Application".to_string(),
        format!("Name={product_name}"),
        format!("Exec={exec}"),
        "X-GNOME-Autostart-enabled=true".to_string(),
        "NoDisplay=false".to_string(),
    ];
    format!("{}\n", lines.join("\n"))
}

fn default_write_autostart_file(path: &str, content: &str) -> Result<(), String> {
    let file_path = Path::new(path);
    let directory = file_path
        .parent()
        .ok_or_else(|| "autostart directory is unavailable".to_string())?;
    private_fs::ensure_private_dir(directory, 0o700).map_err(|error| error.to_string())?;
    private_fs::write_file_with_mode(file_path, content.as_bytes(), 0o644)
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn default_remove_autostart_file(path: &str) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn macos_launch_agent_label(app_id: &str, executable_name: &str) -> String {
    non_empty(Some(app_id))
        .or_else(|| non_empty(Some(executable_name)))
        .unwrap_or_else(|| "pop-harness".to_string())
}

pub fn macos_launch_agent_path(home_dir: &str, app_id: &str, executable_name: &str) -> String {
    let label = macos_launch_agent_label(app_id, executable_name);
    join_path(
        &BackgroundPlatform::Macos,
        &[
            home_dir,
            "Library",
            "LaunchAgents",
            &format!("{label}.plist"),
        ],
    )
}

pub fn render_macos_launch_agent_plist(
    label: &str,
    executable_path: &str,
    args: &[String],
) -> String {
    let mut arguments = vec![format!("<string>{}</string>", xml_escape(executable_path))];
    for arg in args {
        arguments.push(format!("<string>{}</string>", xml_escape(arg)));
    }
    let mut lines = Vec::new();
    lines.push("<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_string());
    lines.push("<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">".to_string());
    lines.push("<plist version=\"1.0\">".to_string());
    lines.push("<dict>".to_string());
    lines.push("  <key>Label</key>".to_string());
    lines.push(format!("  <string>{}</string>", xml_escape(label)));
    lines.push("  <key>ProgramArguments</key>".to_string());
    lines.push(format!("  <array>{}</array>", arguments.join("")));
    lines.push("  <key>RunAtLoad</key>".to_string());
    lines.push("  <true/>".to_string());
    lines.push("</dict>".to_string());
    lines.push("</plist>".to_string());
    lines.join("\n") + "\n"
}

pub fn macos_login_item_enabled_content(
    content: &str,
    executable_path: &str,
    args: &[String],
) -> bool {
    content.contains("<key>RunAtLoad</key>")
        && content.contains("<true/>")
        && content.contains(&format!("<string>{}</string>", xml_escape(executable_path)))
        && args
            .iter()
            .all(|arg| content.contains(&format!("<string>{}</string>", xml_escape(arg))))
}

fn quote_windows_arg(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_string();
    }
    if value.chars().any(|character| character.is_whitespace()) {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

pub fn windows_run_value_name(product_name: &str, executable_name: &str) -> String {
    non_empty(Some(product_name))
        .or_else(|| non_empty(Some(executable_name)))
        .unwrap_or_else(|| "pop-harness".to_string())
}

pub fn render_windows_run_command(executable_path: &str, args: &[String]) -> String {
    let mut parts = vec![quote_windows_arg(executable_path)];
    for arg in args {
        parts.push(quote_windows_arg(arg));
    }
    parts.join(" ")
}

pub fn windows_run_entry_enabled_content(value: Option<&str>) -> bool {
    value.is_some_and(|text| !text.trim().is_empty() && text.contains(BACKGROUND_ARG))
}

fn resolve_login_home(platform: &BackgroundPlatform, home_dir: &str, env: EnvLookup<'_>) -> String {
    let trimmed = home_dir.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    resolve_home_dir(platform, env).unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn windows_set_run_entry(value_name: &str, command: &str) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let key = current_user
        .open_subkey_with_flags(WINDOWS_RUN_KEY, KEY_SET_VALUE)
        .map_err(|error| error.to_string())?;
    key.set_value(value_name, &command)
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
fn windows_remove_run_entry(value_name: &str) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let key = current_user
        .open_subkey_with_flags(WINDOWS_RUN_KEY, KEY_SET_VALUE)
        .map_err(|error| error.to_string())?;
    match key.delete_value(value_name) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

#[cfg(target_os = "windows")]
fn windows_read_run_entry(value_name: &str) -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
    let current_user = RegKey::predef(HKEY_CURRENT_USER);
    let key = current_user
        .open_subkey_with_flags(WINDOWS_RUN_KEY, KEY_READ)
        .ok()?;
    key.get_value::<String, _>(value_name).ok()
}

#[cfg(not(target_os = "windows"))]
fn windows_set_run_entry(_value_name: &str, _command: &str) -> Result<(), String> {
    Err("Windows start at login is unavailable on this platform".to_string())
}

#[cfg(not(target_os = "windows"))]
fn windows_remove_run_entry(_value_name: &str) -> Result<(), String> {
    Err("Windows start at login is unavailable on this platform".to_string())
}

#[cfg(not(target_os = "windows"))]
fn windows_read_run_entry(_value_name: &str) -> Option<String> {
    None
}

fn apply_macos_login_item(deps: &ApplyLoginItemDeps<'_>) -> LoginItemResult {
    let home = resolve_login_home(&deps.platform, deps.home_dir, deps.env);
    if home.is_empty() {
        return LoginItemResult::Err {
            code: LoginItemErrorCode::WriteFailed,
            message: "home directory is unavailable".to_string(),
        };
    }
    let path = macos_launch_agent_path(&home, deps.app_id, deps.executable_name);
    if !deps.enabled {
        return match default_remove_autostart_file(&path) {
            Ok(()) => LoginItemResult::Ok {
                platform: deps.platform.clone(),
                autostart_path: Some(path),
            },
            Err(message) => LoginItemResult::Err {
                code: LoginItemErrorCode::WriteFailed,
                message,
            },
        };
    }
    let Some(executable) = non_empty(Some(deps.executable_path)) else {
        return LoginItemResult::Err {
            code: LoginItemErrorCode::ExecUnavailable,
            message: "no executable path is available for login item".to_string(),
        };
    };
    let label = macos_launch_agent_label(deps.app_id, deps.executable_name);
    let args = login_item_settings_for(true).args;
    let content = render_macos_launch_agent_plist(&label, &executable, &args);
    match default_write_autostart_file(&path, &content) {
        Ok(()) => LoginItemResult::Ok {
            platform: deps.platform.clone(),
            autostart_path: Some(path),
        },
        Err(message) => LoginItemResult::Err {
            code: LoginItemErrorCode::WriteFailed,
            message,
        },
    }
}

fn apply_windows_login_item(deps: &ApplyLoginItemDeps<'_>) -> LoginItemResult {
    let value_name = windows_run_value_name(deps.product_name, deps.executable_name);
    let path = format!("HKCU\\{}\\{}", WINDOWS_RUN_KEY, value_name);
    if !deps.enabled {
        return match windows_remove_run_entry(&value_name) {
            Ok(()) => LoginItemResult::Ok {
                platform: deps.platform.clone(),
                autostart_path: Some(path),
            },
            Err(message) => LoginItemResult::Err {
                code: LoginItemErrorCode::WriteFailed,
                message,
            },
        };
    }
    let Some(executable) = non_empty(Some(deps.executable_path)) else {
        return LoginItemResult::Err {
            code: LoginItemErrorCode::ExecUnavailable,
            message: "no executable path is available for login item".to_string(),
        };
    };
    let command = render_windows_run_command(&executable, &[BACKGROUND_ARG.to_string()]);
    match windows_set_run_entry(&value_name, &command) {
        Ok(()) => LoginItemResult::Ok {
            platform: deps.platform.clone(),
            autostart_path: Some(path),
        },
        Err(message) => LoginItemResult::Err {
            code: LoginItemErrorCode::WriteFailed,
            message,
        },
    }
}

pub fn login_item_enabled(deps: &LoginItemQueryDeps<'_>) -> bool {
    let expected = resolve_background_exec_path(deps.env, deps.executable_path);
    match deps.platform {
        BackgroundPlatform::Macos => {
            let home = resolve_login_home(&deps.platform, deps.home_dir, deps.env);
            if home.is_empty() {
                return false;
            }
            let path = macos_launch_agent_path(&home, deps.app_id, deps.executable_name);
            let Ok(content) = fs::read_to_string(&path) else {
                return false;
            };
            let args = login_item_settings_for(true).args;
            match expected.as_deref() {
                Some(executable) => macos_login_item_enabled_content(&content, executable, &args),
                None => false,
            }
        }
        BackgroundPlatform::Windows => {
            let value_name = windows_run_value_name(deps.product_name, deps.executable_name);
            let Some(content) = windows_read_run_entry(&value_name) else {
                return false;
            };
            if !windows_run_entry_enabled_content(Some(content.as_str())) {
                return false;
            }
            match expected.as_deref() {
                Some(executable) => content.contains(executable),
                None => false,
            }
        }
        BackgroundPlatform::Linux => {
            let home = resolve_login_home(&deps.platform, deps.home_dir, deps.env);
            if home.is_empty() {
                return false;
            }
            let path = autostart_file_path(&deps.platform, &home, deps.env, deps.executable_name);
            let Ok(content) = fs::read_to_string(&path) else {
                return false;
            };
            let Some(executable) = expected.as_deref() else {
                return false;
            };
            content.contains(executable) && content.contains(BACKGROUND_ARG)
        }
        BackgroundPlatform::Other(_) => false,
    }
}

pub fn apply_login_item(deps: &ApplyLoginItemDeps<'_>) -> LoginItemResult {
    if let Some(setter) = deps.set_login_item_settings {
        if let Err(message) = setter(login_item_settings_for(deps.enabled)) {
            return LoginItemResult::Err {
                code: LoginItemErrorCode::WriteFailed,
                message,
            };
        }
        return LoginItemResult::Ok {
            platform: deps.platform.clone(),
            autostart_path: None,
        };
    }
    match deps.platform {
        BackgroundPlatform::Macos => return apply_macos_login_item(deps),
        BackgroundPlatform::Windows => return apply_windows_login_item(deps),
        BackgroundPlatform::Linux => {}
        BackgroundPlatform::Other(_) => {
            return LoginItemResult::Err {
                code: LoginItemErrorCode::UnsupportedPlatform,
                message: format!(
                    "start at login is not supported on {}",
                    deps.platform.as_str()
                ),
            };
        }
    }
    let path = autostart_file_path(
        &deps.platform,
        deps.home_dir,
        deps.env,
        deps.executable_name,
    );
    if !deps.enabled {
        let remove_hook = deps.remove_autostart_file;
        let result = match remove_hook {
            Some(remove) => remove(&path),
            None => default_remove_autostart_file(&path),
        };
        if let Err(message) = result {
            return LoginItemResult::Err {
                code: LoginItemErrorCode::WriteFailed,
                message,
            };
        }
        return LoginItemResult::Ok {
            platform: deps.platform.clone(),
            autostart_path: Some(path),
        };
    }
    let Some(exec_path) = resolve_background_exec_path(deps.env, deps.executable_path) else {
        return LoginItemResult::Err {
            code: LoginItemErrorCode::ExecUnavailable,
            message: "no executable path is available for autostart".to_string(),
        };
    };
    let content = render_autostart_desktop_entry(deps.product_name, &exec_path);
    let writer = deps.write_autostart_file;
    let result = match writer {
        Some(write) => write(&path, &content),
        None => default_write_autostart_file(&path, &content),
    };
    if let Err(message) = result {
        return LoginItemResult::Err {
            code: LoginItemErrorCode::WriteFailed,
            message,
        };
    }
    LoginItemResult::Ok {
        platform: deps.platform.clone(),
        autostart_path: Some(path),
    }
}

pub trait BackgroundModeDeps: Send + Sync {
    fn server_kind(&self) -> Option<ServerKind>;
    fn is_keep_running(&self) -> bool;
    fn is_server_active(&self) -> bool;
    fn hide_window(&self);
    fn present_window(&self);
    fn reopen_window(&self);
    fn has_window(&self) -> bool;
    fn sync_tray(&self, visible: bool);
}

pub struct BackgroundMode {
    deps: Arc<dyn BackgroundModeDeps>,
    backgrounded: AtomicBool,
}

impl BackgroundMode {
    pub fn new(deps: Arc<dyn BackgroundModeDeps>) -> Self {
        Self {
            deps,
            backgrounded: AtomicBool::new(false),
        }
    }

    pub fn is_backgrounded(&self) -> bool {
        self.backgrounded.load(Ordering::SeqCst)
    }

    pub fn close_interceptor(&self) -> bool {
        let hide = should_hide_on_close(
            self.deps.server_kind(),
            self.deps.is_keep_running(),
            self.deps.is_server_active(),
        );
        if !hide {
            return false;
        }
        self.deps.hide_window();
        self.backgrounded.store(true, Ordering::SeqCst);
        self.deps.sync_tray(true);
        true
    }

    pub fn present_or_reopen(&self) {
        if self.deps.has_window() {
            self.deps.present_window();
        } else {
            self.deps.reopen_window();
        }
        self.backgrounded.store(false, Ordering::SeqCst);
        self.deps.sync_tray(self.tray_visible());
    }

    pub fn handle_activate(&self) {
        self.present_or_reopen();
    }

    pub fn handle_second_instance(&self) {
        self.present_or_reopen();
    }

    pub fn handle_dock_reopen(&self) {
        self.present_or_reopen();
    }

    pub fn sync_tray(&self) {
        self.deps.sync_tray(self.tray_visible());
    }

    fn tray_visible(&self) -> bool {
        crate::tray::tray_should_be_visible(
            self.backgrounded.load(Ordering::SeqCst),
            self.deps.is_server_active(),
        )
    }
}
