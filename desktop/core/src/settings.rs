use crate::geometry::{WindowBounds, normalize_window_bounds, normalize_window_bounds_value};
use crate::url::{NormalizeServerInputResult, normalize_server_input};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SETTINGS_SCHEMA: u32 = 2;
pub const SETTINGS_SCHEMA_LEGACY: u32 = 1;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WindowState {
    pub bounds: Option<WindowBounds>,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum ServerKind {
    #[serde(rename = "remote")]
    Remote,
    #[serde(rename = "local")]
    Local,
}

impl ServerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Remote => "remote",
            Self::Local => "local",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct LocalSettings {
    #[serde(rename = "startAtLogin")]
    pub start_at_login: bool,
    #[serde(rename = "keepRunning")]
    pub keep_running: bool,
}

pub fn default_local_settings() -> LocalSettings {
    LocalSettings {
        start_at_login: false,
        keep_running: false,
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Settings {
    pub schema: u32,
    pub server: Option<String>,
    #[serde(rename = "serverKind")]
    pub server_kind: Option<ServerKind>,
    pub window: WindowState,
    pub local: LocalSettings,
}

pub fn empty_settings() -> Settings {
    Settings {
        schema: SETTINGS_SCHEMA,
        server: None,
        server_kind: None,
        window: WindowState {
            bounds: None,
            maximized: false,
        },
        local: default_local_settings(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsError {
    InvalidPayload,
    InvalidServerOrigin,
    Io(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPayload => f.write_str("Invalid settings payload"),
            Self::InvalidServerOrigin => f.write_str("Invalid server origin"),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SettingsError {}

impl From<std::io::Error> for SettingsError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

fn is_canonical_server_origin(value: &Value) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if text.is_empty() {
        return false;
    }
    match normalize_server_input(text) {
        NormalizeServerInputResult::Ok { origin, .. } => origin == text,
        NormalizeServerInputResult::Err(_) => false,
    }
}

fn has_only_keys(record: &serde_json::Map<String, Value>, allowed: &[&str]) -> bool {
    record.keys().all(|key| allowed.contains(&key.as_str()))
}

fn parse_window_state(value: &Value) -> Option<WindowState> {
    let record = value.as_object()?;
    if !has_only_keys(record, &["bounds", "maximized"]) {
        return None;
    }
    let maximized = record.get("maximized")?.as_bool()?;
    let bounds_value = record.get("bounds")?;
    let bounds = if bounds_value.is_null() {
        None
    } else {
        let normalized = normalize_window_bounds(bounds_value)?;
        let bounds_record = bounds_value.as_object()?;
        if !has_only_keys(bounds_record, &["x", "y", "width", "height"]) {
            return None;
        }
        Some(normalized)
    };
    Some(WindowState { bounds, maximized })
}

fn parse_local_settings(value: &Value) -> Option<LocalSettings> {
    let record = value.as_object()?;
    if !has_only_keys(record, &["startAtLogin", "keepRunning"]) {
        return None;
    }
    Some(LocalSettings {
        start_at_login: record.get("startAtLogin")?.as_bool()?,
        keep_running: record.get("keepRunning")?.as_bool()?,
    })
}

fn parse_server_kind(value: &Value) -> Option<Option<ServerKind>> {
    if value.is_null() {
        return Some(None);
    }
    match value.as_str() {
        Some("remote") => Some(Some(ServerKind::Remote)),
        Some("local") => Some(Some(ServerKind::Local)),
        _ => None,
    }
}

pub fn parse_settings(input: &Value) -> Option<Settings> {
    let record = input.as_object()?;
    let schema = record.get("schema")?;
    if schema.as_u64() == Some(u64::from(SETTINGS_SCHEMA_LEGACY))
        || (schema.as_i64() == Some(1) && schema.as_u64().is_none() && schema.is_number())
    {
        if !has_only_keys(record, &["schema", "server", "window"]) {
            return None;
        }
        let server_value = record.get("server")?;
        let server = if server_value.is_null() {
            None
        } else if is_canonical_server_origin(server_value) {
            Some(server_value.as_str()?.to_string())
        } else {
            return None;
        };
        let window = parse_window_state(record.get("window")?)?;
        return Some(Settings {
            schema: SETTINGS_SCHEMA,
            server_kind: if server.is_none() {
                None
            } else {
                Some(ServerKind::Remote)
            },
            server,
            window,
            local: default_local_settings(),
        });
    }
    if schema.as_u64() != Some(u64::from(SETTINGS_SCHEMA)) && schema.as_i64() != Some(2) {
        return None;
    }
    if !has_only_keys(
        record,
        &["schema", "server", "serverKind", "window", "local"],
    ) {
        return None;
    }
    let server_value = record.get("server")?;
    let server = if server_value.is_null() {
        None
    } else if is_canonical_server_origin(server_value) {
        Some(server_value.as_str()?.to_string())
    } else {
        return None;
    };
    let server_kind = parse_server_kind(record.get("serverKind")?)?;
    if server_kind == Some(ServerKind::Remote) && server.is_none() {
        return None;
    }
    if server_kind.is_none() && server.is_some() {
        return None;
    }
    let window = parse_window_state(record.get("window")?)?;
    let local = parse_local_settings(record.get("local")?)?;
    Some(Settings {
        schema: SETTINGS_SCHEMA,
        server,
        server_kind,
        window,
        local,
    })
}

pub fn settings_to_value(settings: &Settings) -> Value {
    json!({
        "schema": settings.schema,
        "server": settings.server,
        "serverKind": settings.server_kind.as_ref().map(|kind| kind.as_str()),
        "window": {
            "bounds": settings.window.bounds,
            "maximized": settings.window.maximized,
        },
        "local": {
            "startAtLogin": settings.local.start_at_login,
            "keepRunning": settings.local.keep_running,
        },
    })
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_random_hex() -> String {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut state = nanos
        ^ (std::process::id() as u64).rotate_left(23)
        ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut out = String::new();
    for _ in 0..12 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push_str(&format!("{:x}", state & 0xf));
    }
    out
}

#[cfg(unix)]
fn set_mode_0600(path: &Path) -> Result<(), SettingsError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode_0600(_path: &Path) -> Result<(), SettingsError> {
    Ok(())
}

fn write_settings_atomically(file_path: &Path, settings: &Settings) -> Result<(), SettingsError> {
    let dir = file_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    create_private_dir(&dir)?;
    let basename = file_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "settings.json".to_string());
    let mut payload =
        serde_json::to_string_pretty(settings).map_err(|e| SettingsError::Io(e.to_string()))?;
    payload.push('\n');
    let mut last_error: Option<SettingsError> = None;
    for _ in 0..8 {
        let temp_path = dir.join(format!(
            ".{}.{}.{}.tmp",
            basename,
            std::process::id(),
            temp_random_hex()
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temp_path) {
            Ok(mut file) => {
                let outcome = (|| -> Result<(), SettingsError> {
                    file.write_all(payload.as_bytes())?;
                    file.sync_all()?;
                    drop(file);
                    set_mode_0600(&temp_path)?;
                    fs::rename(&temp_path, file_path)?;
                    set_mode_0600(file_path)?;
                    Ok(())
                })();
                if outcome.is_ok() {
                    return Ok(());
                }
                let _ = fs::remove_file(&temp_path);
                return outcome;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(SettingsError::Io(error.to_string()));
                continue;
            }
            Err(error) => return Err(SettingsError::Io(error.to_string())),
        }
    }
    Err(last_error
        .unwrap_or_else(|| SettingsError::Io("could not create temporary file".to_string())))
}

fn create_private_dir(dir: &Path) -> Result<(), SettingsError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

pub struct SettingsStore {
    file_path: PathBuf,
    current: Option<Settings>,
}

impl SettingsStore {
    pub fn new(file_path: PathBuf) -> Self {
        Self {
            file_path,
            current: None,
        }
    }

    pub fn file_path(&self) -> &Path {
        &self.file_path
    }

    pub fn load(&mut self) -> Settings {
        if let Some(current) = &self.current {
            return current.clone();
        }
        let empty = empty_settings();
        if !self.file_path.exists() {
            self.current = Some(empty.clone());
            return empty;
        }
        let parsed_result: Result<Value, serde_json::Error> =
            match fs::read_to_string(&self.file_path) {
                Ok(text) => serde_json::from_str(&text),
                Err(_) => Err(serde_json::from_str::<Value>("invalid").unwrap_err()),
            };
        let corrupt = parsed_result.is_err();
        let parsed = parsed_result.ok();
        let validated = if corrupt {
            None
        } else {
            parsed.as_ref().and_then(parse_settings)
        };
        let Some(validated) = validated else {
            self.current = Some(empty.clone());
            let _ = write_settings_atomically(&self.file_path, &empty);
            return empty;
        };
        self.current = Some(validated.clone());
        let needs_rewrite = match &parsed {
            Some(value) => {
                value.as_object().is_none()
                    || value.get("schema").and_then(|s| s.as_u64())
                        != Some(u64::from(SETTINGS_SCHEMA))
            }
            None => true,
        };
        if needs_rewrite {
            let _ = write_settings_atomically(&self.file_path, &validated);
        }
        validated
    }

    pub fn get(&mut self) -> Settings {
        self.load()
    }

    pub fn save(&mut self, settings: &Settings) -> Result<Settings, SettingsError> {
        if let Some(bounds) = &settings.window.bounds
            && normalize_window_bounds_value(bounds).is_none()
        {
            return Err(SettingsError::InvalidPayload);
        }
        let value = settings_to_value(settings);
        let Some(validated) = parse_settings(&value) else {
            return Err(SettingsError::InvalidPayload);
        };
        write_settings_atomically(&self.file_path, &validated)?;
        self.current = Some(validated.clone());
        Ok(validated)
    }

    pub fn set_server(&mut self, server: Option<&str>) -> Result<Settings, SettingsError> {
        if let Some(origin) = server {
            let value = json!(origin);
            if !is_canonical_server_origin(&value) {
                return Err(SettingsError::InvalidServerOrigin);
            }
        }
        let mut current = self.load();
        current.server = server.map(|value| value.to_string());
        current.server_kind = if server.is_none() {
            None
        } else {
            Some(ServerKind::Remote)
        };
        self.save(&current)
    }

    pub fn set_window_state(
        &mut self,
        window_state: WindowState,
    ) -> Result<Settings, SettingsError> {
        let mut current = self.load();
        current.window = window_state;
        self.save(&current)
    }

    pub fn set_local_settings(&mut self, local: LocalSettings) -> Result<Settings, SettingsError> {
        let mut current = self.load();
        current.local = local;
        self.save(&current)
    }

    pub fn set_server_kind(
        &mut self,
        server_kind: Option<ServerKind>,
    ) -> Result<Settings, SettingsError> {
        let mut current = self.load();
        match server_kind {
            Some(ServerKind::Local) => {
                current.server = None;
                current.server_kind = Some(ServerKind::Local);
                self.save(&current)
            }
            Some(ServerKind::Remote) if current.server.is_some() => {
                current.server_kind = Some(ServerKind::Remote);
                self.save(&current)
            }
            Some(ServerKind::Remote) | None => {
                current.server = None;
                current.server_kind = None;
                self.save(&current)
            }
        }
    }
}
