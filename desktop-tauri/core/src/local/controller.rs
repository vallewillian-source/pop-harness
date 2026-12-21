use crate::local::binaries::{ResolveBinariesInput, path_exists, resolve_server_binaries};
use crate::local::child_env::{ChildEnvSecrets, LlmKeySecret, build_child_env};
use crate::local::llm_test::{
    LlmConnectionErrorCode, LlmConnectionOptions, LlmConnectionResult, LlmHttpClient,
    is_valid_llm_base, test_llm_connection,
};
use crate::local::paths::{ServerPaths, ServerPlatform};
use crate::local::provisioner::{
    CancelToken, ProvisionError, ProvisionLlm, ProvisionOptions, ProvisionOrganization,
    ProvisionStepOutcome, parse_config_facts, run_provision_step,
};
use crate::local::secrets::{
    SecretsOptions, SecretsPatch, ensure_secrets, load_secrets, update_secrets,
};
use crate::local::state::{read_local_server_state, write_local_server_state};
use crate::local::supervisor::{
    EnvProvider, LocalServerSupervisor, StateListener, SupervisorOptions, SupervisorState,
};
use crate::local::types::{
    DEFAULT_LLM_KEY_ENV, LocalServerEnv, LocalServerState, LocalServerStatus, PROVISION_STEP_IDS,
    ProvisionStepId, empty_local_server_state, format_iso_timestamp, now_epoch_ms,
};
use crate::probe::HttpClient;
use crate::settings::{LocalSettings, ServerKind, Settings, SettingsError, SettingsStore};
use async_trait::async_trait;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value, json};
use std::fmt;
use std::fs::{self, DirBuilder};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const MAX_ORGANIZATION_NAME: usize = 200;
pub const MAX_DEPARTMENT_NAME: usize = 200;
pub const MAX_LLM_MODEL: usize = 256;
pub const MAX_LLM_URL: usize = 2048;
pub const MAX_LLM_KEY: usize = 8192;
pub const MAX_LOCALE: usize = 16;

pub trait LocalSettingsStore: Send + Sync {
    fn get(&self) -> Settings;
    fn set_local_settings(&self, local: LocalSettings) -> Result<Settings, SettingsError>;
    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, SettingsError>;
}

impl LocalSettingsStore for Mutex<SettingsStore> {
    fn get(&self) -> Settings {
        self.lock().expect("settings lock").get()
    }

    fn set_local_settings(&self, local: LocalSettings) -> Result<Settings, SettingsError> {
        self.lock()
            .expect("settings lock")
            .set_local_settings(local)
    }

    fn set_server_kind(&self, server_kind: Option<ServerKind>) -> Result<Settings, SettingsError> {
        self.lock()
            .expect("settings lock")
            .set_server_kind(server_kind)
    }
}

#[async_trait]
pub trait SupervisorLike: Send + Sync {
    fn get_state(&self) -> SupervisorState;
    async fn start(&self) -> Result<SupervisorState, String>;
    async fn stop(&self) -> Result<SupervisorState, String>;
    async fn stop_for_quit(&self) -> Result<SupervisorState, String>;
    fn on_state_change(&self, listener: StateListener) -> u64;
    fn remove_listener(&self, id: u64);
}

#[async_trait]
impl SupervisorLike for LocalServerSupervisor {
    fn get_state(&self) -> SupervisorState {
        LocalServerSupervisor::get_state(self)
    }

    async fn start(&self) -> Result<SupervisorState, String> {
        Ok(LocalServerSupervisor::start(self).await)
    }

    async fn stop(&self) -> Result<SupervisorState, String> {
        Ok(LocalServerSupervisor::stop(self).await)
    }

    async fn stop_for_quit(&self) -> Result<SupervisorState, String> {
        Ok(LocalServerSupervisor::stop_for_quit(self).await)
    }

    fn on_state_change(&self, listener: StateListener) -> u64 {
        LocalServerSupervisor::on_state_change(self, listener)
    }

    fn remove_listener(&self, id: u64) {
        LocalServerSupervisor::remove_listener(self, id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BinaryPathResolution {
    Ok { path: String },
    Err { message: String },
}

pub type ProvisionStepFn = Arc<
    dyn Fn(
            ProvisionStepId,
            ProvisionOptions,
        ) -> Pin<Box<dyn Future<Output = Result<ProvisionStepOutcome, String>> + Send>>
        + Send
        + Sync,
>;

pub type CreateSupervisorFn =
    Arc<dyn Fn(SupervisorOptions) -> Arc<dyn SupervisorLike> + Send + Sync>;

pub type OpenPathFn = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

pub type StartAtLoginFn = Arc<dyn Fn(bool) + Send + Sync>;

pub type ReadStateFn = Arc<dyn Fn(&str) -> LocalServerState + Send + Sync>;

pub type ResolveBinaryFn = Arc<dyn Fn() -> BinaryPathResolution + Send + Sync>;

pub type NowFn = Arc<dyn Fn() -> String + Send + Sync>;

pub struct LocalControllerOptions {
    pub paths: ServerPaths,
    pub store: Arc<dyn LocalSettingsStore>,
    pub platform: ServerPlatform,
    pub parent_env: LocalServerEnv,
    pub secrets: SecretsOptions,
    pub resolve_binary: Option<ResolveBinaryFn>,
    pub is_packaged: bool,
    pub resources_path: Option<String>,
    pub dev_binary_dir: Option<String>,
    pub supervisor_http: Option<Arc<dyn HttpClient + Send + Sync>>,
    pub llm_http: Option<Arc<dyn LlmHttpClient>>,
    pub open_path: Option<OpenPathFn>,
    pub provision_step: Option<ProvisionStepFn>,
    pub create_supervisor: Option<CreateSupervisorFn>,
    pub read_state: Option<ReadStateFn>,
    pub default_locale: Option<String>,
    pub now: Option<NowFn>,
    pub on_start_at_login_change: Option<StartAtLoginFn>,
}

impl LocalControllerOptions {
    pub fn new(paths: ServerPaths, store: Arc<dyn LocalSettingsStore>) -> Self {
        Self {
            paths,
            store,
            platform: ServerPlatform::current(),
            parent_env: LocalServerEnv::new(),
            secrets: SecretsOptions::file_only(),
            resolve_binary: None,
            is_packaged: false,
            resources_path: None,
            dev_binary_dir: None,
            supervisor_http: None,
            llm_http: None,
            open_path: None,
            provision_step: None,
            create_supervisor: None,
            read_state: None,
            default_locale: None,
            now: None,
            on_start_at_login_change: None,
        }
    }

    pub fn with_platform(mut self, platform: ServerPlatform) -> Self {
        self.platform = platform;
        self
    }

    pub fn with_parent_env(mut self, parent_env: LocalServerEnv) -> Self {
        self.parent_env = parent_env;
        self
    }

    pub fn with_secrets(mut self, secrets: SecretsOptions) -> Self {
        self.secrets = secrets;
        self
    }

    pub fn with_resolve_binary(mut self, resolve: ResolveBinaryFn) -> Self {
        self.resolve_binary = Some(resolve);
        self
    }

    pub fn with_is_packaged(mut self, is_packaged: bool) -> Self {
        self.is_packaged = is_packaged;
        self
    }

    pub fn with_resources_path(mut self, path: impl Into<String>) -> Self {
        self.resources_path = Some(path.into());
        self
    }

    pub fn with_dev_binary_dir(mut self, path: impl Into<String>) -> Self {
        self.dev_binary_dir = Some(path.into());
        self
    }

    pub fn with_supervisor_http(mut self, client: Arc<dyn HttpClient + Send + Sync>) -> Self {
        self.supervisor_http = Some(client);
        self
    }

    pub fn with_llm_http(mut self, client: Arc<dyn LlmHttpClient>) -> Self {
        self.llm_http = Some(client);
        self
    }

    pub fn with_open_path(mut self, open: OpenPathFn) -> Self {
        self.open_path = Some(open);
        self
    }

    pub fn with_provision_step(mut self, step: ProvisionStepFn) -> Self {
        self.provision_step = Some(step);
        self
    }

    pub fn with_create_supervisor(mut self, create: CreateSupervisorFn) -> Self {
        self.create_supervisor = Some(create);
        self
    }

    pub fn with_read_state(mut self, read: ReadStateFn) -> Self {
        self.read_state = Some(read);
        self
    }

    pub fn with_default_locale(mut self, locale: impl Into<String>) -> Self {
        self.default_locale = Some(locale.into());
        self
    }

    pub fn with_now(mut self, now: NowFn) -> Self {
        self.now = Some(now);
        self
    }

    pub fn with_on_start_at_login_change(mut self, callback: StartAtLoginFn) -> Self {
        self.on_start_at_login_change = Some(callback);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LocalFolderKind {
    Data,
    Logs,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSetupUpdate {
    pub organization_name: Option<Option<String>>,
    pub department_name: Option<Option<String>>,
    pub default_locale: Option<Option<String>>,
    pub llm_url_base: Option<Option<String>>,
    pub llm_model: Option<Option<String>>,
    pub install_model: Option<bool>,
    pub llm_api_key: Option<Option<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalSettingsUpdate {
    pub start_at_login: Option<bool>,
    pub keep_running: Option<bool>,
    pub setup: Option<LocalSetupUpdate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSetupInput {
    pub organization_name: Option<String>,
    pub department_name: Option<String>,
    pub default_locale: Option<String>,
    pub llm_url_base: Option<String>,
    pub llm_model: Option<String>,
    pub install_model: bool,
    pub has_llm_key: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSettingsSnapshot {
    pub start_at_login: bool,
    pub keep_running: bool,
    pub setup: LocalSetupInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalSettingsErrorCode {
    InvalidSettings,
    WriteFailed,
    SecretsUnavailable,
}

impl LocalSettingsErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalSettingsErrorCode::InvalidSettings => "invalid_settings",
            LocalSettingsErrorCode::WriteFailed => "write_failed",
            LocalSettingsErrorCode::SecretsUnavailable => "secrets_unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalSettingsSetResult {
    Ok { settings: LocalSettingsSnapshot },
    Err { code: LocalSettingsErrorCode },
}

impl Serialize for LocalSettingsSetResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            LocalSettingsSetResult::Ok { settings } => {
                json!({"ok": true, "settings": settings}).serialize(serializer)
            }
            LocalSettingsSetResult::Err { code } => {
                json!({"ok": false, "code": code.as_str()}).serialize(serializer)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalTokenErrorCode {
    SecretsUnavailable,
    TokenUnavailable,
}

impl LocalTokenErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalTokenErrorCode::SecretsUnavailable => "secrets_unavailable",
            LocalTokenErrorCode::TokenUnavailable => "token_unavailable",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum LocalTokenResult {
    Ok { token: String },
    Err { code: LocalTokenErrorCode },
}

impl fmt::Debug for LocalTokenResult {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LocalTokenResult::Ok { .. } => formatter
                .debug_struct("LocalTokenResult")
                .field("ok", &true)
                .field("token", &"[hidden]")
                .finish(),
            LocalTokenResult::Err { code } => formatter
                .debug_struct("LocalTokenResult")
                .field("ok", &false)
                .field("code", code)
                .finish(),
        }
    }
}

impl Serialize for LocalTokenResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            LocalTokenResult::Ok { token } => {
                json!({"ok": true, "token": token}).serialize(serializer)
            }
            LocalTokenResult::Err { code } => {
                json!({"ok": false, "code": code.as_str()}).serialize(serializer)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalOpenFolderResult {
    Ok,
    OpenFailed,
}

impl Serialize for LocalOpenFolderResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            LocalOpenFolderResult::Ok => json!({"ok": true}).serialize(serializer),
            LocalOpenFolderResult::OpenFailed => {
                json!({"ok": false, "code": "open_failed"}).serialize(serializer)
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLlmTestInput {
    pub url_base: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalLlmTestResult {
    Ok {
        status: u16,
        model_count: Option<u32>,
        ms: u64,
    },
    Err {
        code: LlmConnectionErrorCode,
        status: Option<u16>,
    },
}

impl Serialize for LocalLlmTestResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            LocalLlmTestResult::Ok {
                status,
                model_count,
                ms,
            } => json!({
                "ok": true,
                "status": status,
                "modelCount": model_count,
                "ms": ms,
            })
            .serialize(serializer),
            LocalLlmTestResult::Err { code, status } => {
                let mut value = json!({"ok": false, "code": code.as_str()});
                if let Some(status) = status {
                    value["status"] = json!(status);
                }
                value.serialize(serializer)
            }
        }
    }
}

pub type LocalLlmTestErrorCode = LlmConnectionErrorCode;

pub type LocalStepOutcome = ProvisionStepOutcome;

#[derive(Clone, PartialEq, Eq)]
pub struct ManagedSession {
    pub origin: String,
    pub token: String,
}

impl fmt::Debug for ManagedSession {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ManagedSession")
            .field("origin", &self.origin)
            .field("token", &"[hidden]")
            .finish()
    }
}

#[derive(Clone)]
struct SetupState {
    organization_name: Option<String>,
    department_name: Option<String>,
    default_locale: Option<String>,
    llm_url_base: Option<String>,
    llm_model: Option<String>,
    install_model: bool,
}

struct ConfigSetup {
    port: Option<u16>,
    llm_url_base: Option<String>,
    llm_model: Option<String>,
    default_locale: Option<String>,
}

impl ConfigSetup {
    fn empty() -> Self {
        Self {
            port: None,
            llm_url_base: None,
            llm_model: None,
            default_locale: None,
        }
    }
}

struct SupervisorEntry {
    key: String,
    supervisor: Arc<dyn SupervisorLike>,
}

const SETTINGS_KEYS: [&str; 3] = ["startAtLogin", "keepRunning", "setup"];

const SETUP_KEYS: [&str; 7] = [
    "organizationName",
    "departmentName",
    "defaultLocale",
    "llmUrlBase",
    "llmModel",
    "installModel",
    "llmApiKey",
];

fn has_only_keys(record: &Map<String, Value>, allowed: &[&str]) -> bool {
    record.keys().all(|key| allowed.contains(&key.as_str()))
}

enum OptionalText {
    Missing,
    Value(Option<String>),
    Invalid,
}

fn optional_text(value: Option<&Value>, max_length: usize) -> OptionalText {
    match value {
        None => OptionalText::Missing,
        Some(Value::Null) => OptionalText::Value(None),
        Some(Value::String(text)) => {
            if text.encode_utf16().count() > max_length || text.contains('\0') {
                OptionalText::Invalid
            } else {
                OptionalText::Value(Some(text.clone()))
            }
        }
        Some(_) => OptionalText::Invalid,
    }
}

fn parse_setup_update(value: &Value) -> Option<LocalSetupUpdate> {
    let record = value.as_object()?;
    if !has_only_keys(record, &SETUP_KEYS) {
        return None;
    }
    let mut update = LocalSetupUpdate::default();
    match optional_text(record.get("organizationName"), MAX_ORGANIZATION_NAME) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.organization_name = Some(value),
    }
    match optional_text(record.get("departmentName"), MAX_DEPARTMENT_NAME) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.department_name = Some(value),
    }
    match optional_text(record.get("defaultLocale"), MAX_LOCALE) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.default_locale = Some(value),
    }
    match optional_text(record.get("llmUrlBase"), MAX_LLM_URL) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.llm_url_base = Some(value),
    }
    match optional_text(record.get("llmModel"), MAX_LLM_MODEL) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.llm_model = Some(value),
    }
    match optional_text(record.get("llmApiKey"), MAX_LLM_KEY) {
        OptionalText::Invalid => return None,
        OptionalText::Missing => {}
        OptionalText::Value(value) => update.llm_api_key = Some(value),
    }
    if let Some(value) = record.get("installModel") {
        update.install_model = Some(value.as_bool()?);
    }
    Some(update)
}

pub fn parse_local_settings_update(input: &Value) -> Option<LocalSettingsUpdate> {
    let record = input.as_object()?;
    if !has_only_keys(record, &SETTINGS_KEYS) {
        return None;
    }
    let mut update = LocalSettingsUpdate::default();
    if let Some(value) = record.get("startAtLogin") {
        update.start_at_login = Some(value.as_bool()?);
    }
    if let Some(value) = record.get("keepRunning") {
        update.keep_running = Some(value.as_bool()?);
    }
    if let Some(value) = record.get("setup") {
        update.setup = Some(parse_setup_update(value)?);
    }
    Some(update)
}

fn normalize_text_field(value: Option<Option<String>>) -> Option<Option<String>> {
    let value = value?;
    match value {
        None => Some(None),
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(None)
            } else {
                Some(Some(trimmed.to_string()))
            }
        }
    }
}

fn unescape_toml_string(raw: &str) -> String {
    serde_json::from_str::<String>(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string())
}

fn parse_config_setup(text: &str) -> ConfigSetup {
    let facts = parse_config_facts(text);
    let mut section = String::new();
    let mut llm_url_base: Option<String> = None;
    let mut llm_model: Option<String> = None;
    let mut default_locale: Option<String> = None;
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            section = trimmed[1..trimmed.len() - 1].to_string();
            continue;
        }
        let Some((name, raw_value)) = parse_toml_string_line(trimmed) else {
            continue;
        };
        let value = unescape_toml_string(&raw_value);
        let value = if value.is_empty() { None } else { Some(value) };
        if section == "llm" && name == "url_base" {
            llm_url_base = value;
        } else if section == "llm" && name == "model" {
            llm_model = value;
        } else if section == "ui" && name == "default_locale" {
            default_locale = value;
        }
    }
    ConfigSetup {
        port: facts.port.and_then(|port| u16::try_from(port).ok()),
        llm_url_base,
        llm_model,
        default_locale,
    }
}

fn parse_toml_string_line(trimmed: &str) -> Option<(String, String)> {
    let equals = trimmed.find('=')?;
    let name = trimmed[..equals].trim();
    let valid_name = !name.is_empty()
        && name.chars().enumerate().all(|(index, ch)| {
            if index == 0 {
                ch.is_ascii_alphabetic() || ch == '_'
            } else {
                ch.is_ascii_alphanumeric() || ch == '_'
            }
        });
    if !valid_name {
        return None;
    }
    let rest = trimmed[equals + 1..].trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '"' => return None,
            _ => {}
        }
    }
    if escaped {
        return None;
    }
    Some((name.to_string(), inner.to_string()))
}

fn create_private_dir(path: &str) -> std::io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn build_supervisor_env_for(
    paths: &ServerPaths,
    secrets_options: &SecretsOptions,
    parent_env: &LocalServerEnv,
    platform: ServerPlatform,
) -> Result<LocalServerEnv, String> {
    let loaded = load_secrets(Path::new(&paths.secrets_path), secrets_options)
        .map_err(|error| error.message)?;
    let llm_key = match loaded.record.llm_key.as_deref() {
        Some(key) if !key.is_empty() => Some(LlmKeySecret {
            env_name: Some(DEFAULT_LLM_KEY_ENV.to_string()),
            value: Some(key.to_string()),
        }),
        _ => None,
    };
    build_child_env(
        parent_env,
        platform,
        &ChildEnvSecrets {
            cipher_key: loaded.record.cipher_key,
            llm_key,
        },
    )
    .map_err(|error| error.to_string())
}

fn default_provision_step(
    step: ProvisionStepId,
    options: ProvisionOptions,
) -> Pin<Box<dyn Future<Output = Result<ProvisionStepOutcome, String>> + Send>> {
    Box::pin(async move { Ok(run_provision_step(step, &options).await) })
}

fn default_create_supervisor(options: SupervisorOptions) -> Arc<dyn SupervisorLike> {
    Arc::new(LocalServerSupervisor::new(options))
}

pub struct LocalServerController {
    paths: ServerPaths,
    store: Arc<dyn LocalSettingsStore>,
    platform: ServerPlatform,
    parent_env: LocalServerEnv,
    secrets: SecretsOptions,
    resolve_binary: Option<ResolveBinaryFn>,
    is_packaged: bool,
    resources_path: Option<String>,
    dev_binary_dir: Option<String>,
    supervisor_http: Option<Arc<dyn HttpClient + Send + Sync>>,
    llm_http: Option<Arc<dyn LlmHttpClient>>,
    open_path: Option<OpenPathFn>,
    provision_step: ProvisionStepFn,
    create_supervisor: CreateSupervisorFn,
    read_state: ReadStateFn,
    default_locale: String,
    now: NowFn,
    on_start_at_login_change: Option<StartAtLoginFn>,
    setup: Mutex<SetupState>,
    cached_state: Arc<Mutex<LocalServerState>>,
    supervisor: Mutex<Option<SupervisorEntry>>,
    active_abort: Mutex<Option<CancelToken>>,
}

impl LocalServerController {
    pub fn new(options: LocalControllerOptions) -> Self {
        let read_state: ReadStateFn = options
            .read_state
            .unwrap_or_else(|| Arc::new(|path: &str| read_local_server_state(Path::new(path))));
        let now: NowFn = options
            .now
            .unwrap_or_else(|| Arc::new(|| format_iso_timestamp(now_epoch_ms())));
        let cached_state = Arc::new(Mutex::new(read_state(&options.paths.state_path)));
        let config = match fs::read_to_string(&options.paths.config_path) {
            Ok(text) => parse_config_setup(&text),
            Err(_) => ConfigSetup::empty(),
        };
        let setup = SetupState {
            organization_name: None,
            department_name: None,
            default_locale: config.default_locale,
            llm_url_base: config.llm_url_base,
            llm_model: config.llm_model,
            install_model: true,
        };
        Self {
            paths: options.paths,
            store: options.store,
            platform: options.platform,
            parent_env: options.parent_env,
            secrets: options.secrets,
            resolve_binary: options.resolve_binary,
            is_packaged: options.is_packaged,
            resources_path: options.resources_path,
            dev_binary_dir: options.dev_binary_dir,
            supervisor_http: options.supervisor_http,
            llm_http: options.llm_http,
            open_path: options.open_path,
            provision_step: options
                .provision_step
                .unwrap_or_else(|| Arc::new(default_provision_step)),
            create_supervisor: options
                .create_supervisor
                .unwrap_or_else(|| Arc::new(default_create_supervisor)),
            read_state,
            default_locale: options
                .default_locale
                .unwrap_or_else(|| "en-US".to_string()),
            now,
            on_start_at_login_change: options.on_start_at_login_change,
            setup: Mutex::new(setup),
            cached_state,
            supervisor: Mutex::new(None),
            active_abort: Mutex::new(None),
        }
    }

    fn read_config_setup(&self) -> ConfigSetup {
        match fs::read_to_string(&self.paths.config_path) {
            Ok(text) => parse_config_setup(&text),
            Err(_) => ConfigSetup::empty(),
        }
    }

    fn resolve_binary_path(&self) -> BinaryPathResolution {
        if let Some(resolve) = &self.resolve_binary {
            return resolve();
        }
        let env = |name: &str| self.parent_env.get(name).cloned();
        let resolution = resolve_server_binaries(&ResolveBinariesInput {
            platform: self.platform,
            is_packaged: self.is_packaged,
            resources_path: self.resources_path.as_deref(),
            env: &env,
            dev_binary_dir: self.dev_binary_dir.as_deref(),
            exists: &path_exists,
        });
        match resolution {
            crate::local::binaries::BinaryResolution::Ok { binaries, .. } => {
                BinaryPathResolution::Ok {
                    path: binaries.poph,
                }
            }
            crate::local::binaries::BinaryResolution::MissingBinary { message, .. } => {
                BinaryPathResolution::Err { message }
            }
        }
    }

    fn persist_state(&self, state: &LocalServerState) {
        let _ = write_local_server_state(Path::new(&self.paths.state_path), state);
    }

    fn fail_local(&self, message: &str) -> LocalServerState {
        let mut state = self.current_state();
        state.status = LocalServerStatus::Failed;
        state.last_error = Some(message.to_string());
        state.updated_at = Some((self.now)());
        *self.cached_state.lock().expect("controller state lock") = state.clone();
        self.persist_state(&state);
        state
    }

    fn current_state(&self) -> LocalServerState {
        let supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .as_ref()
            .map(|entry| entry.supervisor.clone());
        if let Some(supervisor) = supervisor {
            let state = supervisor.get_state().to_local_server_state();
            let persisted = (self.read_state)(&self.paths.state_path);
            let completed_steps = if persisted.completed_steps.len() > state.completed_steps.len() {
                persisted.completed_steps
            } else {
                state.completed_steps.clone()
            };
            LocalServerState {
                completed_steps,
                ..state
            }
        } else {
            self.cached_state
                .lock()
                .expect("controller state lock")
                .clone()
        }
    }

    pub fn get_state(&self) -> LocalServerState {
        self.current_state()
    }

    pub fn configured(&self) -> bool {
        let state = self.current_state();
        if !PROVISION_STEP_IDS
            .iter()
            .all(|step| state.completed_steps.contains(step))
        {
            return false;
        }
        if !Path::new(&self.paths.config_path).exists() {
            return false;
        }
        match load_secrets(Path::new(&self.paths.secrets_path), &self.secrets) {
            Ok(loaded) => loaded.record.admin_token.is_some(),
            Err(_) => false,
        }
    }

    fn require_binary(&self, step: ProvisionStepId) -> Result<String, Box<ProvisionStepOutcome>> {
        match self.resolve_binary_path() {
            BinaryPathResolution::Ok { path } => Ok(path),
            BinaryPathResolution::Err { message } => Err(Box::new(ProvisionStepOutcome {
                step,
                ok: false,
                skipped: false,
                cancelled: false,
                output: String::new(),
                error: Some(ProvisionError {
                    code: "binary_unavailable".to_string(),
                    message,
                    step,
                }),
                state: self.current_state(),
            })),
        }
    }

    fn build_provision_options(&self, path: &str, signal: CancelToken) -> ProvisionOptions {
        let setup = self.setup.lock().expect("controller setup lock").clone();
        let organization = setup.organization_name.map(|name| ProvisionOrganization {
            name,
            slug: None,
            department_name: setup.department_name.clone(),
        });
        let llm = match (setup.llm_url_base.clone(), setup.llm_model.clone()) {
            (Some(url_base), Some(model)) => Some(ProvisionLlm {
                url_base,
                model,
                api_key: None,
                key_env: None,
            }),
            _ => None,
        };
        let mut options = ProvisionOptions::new(self.paths.clone(), path);
        options.platform = self.platform;
        options.port = self.current_state().port;
        options.organization = organization;
        options.llm = llm;
        options.default_locale = Some(
            setup
                .default_locale
                .unwrap_or_else(|| self.default_locale.clone()),
        );
        options.skip_model = !setup.install_model;
        options.parent_env = self.parent_env.clone();
        options.secrets = self.secrets.clone();
        options.signal = Some(signal);
        options
    }

    pub async fn run_step(&self, step: ProvisionStepId) -> ProvisionStepOutcome {
        if self
            .active_abort
            .lock()
            .expect("controller abort lock")
            .is_some()
        {
            return ProvisionStepOutcome {
                step,
                ok: false,
                skipped: false,
                cancelled: false,
                output: String::new(),
                error: Some(ProvisionError {
                    code: "busy".to_string(),
                    message: "another provisioning step is already running".to_string(),
                    step,
                }),
                state: self.current_state(),
            };
        }
        let path = match self.require_binary(step) {
            Ok(path) => path,
            Err(outcome) => return *outcome,
        };
        let abort = CancelToken::new();
        *self.active_abort.lock().expect("controller abort lock") = Some(abort.clone());
        let options = self.build_provision_options(&path, abort.clone());
        let result = (self.provision_step)(step, options).await;
        *self.active_abort.lock().expect("controller abort lock") = None;
        match result {
            Ok(outcome) => {
                *self.cached_state.lock().expect("controller state lock") = outcome.state.clone();
                let state = self.current_state();
                ProvisionStepOutcome { state, ..outcome }
            }
            Err(message) => {
                let state = self.current_state();
                ProvisionStepOutcome {
                    step,
                    ok: false,
                    skipped: false,
                    cancelled: abort.is_cancelled(),
                    output: String::new(),
                    error: Some(ProvisionError {
                        code: if abort.is_cancelled() {
                            "cancelled".to_string()
                        } else {
                            "unexpected_error".to_string()
                        },
                        message,
                        step,
                    }),
                    state,
                }
            }
        }
    }

    pub async fn check(&self) -> ProvisionStepOutcome {
        self.run_step(ProvisionStepId::Check).await
    }

    pub fn cancel(&self) {
        if let Some(abort) = self
            .active_abort
            .lock()
            .expect("controller abort lock")
            .clone()
        {
            abort.cancel();
        }
    }

    pub async fn test_llm(&self, input: &LocalLlmTestInput) -> LocalLlmTestResult {
        let url_base = input.url_base.trim().trim_end_matches('/');
        if !is_valid_llm_base(url_base) {
            return LocalLlmTestResult::Err {
                code: LlmConnectionErrorCode::InvalidUrl,
                status: None,
            };
        }
        let api_key = match input.api_key.as_deref() {
            Some(key) if !key.trim().is_empty() => Some(key.to_string()),
            _ => None,
        };
        let started = Instant::now();
        let result = test_llm_connection(LlmConnectionOptions {
            url_base: url_base.to_string(),
            api_key,
            timeout_ms: None,
            client: self.llm_http.clone(),
        })
        .await;
        match result {
            LlmConnectionResult::Ok {
                status,
                model_count,
            } => LocalLlmTestResult::Ok {
                status,
                model_count,
                ms: started.elapsed().as_millis() as u64,
            },
            LlmConnectionResult::Err(failure) => LocalLlmTestResult::Err {
                code: failure.code,
                status: failure.status,
            },
        }
    }

    pub fn get_settings(&self) -> LocalSettingsSnapshot {
        let local = self.store.get().local;
        let has_llm_key = match load_secrets(Path::new(&self.paths.secrets_path), &self.secrets) {
            Ok(loaded) => loaded.record.llm_key.is_some(),
            Err(_) => false,
        };
        let setup = self.setup.lock().expect("controller setup lock").clone();
        LocalSettingsSnapshot {
            start_at_login: local.start_at_login,
            keep_running: local.keep_running,
            setup: LocalSetupInput {
                organization_name: setup.organization_name,
                department_name: setup.department_name,
                default_locale: setup.default_locale,
                llm_url_base: setup.llm_url_base,
                llm_model: setup.llm_model,
                install_model: setup.install_model,
                has_llm_key,
            },
        }
    }

    pub fn set_settings(&self, update: &Value) -> LocalSettingsSetResult {
        let Some(parsed) = parse_local_settings_update(update) else {
            return LocalSettingsSetResult::Err {
                code: LocalSettingsErrorCode::InvalidSettings,
            };
        };
        let setup_update = parsed.setup.clone().unwrap_or_default();
        let organization_name = normalize_text_field(setup_update.organization_name.clone());
        let department_name = normalize_text_field(setup_update.department_name.clone());
        let default_locale = normalize_text_field(setup_update.default_locale.clone());
        let llm_url_base = normalize_text_field(setup_update.llm_url_base.clone());
        let llm_model = normalize_text_field(setup_update.llm_model.clone());
        if let Some(Some(locale)) = &default_locale
            && locale != "en-US"
            && locale != "pt-BR"
        {
            return LocalSettingsSetResult::Err {
                code: LocalSettingsErrorCode::InvalidSettings,
            };
        }
        if let Some(Some(url)) = &llm_url_base
            && !is_valid_llm_base(url)
        {
            return LocalSettingsSetResult::Err {
                code: LocalSettingsErrorCode::InvalidSettings,
            };
        }
        if let Some(api_key) = normalize_text_field(setup_update.llm_api_key.clone()) {
            if ensure_secrets(Path::new(&self.paths.secrets_path), &self.secrets, None).is_err() {
                return LocalSettingsSetResult::Err {
                    code: LocalSettingsErrorCode::SecretsUnavailable,
                };
            }
            let patch = SecretsPatch::new().with_llm_key(api_key.as_deref());
            if update_secrets(Path::new(&self.paths.secrets_path), &patch, &self.secrets).is_err() {
                return LocalSettingsSetResult::Err {
                    code: LocalSettingsErrorCode::SecretsUnavailable,
                };
            }
        }
        let local = self.store.get().local;
        let next_local = LocalSettings {
            start_at_login: parsed.start_at_login.unwrap_or(local.start_at_login),
            keep_running: parsed.keep_running.unwrap_or(local.keep_running),
        };
        if parsed.start_at_login.is_some() || parsed.keep_running.is_some() {
            if self.store.set_local_settings(next_local).is_err() {
                return LocalSettingsSetResult::Err {
                    code: LocalSettingsErrorCode::WriteFailed,
                };
            }
            if let Some(enabled) = parsed.start_at_login
                && enabled != local.start_at_login
                && let Some(callback) = &self.on_start_at_login_change
            {
                callback(enabled);
            }
        }
        {
            let mut setup = self.setup.lock().expect("controller setup lock");
            if let Some(value) = organization_name {
                setup.organization_name = value;
            }
            if let Some(value) = department_name {
                setup.department_name = value;
            }
            if let Some(value) = default_locale {
                setup.default_locale = value;
            }
            if let Some(value) = llm_url_base {
                setup.llm_url_base = value;
            }
            if let Some(value) = llm_model {
                setup.llm_model = value;
            }
            if let Some(install_model) = setup_update.install_model {
                setup.install_model = install_model;
            }
        }
        LocalSettingsSetResult::Ok {
            settings: self.get_settings(),
        }
    }

    fn ensure_supervisor(&self, binary_path: &str, port: u16) -> Arc<dyn SupervisorLike> {
        let key = format!("{binary_path}\0{}\0{port}", self.paths.config_path);
        {
            let entry = self.supervisor.lock().expect("controller supervisor lock");
            if let Some(entry) = entry.as_ref()
                && entry.key == key
            {
                return entry.supervisor.clone();
            }
        }
        let env_paths = self.paths.clone();
        let env_secrets = self.secrets.clone();
        let env_parent = self.parent_env.clone();
        let env_platform = self.platform;
        let env_provider: EnvProvider = Arc::new(move || {
            build_supervisor_env_for(&env_paths, &env_secrets, &env_parent, env_platform)
        });
        let mut supervisor_options = SupervisorOptions::new(
            binary_path,
            self.paths.config_path.clone(),
            self.paths.server_dir.clone(),
            port,
            env_provider,
        )
        .with_platform(self.platform)
        .with_state_path(self.paths.state_path.clone())
        .with_log_path(self.paths.log_path.clone());
        if let Some(http_client) = &self.supervisor_http {
            supervisor_options = supervisor_options.with_http_client(http_client.clone());
        }
        let cached = self.cached_state.clone();
        let listener: StateListener = Arc::new(move |state: &SupervisorState| {
            *cached.lock().expect("controller state lock") = state.to_local_server_state();
        });
        supervisor_options = supervisor_options.with_on_state_change(listener);
        let supervisor = (self.create_supervisor)(supervisor_options);
        let mut entry = self.supervisor.lock().expect("controller supervisor lock");
        *entry = Some(SupervisorEntry {
            key,
            supervisor: supervisor.clone(),
        });
        supervisor
    }

    pub async fn start(&self) -> LocalServerState {
        let config = self.read_config_setup();
        let Some(port) = config.port else {
            return self.fail_local("the local server is not configured");
        };
        let binary_path = match self.resolve_binary_path() {
            BinaryPathResolution::Ok { path } => path,
            BinaryPathResolution::Err { message } => return self.fail_local(&message),
        };
        if let Err(error) = load_secrets(Path::new(&self.paths.secrets_path), &self.secrets) {
            return self.fail_local(&error.message);
        }
        let supervisor = self.ensure_supervisor(&binary_path, port);
        match supervisor.start().await {
            Ok(state) => state.to_local_server_state(),
            Err(message) => self.fail_local(&message),
        }
    }

    pub async fn stop(&self) -> LocalServerState {
        let supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .as_ref()
            .map(|entry| entry.supervisor.clone());
        let Some(supervisor) = supervisor else {
            let mut state = self.current_state();
            state.status = LocalServerStatus::Stopped;
            *self.cached_state.lock().expect("controller state lock") = state.clone();
            return state;
        };
        match supervisor.stop().await {
            Ok(state) => state.to_local_server_state(),
            Err(message) => self.fail_local(&message),
        }
    }

    pub async fn restart(&self) -> LocalServerState {
        self.stop().await;
        self.start().await
    }

    pub async fn stop_for_quit(&self) {
        let supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .as_ref()
            .map(|entry| entry.supervisor.clone());
        if let Some(supervisor) = supervisor {
            let _ = supervisor.stop_for_quit().await;
        }
    }

    pub fn is_active(&self) -> bool {
        let supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .as_ref()
            .map(|entry| entry.supervisor.clone());
        match supervisor {
            Some(supervisor) => matches!(
                supervisor.get_state().status,
                LocalServerStatus::Running
                    | LocalServerStatus::Starting
                    | LocalServerStatus::Restarting
            ),
            None => false,
        }
    }

    pub fn managed_origin(&self) -> Option<String> {
        let supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .as_ref()
            .map(|entry| entry.supervisor.clone())?;
        let state = supervisor.get_state();
        if state.status != LocalServerStatus::Running || state.port == 0 {
            return None;
        }
        Some(format!("http://127.0.0.1:{}", state.port))
    }

    pub fn local_origin(&self) -> Option<String> {
        let using_supervisor = self
            .supervisor
            .lock()
            .expect("controller supervisor lock")
            .is_some();
        let state = self.current_state();
        let port = if using_supervisor {
            state.port
        } else {
            state
                .port
                .or_else(|| self.read_config_setup().port.map(u32::from))
        };
        match port {
            Some(port) if port > 0 => Some(format!("http://127.0.0.1:{port}")),
            _ => None,
        }
    }

    pub fn managed_session(&self) -> Option<ManagedSession> {
        let kind = self.store.get().server_kind;
        if kind != Some(ServerKind::Local) {
            return None;
        }
        let origin = self.managed_origin()?;
        let loaded = load_secrets(Path::new(&self.paths.secrets_path), &self.secrets).ok()?;
        let token = loaded.record.admin_token?;
        if token.trim().is_empty() {
            return None;
        }
        Some(ManagedSession { origin, token })
    }

    pub fn reveal_token(&self) -> LocalTokenResult {
        let loaded = match load_secrets(Path::new(&self.paths.secrets_path), &self.secrets) {
            Ok(loaded) => loaded,
            Err(_) => {
                return LocalTokenResult::Err {
                    code: LocalTokenErrorCode::SecretsUnavailable,
                };
            }
        };
        match loaded.record.admin_token {
            Some(token) if !token.trim().is_empty() => LocalTokenResult::Ok { token },
            _ => LocalTokenResult::Err {
                code: LocalTokenErrorCode::TokenUnavailable,
            },
        }
    }

    pub async fn open_folder(&self, kind: LocalFolderKind) -> LocalOpenFolderResult {
        let directory = match kind {
            LocalFolderKind::Data => &self.paths.data_dir,
            LocalFolderKind::Logs => &self.paths.logs_dir,
        };
        if create_private_dir(directory).is_err() {
            return LocalOpenFolderResult::OpenFailed;
        }
        if let Some(open) = &self.open_path
            && open(directory).is_err()
        {
            return LocalOpenFolderResult::OpenFailed;
        }
        LocalOpenFolderResult::Ok
    }
}

pub fn empty_controller_state() -> LocalServerState {
    empty_local_server_state()
}
