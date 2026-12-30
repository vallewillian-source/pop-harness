use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{DomainError, DomainResult};
use crate::ids::OrgId;
use crate::instructions::{REGISTER_LEAD, StructuredInstructions, TOOLS_V1};
use crate::integration::PluginsConfig;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HarnessConfig {
    pub server: ServerConfig,
    pub data: DataConfig,
    pub log: LogConfig,
    pub retention: RetentionConfig,
    pub limits: LimitsConfig,
    pub llm: LlmConfig,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub providers: BTreeMap<String, ProviderConfig>,
    pub jev: JevConfig,
    pub handoff: HandoffConfig,
    pub turn: TurnConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evolution: Option<EvolutionConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matrix: Option<MatrixConfig>,
    pub flows: FlowsConfig,
    #[serde(default, skip_serializing_if = "PluginsConfig::empty")]
    pub plugins: PluginsConfig,
    pub admin: AdminConfig,
    #[serde(default, skip_serializing_if = "AuthConfig::is_default")]
    pub auth: AuthConfig,
    pub site_chat: SiteChatConfig,
    pub adapter_chat: AdapterChatConfig,
    #[serde(default, skip_serializing_if = "AssistantConfig::is_default")]
    pub assistant: AssistantConfig,
    #[serde(default, skip_serializing_if = "UiConfig::is_default")]
    pub ui: UiConfig,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub http_tools: HttpToolsConfig,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub http_effects: HttpEffectsConfig,
    #[serde(default)]
    pub avatars: AvatarsConfig,
    #[serde(default)]
    pub media: MediaConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcription: Option<TranscriptionConfig>,
    #[serde(default)]
    pub auto_close: AutoCloseConfig,
    #[serde(default, skip_serializing_if = "UpdateCheckConfig::is_default")]
    pub update_check: UpdateCheckConfig,
    #[serde(default)]
    pub mcp: McpConfig,
    #[serde(default)]
    pub documents: DocumentsConfig,
}

pub const AVATAR_MAX_AGE_DAYS_CAP: u32 = 20;
pub const AVATAR_ABSENT_DAYS_CAP: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AvatarsConfig {
    pub enabled: bool,
    pub max_age_days: u32,
    pub refresh_after_days: u32,
    pub absent_days: u32,
    pub max_bytes: u64,
    pub download_hosts: Vec<String>,
    pub require_https: bool,
    pub per_org_entries: u64,
    pub per_org_bytes: u64,
    pub total_bytes: u64,
    pub concurrency: u32,
    pub per_integration_per_minute: u32,
    pub per_integration_per_day: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct AvatarsConfigRaw {
    enabled: bool,
    max_age_days: u32,
    refresh_after_days: u32,
    absent_days: u32,
    max_bytes: u64,
    download_hosts: Vec<String>,
    require_https: bool,
    per_org_entries: u64,
    per_org_bytes: u64,
    total_bytes: u64,
    concurrency: u32,
    per_integration_per_minute: u32,
    per_integration_per_day: u32,
}

impl Default for AvatarsConfigRaw {
    fn default() -> Self {
        let config = AvatarsConfig::default();
        Self {
            enabled: config.enabled,
            max_age_days: config.max_age_days,
            refresh_after_days: config.refresh_after_days,
            absent_days: config.absent_days,
            max_bytes: config.max_bytes,
            download_hosts: config.download_hosts,
            require_https: config.require_https,
            per_org_entries: config.per_org_entries,
            per_org_bytes: config.per_org_bytes,
            total_bytes: config.total_bytes,
            concurrency: config.concurrency,
            per_integration_per_minute: config.per_integration_per_minute,
            per_integration_per_day: config.per_integration_per_day,
        }
    }
}

impl<'de> Deserialize<'de> for AvatarsConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = AvatarsConfigRaw::deserialize(deserializer)?;
        Ok(Self {
            enabled: raw.enabled,
            max_age_days: raw.max_age_days.clamp(1, AVATAR_MAX_AGE_DAYS_CAP),
            refresh_after_days: raw.refresh_after_days.min(
                raw.max_age_days
                    .clamp(1, AVATAR_MAX_AGE_DAYS_CAP)
                    .saturating_sub(1),
            ),
            absent_days: raw.absent_days.min(AVATAR_ABSENT_DAYS_CAP),
            max_bytes: raw.max_bytes,
            download_hosts: raw.download_hosts,
            require_https: raw.require_https,
            per_org_entries: raw.per_org_entries,
            per_org_bytes: raw.per_org_bytes,
            total_bytes: raw.total_bytes,
            concurrency: raw.concurrency,
            per_integration_per_minute: raw.per_integration_per_minute,
            per_integration_per_day: raw.per_integration_per_day,
        })
    }
}

impl Default for AvatarsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_age_days: AVATAR_MAX_AGE_DAYS_CAP,
            refresh_after_days: 14,
            absent_days: 3,
            max_bytes: 262_144,
            download_hosts: vec!["pps.whatsapp.net".to_owned()],
            require_https: true,
            per_org_entries: 5_000,
            per_org_bytes: 256 * 1024 * 1024,
            total_bytes: 1024 * 1024 * 1024,
            concurrency: 2,
            per_integration_per_minute: 20,
            per_integration_per_day: 500,
        }
    }
}

impl AvatarsConfig {
    pub fn clamped(&self) -> Self {
        let max_age_days = self.max_age_days.clamp(1, AVATAR_MAX_AGE_DAYS_CAP);
        Self {
            enabled: self.enabled,
            max_age_days,
            refresh_after_days: self.refresh_after_days.min(max_age_days - 1),
            absent_days: self.absent_days.min(AVATAR_ABSENT_DAYS_CAP),
            max_bytes: self.max_bytes,
            download_hosts: self.download_hosts.clone(),
            require_https: self.require_https,
            per_org_entries: self.per_org_entries,
            per_org_bytes: self.per_org_bytes,
            total_bytes: self.total_bytes,
            concurrency: self.concurrency,
            per_integration_per_minute: self.per_integration_per_minute,
            per_integration_per_day: self.per_integration_per_day,
        }
    }

    pub fn effective_max_age_days(&self) -> u32 {
        self.max_age_days.clamp(1, AVATAR_MAX_AGE_DAYS_CAP)
    }

    pub fn effective_refresh_after_days(&self) -> u32 {
        self.refresh_after_days
            .min(self.effective_max_age_days() - 1)
    }

    pub fn effective_absent_days(&self) -> u32 {
        self.absent_days.min(AVATAR_ABSENT_DAYS_CAP)
    }

    pub fn startup_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if !self.require_https {
            warnings.push(
                "avatars.require_https is false: avatar downloads may use plain HTTP".to_owned(),
            );
        }
        warnings
    }

    pub fn validate(&self) -> DomainResult<()> {
        validate_avatars(self)
    }
}

pub const MEDIA_DEFAULT_MAX_FILE_BYTES: u64 = 104_857_600;
pub const MEDIA_MAX_FILE_BYTES_LIMIT: u64 = 104_857_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MediaBackend {
    #[default]
    Disk,
    #[serde(rename = "s3")]
    S3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MediaConfig {
    pub max_file_bytes: u64,
    pub backend: MediaBackend,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s3: Option<MediaS3Config>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MediaS3Config {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub path_style: bool,
    pub access_key_env: String,
    pub secret_key_env: String,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            max_file_bytes: MEDIA_DEFAULT_MAX_FILE_BYTES,
            backend: MediaBackend::Disk,
            s3: None,
        }
    }
}

impl Default for MediaS3Config {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:9000".to_owned(),
            region: "us-east-1".to_owned(),
            bucket: "pop-harness-media".to_owned(),
            prefix: String::new(),
            path_style: true,
            access_key_env: "POPH_MEDIA_S3_ACCESS_KEY".to_owned(),
            secret_key_env: "POPH_MEDIA_S3_SECRET_KEY".to_owned(),
        }
    }
}

impl MediaConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_media(self)
    }

    pub fn startup_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.backend == MediaBackend::S3
            && let Some(s3) = &self.s3
            && let Some((scheme, host)) = media_endpoint_parts(&s3.endpoint)
            && scheme == "http"
            && !media_endpoint_is_loopback(host)
        {
            warnings.push(format!(
                "media.s3.endpoint uses plain HTTP to `{host}`: credentials and files travel without encryption"
            ));
        }
        warnings
    }
}

impl MediaS3Config {
    pub fn validate(&self) -> DomainResult<()> {
        validate_media_s3(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TranscriptionConfig {
    pub url_base: String,
    pub key_env: String,
    pub model: String,
    pub max_seconds: u32,
    pub language: String,
    pub zero_data_retention: bool,
}

impl Default for TranscriptionConfig {
    fn default() -> Self {
        Self {
            url_base: String::new(),
            key_env: String::new(),
            model: String::new(),
            max_seconds: 120,
            language: String::new(),
            zero_data_retention: true,
        }
    }
}

impl TranscriptionConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_transcription(self)
    }
}

pub type HttpToolsConfig = BTreeMap<OrgId, BTreeMap<String, HttpToolConfig>>;

pub type HttpEffectsConfig = BTreeMap<OrgId, BTreeMap<String, HttpEffectConfig>>;

pub const HTTP_EFFECT_KINDS: [&str; 2] = ["sync_calendar", "schedule_transition"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpEffectConfig {
    pub url: String,
    pub authorization_env: String,
    #[serde(default = "default_http_timeout_ms")]
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpToolConfig {
    pub url: String,
    pub method: HttpToolMethod,
    #[serde(default = "default_http_timeout_ms")]
    pub timeout_ms: u64,
    pub authorization_env: String,
    pub description: String,
    pub parameters: serde_json::Value,
    pub response_fields: BTreeMap<String, String>,
    #[serde(default)]
    pub terminal: bool,
}

fn default_http_timeout_ms() -> u64 {
    5_000
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpToolMethod {
    #[serde(rename = "POST")]
    Post,
    #[serde(rename = "PUT")]
    Put,
    #[serde(rename = "PATCH")]
    Patch,
    #[serde(rename = "GET")]
    Get,
    #[serde(rename = "DELETE")]
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SiteChatConfig {
    pub max_text_bytes: usize,
    pub allowed_tools: BTreeSet<String>,
}

impl Default for SiteChatConfig {
    fn default() -> Self {
        Self {
            max_text_bytes: 16 * 1024,
            allowed_tools: BTreeSet::new(),
        }
    }
}

impl SiteChatConfig {
    pub fn permits_tool(&self, name: &str) -> bool {
        matches!(
            name,
            "consultar_base"
                | "buscar_produto"
                | "cart_add_item"
                | "cart_remove_item"
                | "cart_summary"
                | "cart_clear"
                | REGISTER_LEAD
        ) && self.allowed_tools.contains(name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AdapterChatConfig {
    pub max_text_bytes: usize,
}

impl Default for AdapterChatConfig {
    fn default() -> Self {
        Self {
            max_text_bytes: 16 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AssistantConfig {
    pub enabled: bool,
    pub model: Option<String>,
    pub instructions_file: Option<PathBuf>,
    pub knowledge_base: Option<String>,
    pub call_limit: u32,
    pub call_timeout_ms: u64,
    pub reauth_max_age_s: u64,
    pub token_budget: u32,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            model: None,
            instructions_file: None,
            knowledge_base: None,
            call_limit: 12,
            call_timeout_ms: 10_000,
            reauth_max_age_s: 300,
            token_budget: 800,
        }
    }
}

impl AssistantConfig {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn model_or_default(&self, llm: &LlmConfig) -> String {
        self.model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| llm.model.clone())
    }
}

const UI_THEME_KEYS: [&str; 15] = [
    "bg",
    "surface",
    "surface-raised",
    "surface-hover",
    "line",
    "line-strong",
    "text-primary",
    "text-secondary",
    "text-muted",
    "accent",
    "accent-text",
    "accent-deep",
    "accent-hover",
    "success",
    "danger",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UiConfig {
    pub product_name: String,
    pub logo_url: String,
    pub login_url: String,
    pub plans_url: String,
    pub return_param: String,
    pub token_param: String,
    pub help: UiHelpConfig,
    pub theme: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<UiLinkConfig>,
    pub pop_flow: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop_flow_section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop_flow_label: Option<BTreeMap<String, String>>,
    pub default_locale: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<UiModuleConfig>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            product_name: "POP Harness".to_owned(),
            logo_url: String::new(),
            login_url: String::new(),
            plans_url: String::new(),
            return_param: "return_to".to_owned(),
            token_param: "token".to_owned(),
            help: UiHelpConfig::default(),
            theme: BTreeMap::new(),
            links: Vec::new(),
            pop_flow: false,
            pop_flow_section: None,
            pop_flow_label: None,
            default_locale: String::new(),
            modules: Vec::new(),
        }
    }
}

impl UiConfig {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UiHelpConfig {
    pub text: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiLinkConfig {
    pub label: String,
    pub url: String,
}

pub const UI_MODULE_ICONS: [&str; 59] = [
    "alert-circle",
    "alert-triangle",
    "arrow-left",
    "arrow-right",
    "bar-chart",
    "bell",
    "bot",
    "building",
    "calendar",
    "check",
    "check-circle",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "clock",
    "close",
    "copy",
    "database",
    "download",
    "external-link",
    "eye",
    "eye-off",
    "file",
    "filter",
    "folder",
    "gear",
    "grid",
    "info",
    "key",
    "link",
    "list",
    "lock",
    "log-out",
    "mail",
    "map-pin",
    "message",
    "minus",
    "more-horizontal",
    "pause",
    "pencil",
    "phone",
    "play",
    "plus",
    "refresh",
    "search",
    "send",
    "shield",
    "sliders",
    "sort-asc",
    "sort-desc",
    "star",
    "tag",
    "trash",
    "upload",
    "user",
    "users",
    "workflow",
    "x-circle",
];

pub const UI_MODULE_RESERVED_ROUTES: [&str; 16] = [
    "inicio",
    "empresa",
    "knowledge",
    "inbox",
    "channels",
    "contacts",
    "ajuda",
    "departamentos",
    "usuarios",
    "structure",
    "equipe",
    "products",
    "operacao",
    "diagnostico",
    "matrix",
    "agents",
];

pub const UI_MODULE_SECTIONS: [&str; 1] = ["management"];

pub const UI_MODULE_RESERVED_API_SEGMENTS: [&str; 5] =
    ["orgs", "auth", "internal", "ui", "pop-flow"];

pub const UI_MODULE_RESERVED_ASSET_SEGMENTS: [&str; 1] = ["pop-flow"];

fn default_ui_module_credential() -> String {
    "session".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiModuleConfig {
    pub id: String,
    pub route: String,
    pub label: BTreeMap<String, String>,
    pub icon: String,
    pub assets: String,
    pub api: String,
    #[serde(default = "default_ui_module_credential")]
    pub credential: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
}

impl UiModuleConfig {
    pub fn new(
        id: impl Into<String>,
        route: impl Into<String>,
        label: BTreeMap<String, String>,
        icon: impl Into<String>,
        assets: impl Into<String>,
        api: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            route: route.into(),
            label,
            icon: icon.into(),
            assets: assets.into(),
            api: api.into(),
            credential: default_ui_module_credential(),
            section: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct AdminConfig {
    #[serde(rename = "global_tokens")]
    pub global_tokens: Vec<GlobalTokenConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalTokenConfig {
    pub label: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct AuthConfig {
    pub mode: AuthMode,
    pub pop_auth: bool,
    pub external: ExternalAuthConfig,
}

impl AuthConfig {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AuthMode {
    #[default]
    #[serde(rename = "token")]
    Token,
    #[serde(rename = "external")]
    External,
    #[serde(rename = "token+external")]
    TokenAndExternal,
}

impl AuthMode {
    pub fn uses_tokens(self) -> bool {
        matches!(self, Self::Token | Self::TokenAndExternal)
    }

    pub fn uses_external(self) -> bool {
        matches!(self, Self::External | Self::TokenAndExternal)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ExternalAuthConfig {
    pub issuer: String,
    pub audience: String,
    pub jwks_url: Option<String>,
    pub jwks_file: Option<PathBuf>,
    pub org_claim: String,
    pub roles_claim: String,
    pub scope_claim: String,
    pub name_claim: String,
    pub platform_scopes: BTreeSet<String>,
    pub clock_skew_seconds: u64,
    pub levels: BTreeMap<String, AuthLevel>,
}

impl Default for ExternalAuthConfig {
    fn default() -> Self {
        Self {
            issuer: String::new(),
            audience: String::new(),
            jwks_url: None,
            jwks_file: None,
            org_claim: "org_id".to_owned(),
            roles_claim: "roles".to_owned(),
            scope_claim: "scope".to_owned(),
            name_claim: "name".to_owned(),
            platform_scopes: BTreeSet::new(),
            clock_skew_seconds: 60,
            levels: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthLevel {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "write")]
    Write,
    #[serde(rename = "admin")]
    Admin,
    #[serde(rename = "platform")]
    Platform,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TurnConfig {
    pub dispatch_interval_ms: u64,
    pub model_failure_attempts: u32,
    pub model_failure_delay_ms: u64,
    #[serde(default)]
    pub inbound_quiet_ms: u64,
}

pub const INBOUND_QUIET_MAX_MS: u64 = 10_000;

impl Default for TurnConfig {
    fn default() -> Self {
        Self {
            dispatch_interval_ms: 1000,
            model_failure_attempts: 3,
            model_failure_delay_ms: 30_000,
            inbound_quiet_ms: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServerConfig {
    pub address: IpAddr,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DataConfig {
    pub directory: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness_db: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rag_db: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blobs: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatars: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LogConfig {
    pub level: String,
    pub format: Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    #[serde(rename = "readable")]
    Legible,
    Json,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RetentionConfig {
    pub days: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LimitsConfig {
    #[serde(rename = "simultaneous_turns")]
    pub concurrent_turns: u32,
    #[serde(rename = "simultaneous_turns_per_org")]
    pub concurrent_turns_per_org: u32,
    pub rate_per_org_per_minute: u32,
}

pub const ACCEPTED_LLM_PROVIDERS: [&str; 2] = ["openai_compativel", "antigravity2api"];

pub fn llm_provider_accepted(name: &str) -> bool {
    ACCEPTED_LLM_PROVIDERS.contains(&name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VisionMode {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LlmConfig {
    pub provider: String,
    pub url_base: String,
    #[serde(rename = "key_env")]
    pub api_key_env: String,
    #[serde(rename = "model_turn_refusal")]
    pub refuse_model_turn: bool,
    pub model: String,
    pub timeout_seconds: u32,
    pub retries: u32,
    #[serde(rename = "simultaneous")]
    pub concurrent_calls: u32,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub vision: VisionMode,
}

impl LlmConfig {
    pub fn endpoint_configured(&self) -> bool {
        !self.url_base.trim().is_empty() && !self.model.trim().is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ProviderConfig {
    pub provider: Option<String>,
    pub url_base: Option<String>,
    #[serde(rename = "key_env")]
    pub api_key_env: Option<String>,
    #[serde(rename = "model_turn_refusal")]
    pub refuse_model_turn: Option<bool>,
    pub model: Option<String>,
    pub timeout_seconds: Option<u32>,
    pub retries: Option<u32>,
    #[serde(rename = "simultaneous")]
    pub concurrent_calls: Option<u32>,
    pub temperature: Option<f32>,
    pub max_output_tokens: Option<u32>,
    pub vision: Option<VisionMode>,
}

impl ProviderConfig {
    pub fn effective(&self, llm: &LlmConfig) -> LlmConfig {
        LlmConfig {
            provider: self
                .provider
                .clone()
                .unwrap_or_else(|| llm.provider.clone()),
            url_base: self
                .url_base
                .clone()
                .unwrap_or_else(|| llm.url_base.clone()),
            api_key_env: self
                .api_key_env
                .clone()
                .unwrap_or_else(|| llm.api_key_env.clone()),
            refuse_model_turn: self.refuse_model_turn.unwrap_or(llm.refuse_model_turn),
            model: self.model.clone().unwrap_or_else(|| llm.model.clone()),
            timeout_seconds: self.timeout_seconds.unwrap_or(llm.timeout_seconds),
            retries: self.retries.unwrap_or(llm.retries),
            concurrent_calls: self.concurrent_calls.unwrap_or(llm.concurrent_calls),
            temperature: self.temperature.unwrap_or(llm.temperature),
            max_output_tokens: self.max_output_tokens.unwrap_or(llm.max_output_tokens),
            vision: self.vision.unwrap_or(llm.vision),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct JevConfig {
    #[serde(rename = "active")]
    pub enabled: bool,
    pub url_base: String,
    pub model: String,
    pub timeout_seconds: u32,
    pub retries: u32,
    pub gates: JevGates,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HandoffConfig {
    pub automatic_message: String,
    #[serde(rename = "guidance_active")]
    pub guidance_enabled: bool,
    pub guidance_confidence: f64,
    pub guidance_timeout_seconds: u32,
    #[serde(rename = "guidance_contact_product_ingestion")]
    pub guidance_product_ingestion: String,
    pub guidance_venomous_animal: String,
    pub guidance_other_health_risk: String,
}

impl Default for HandoffConfig {
    fn default() -> Self {
        Self {
            automatic_message: "Your conversation has been transferred to a human attendant on \
our team, who will answer it here. 🙋"
                .to_owned(),
            guidance_enabled: true,
            guidance_confidence: 0.5,
            guidance_timeout_seconds: 4,
            guidance_product_ingestion: "⚠️ If someone swallowed or had contact with the \
product, seek medical help now or call SAMU (192) or the poison control line (0800 722 6001). \
Bring the product packaging. Do not induce vomiting and do not give anything to drink or eat \
without medical guidance."
                .to_owned(),
            guidance_venomous_animal: "⚠️ Do not touch or try to catch the animal. Keep children \
and other people away from it and, if you can, close the door of the room. If someone was bitten, \
go to an emergency room now or call SAMU (192)."
                .to_owned(),
            guidance_other_health_risk: "⚠️ If someone is at health risk right now, call \
SAMU (192) or go to an emergency room without waiting for our answer."
                .to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FlowsConfig {
    #[serde(rename = "active")]
    pub enabled: bool,
    pub max_flows_per_org: u32,
    pub max_source_bytes: u64,
    pub max_nodes: u32,
    pub max_data_bytes: u64,
    pub max_rule_ticks: u64,
    pub max_rule_heap: u64,
    #[serde(rename = "max_decision_jumps")]
    pub max_decision_hops: u32,
    pub revision_cache_mb: u32,
}

impl Default for FlowsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_flows_per_org: 100,
            max_source_bytes: 32_768,
            max_nodes: 60,
            max_data_bytes: 65_536,
            max_rule_ticks: 10_000,
            max_rule_heap: 1_048_576,
            max_decision_hops: 10,
            revision_cache_mb: 16,
        }
    }
}

impl FlowsConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_flows(self)
    }
}

pub const AUTO_CLOSE_EXCLUDED_CHANNELS: [&str; 4] = ["internal", "assistant", "test", "site"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AutoCloseConfig {
    pub enabled: bool,
    pub interval_minutes: u32,
    pub inactivity_minutes: u32,
    pub max_per_cycle: u32,
    pub channels: Vec<String>,
}

impl Default for AutoCloseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: 20,
            inactivity_minutes: 60,
            max_per_cycle: 500,
            channels: vec!["whatsapp".to_owned()],
        }
    }
}

impl AutoCloseConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_auto_close(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct UpdateCheckConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl UpdateCheckConfig {
    pub fn is_default(&self) -> bool {
        self.enabled.is_none()
    }

    pub fn resolved_enabled(&self, auth: &AuthConfig) -> bool {
        self.enabled.unwrap_or(!auth.pop_auth)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct McpConfig {
    pub enabled: bool,
    pub public_base_url: String,
    pub allowed_origins: Vec<String>,
    pub rate_limit_per_minute: u32,
    pub write_rate_limit_per_minute: u32,
    pub max_result_chars: usize,
    pub max_inline_bytes: usize,
    pub max_upload_bytes: usize,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            public_base_url: String::new(),
            allowed_origins: Vec::new(),
            rate_limit_per_minute: 120,
            write_rate_limit_per_minute: 30,
            max_result_chars: 24_000,
            max_inline_bytes: 1_048_576,
            max_upload_bytes: 10_485_760,
        }
    }
}

impl McpConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_mcp(self)
    }
}

pub const DOCUMENTS_LINK_TTL_MIN_DAYS: u32 = 1;
pub const DOCUMENTS_LINK_TTL_MAX_DAYS: u32 = 30;
pub const DOCUMENTS_LINK_TTL_DEFAULT_DAYS: u32 = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DocumentsConfig {
    pub public_base_url: String,
    pub link_ttl_days: u32,
}

impl Default for DocumentsConfig {
    fn default() -> Self {
        Self {
            public_base_url: String::new(),
            link_ttl_days: DOCUMENTS_LINK_TTL_DEFAULT_DAYS,
        }
    }
}

impl DocumentsConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_documents(self)
    }

    pub fn public_base(&self) -> Option<&str> {
        let base = self.public_base_url.trim().trim_end_matches('/');
        (!base.is_empty()).then_some(base)
    }

    pub fn link_ttl_ms(&self) -> i64 {
        i64::from(self.link_ttl_days)
            .saturating_mul(24)
            .saturating_mul(60)
            .saturating_mul(60)
            .saturating_mul(1000)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct JevGates {
    pub g1: bool,
    pub g3: bool,
    pub g4: bool,
    pub g5: bool,
    pub g6: bool,
    pub g7: bool,
    pub g8: bool,
    pub g9: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredJevGates {
    #[serde(default)]
    g1: bool,
    #[serde(default, rename = "g2")]
    _g2: bool,
    #[serde(default = "enabled_by_default")]
    g3: bool,
    #[serde(default)]
    g4: bool,
    #[serde(default = "enabled_by_default")]
    g5: bool,
    #[serde(default)]
    g6: bool,
    #[serde(default)]
    g7: bool,
    #[serde(default = "enabled_by_default")]
    g8: bool,
    #[serde(default = "enabled_by_default")]
    g9: bool,
}

impl From<StoredJevGates> for JevGates {
    fn from(stored: StoredJevGates) -> Self {
        Self {
            g1: stored.g1,
            g3: stored.g3,
            g4: stored.g4,
            g5: stored.g5,
            g6: stored.g6,
            g7: stored.g7,
            g8: stored.g8,
            g9: stored.g9,
        }
    }
}

impl<'de> Deserialize<'de> for JevGates {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        StoredJevGates::deserialize(deserializer).map(Self::from)
    }
}

fn enabled_by_default() -> bool {
    true
}

impl JevGates {
    pub const fn default_value() -> Self {
        Self {
            g1: false,
            g3: true,
            g4: false,
            g5: true,
            g6: false,
            g7: false,
            g8: true,
            g9: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum EvolutionInbound {
    #[default]
    Webhook,
    Websocket,
}

impl EvolutionInbound {
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Webhook)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EvolutionWebsocketConfig {
    pub catchup_max_lookback_secs: u64,
    pub catchup_overlap_secs: u64,
    pub reconnect_max_backoff_secs: u64,
    pub catchup_interval_secs: u64,
}

impl Default for EvolutionWebsocketConfig {
    fn default() -> Self {
        Self {
            catchup_max_lookback_secs: 21_600,
            catchup_overlap_secs: 120,
            reconnect_max_backoff_secs: 30,
            catchup_interval_secs: 600,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionConfig {
    pub url_base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook_base_url: Option<String>,
    #[serde(default, skip_serializing_if = "EvolutionInbound::is_default")]
    pub inbound: EvolutionInbound,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub websocket: Option<EvolutionWebsocketConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<EvolutionInstanceConfig>,
}

impl EvolutionConfig {
    pub fn webhook_ignored(&self) -> bool {
        self.inbound == EvolutionInbound::Websocket && self.webhook_base_url.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvolutionInstanceConfig {
    pub org_id: String,
    pub instance: String,
    pub integration_id: String,
    pub secret_env: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MatrixConfig {
    pub enabled: bool,
    pub homeserver_url: String,
    pub server_name: String,
    pub prefix: String,
    pub concurrency: u32,
    pub interval_ms: u64,
    pub agent_power: u8,
    pub attachment_retention_days: u32,
}

impl Default for MatrixConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            homeserver_url: String::new(),
            server_name: String::new(),
            prefix: "ph".to_owned(),
            concurrency: 8,
            interval_ms: 500,
            agent_power: 50,
            attachment_retention_days: 4,
        }
    }
}

impl MatrixConfig {
    pub fn validate(&self) -> DomainResult<()> {
        validate_matrix(self)
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            address: IpAddr::from([127, 0, 0, 1]),
            port: 7480,
        }
    }
}

impl Default for DataConfig {
    fn default() -> Self {
        Self {
            directory: PathBuf::from("data"),
            harness_db: None,
            rag_db: None,
            blobs: None,
            models: None,
            avatars: None,
        }
    }
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            level: "info".to_owned(),
            format: Format::Legible,
        }
    }
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self { days: 30 }
    }
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            concurrent_turns: 200,
            concurrent_turns_per_org: 50,
            rate_per_org_per_minute: 600,
        }
    }
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: "openai_compativel".to_owned(),
            url_base: String::new(),
            api_key_env: "LLM_API_KEY".to_owned(),
            refuse_model_turn: true,
            model: String::new(),
            timeout_seconds: 150,
            retries: 2,
            concurrent_calls: 32,
            temperature: 0.0,
            max_output_tokens: 4096,
            vision: VisionMode::Auto,
        }
    }
}

impl Default for JevConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url_base: "https://api.typesafe.ai".to_owned(),
            model: "jev-latest".to_owned(),
            timeout_seconds: 8,
            retries: 1,
            gates: JevGates::default_value(),
        }
    }
}

impl HarnessConfig {
    pub fn validate_agent_instructions(
        &self,
        org: OrgId,
        instructions: &StructuredInstructions,
    ) -> DomainResult<()> {
        let declared = self.http_tools.get(&org);
        instructions
            .validate_with_tools(|name| declared.is_some_and(|tools| tools.contains_key(name)))
    }

    pub fn update_check_enabled(&self) -> bool {
        self.update_check.resolved_enabled(&self.auth)
    }

    pub fn validate(&self) -> DomainResult<()> {
        self.validate_common(false)
    }

    pub fn validate_managed_base(&self) -> DomainResult<()> {
        self.validate_common(true)
    }

    fn validate_common(&self, allow_partial_llm_endpoint: bool) -> DomainResult<()> {
        validate_server(&self.server)?;
        validate_data(&self.data)?;
        validate_log(&self.log)?;
        validate_limits(&self.limits)?;
        validate_llm_with_mode(&self.llm, !allow_partial_llm_endpoint)?;
        self.validate_providers()?;
        validate_jev(&self.jev)?;
        validate_handoff(&self.handoff)?;
        validate_turn(&self.turn)?;
        validate_admin(&self.admin)?;
        validate_auth(&self.auth, &self.admin)?;
        validate_assistant(&self.assistant)?;
        validate_ui(&self.ui)?;
        if !(1..=256 * 1024).contains(&self.site_chat.max_text_bytes) {
            return Err(DomainError::Validation {
                field: "site_chat.max_text_bytes",
                reason: "inform a value from 1 to 262144 bytes".to_owned(),
            });
        }
        if self
            .site_chat
            .allowed_tools
            .iter()
            .any(|name| !self.site_chat.permits_tool(name))
        {
            return Err(DomainError::Validation {
                field: "site_chat.allowed_tools",
                reason: "the list contains a tool that is not available for site conversations"
                    .to_owned(),
            });
        }
        if !(1..=256 * 1024).contains(&self.adapter_chat.max_text_bytes) {
            return Err(DomainError::Validation {
                field: "adapter_chat.max_text_bytes",
                reason: "inform a value from 1 to 262144 bytes".to_owned(),
            });
        }
        validate_http_tools(&self.http_tools)?;
        validate_http_effects(&self.http_effects)?;
        validate_plugins(&self.plugins)?;
        validate_mcp(&self.mcp)?;
        if let Some(evolution) = &self.evolution {
            validate_url("evolution.url_base", &evolution.url_base)?;
            if let Some(webhook_base_url) = &evolution.webhook_base_url {
                validate_webhook_base_url(webhook_base_url)?;
            }
            validate_evolution_instances(&evolution.instances)?;
            if let Some(websocket) = &evolution.websocket {
                validate_evolution_websocket(websocket)?;
            }
        }
        if let Some(matrix) = &self.matrix {
            matrix.validate()?;
        }
        validate_flows(&self.flows)?;
        validate_avatars(&self.avatars)?;
        validate_media(&self.media)?;
        if let Some(transcription) = &self.transcription {
            validate_transcription(transcription)?;
        }
        validate_auto_close(&self.auto_close)?;
        validate_documents(&self.documents)?;
        Ok(())
    }

    pub fn provider_names(&self) -> Vec<String> {
        self.providers.keys().cloned().collect()
    }

    pub fn effective_provider(&self, name: &str) -> Option<LlmConfig> {
        self.providers
            .get(name.trim())
            .map(|provider| provider.effective(&self.llm))
    }

    pub fn provider_is_default(choice: &str) -> bool {
        let choice = choice.trim();
        choice.is_empty() || llm_provider_accepted(choice)
    }

    pub fn validate_provider_choice(&self, choice: &str) -> DomainResult<()> {
        if Self::provider_is_default(choice) || self.providers.contains_key(choice.trim()) {
            return Ok(());
        }
        let declared = self.provider_names();
        let list = if declared.is_empty() {
            "none declared in [providers]".to_owned()
        } else {
            declared.join(", ")
        };
        Err(invalid(
            "provider",
            format!(
                "`{}` is not a provider of this instance; use empty (the [llm] default), {} or {} (legacy name), or one of [providers]: {}",
                choice.trim(),
                ACCEPTED_LLM_PROVIDERS[0],
                ACCEPTED_LLM_PROVIDERS[1],
                list
            ),
        ))
    }

    fn validate_providers(&self) -> DomainResult<()> {
        for (name, provider) in &self.providers {
            if !valid_provider_name(name) {
                return Err(invalid(
                    "providers",
                    format!("invalid name `{name}`: use lowercase letters, digits, `-` and `_`"),
                ));
            }
            if llm_provider_accepted(name) {
                return Err(invalid(
                    "providers",
                    format!(
                        "`{name}` is a protocol name and cannot be used as a provider name; pick another one"
                    ),
                ));
            }
            let url_base = provider.url_base.as_deref().unwrap_or(&self.llm.url_base);
            if url_base.trim().is_empty() {
                return Err(invalid(
                    "providers",
                    format!("`{name}`: empty url_base; set it in [providers.{name}] or in [llm]"),
                ));
            }
            let api_key_env = provider
                .api_key_env
                .as_deref()
                .unwrap_or(&self.llm.api_key_env);
            if api_key_env.trim().is_empty() {
                return Err(invalid(
                    "providers",
                    format!("`{name}`: empty key_env; set it in [providers.{name}] or in [llm]"),
                ));
            }
            let model = provider.model.as_deref().unwrap_or(&self.llm.model);
            if model.trim().is_empty() {
                return Err(invalid(
                    "providers",
                    format!("`{name}`: empty model; set it in [providers.{name}] or in [llm]"),
                ));
            }
            let effective = provider.effective(&self.llm);
            validate_llm(&effective)
                .map_err(|error| invalid("providers", format!("`{name}`: {error}")))?;
        }
        Ok(())
    }

    pub fn harness_db(&self) -> PathBuf {
        path_or_default(&self.data.harness_db, &self.data.directory, "harness.db")
    }

    pub fn rag_db(&self) -> PathBuf {
        path_or_default(&self.data.rag_db, &self.data.directory, "rag.db")
    }

    pub fn blobs(&self) -> PathBuf {
        path_or_default(&self.data.blobs, &self.data.directory, "blobs")
    }

    pub fn models(&self) -> PathBuf {
        path_or_default(&self.data.models, &self.data.directory, "models")
    }

    pub fn avatars_folder(&self) -> PathBuf {
        path_or_default(&self.data.avatars, &self.data.directory, "avatars")
    }
}

fn path_or_default(given: &Option<PathBuf>, directory: &Path, default_value: &str) -> PathBuf {
    given
        .clone()
        .unwrap_or_else(|| directory.join(default_value))
}

fn invalid(field: &'static str, reason: impl Into<String>) -> DomainError {
    DomainError::Validation {
        field,
        reason: reason.into(),
    }
}

fn validate_plugins(plugins: &PluginsConfig) -> DomainResult<()> {
    let mut seen: Vec<String> = Vec::with_capacity(plugins.integrations.len());
    for (index, plugin) in plugins.integrations.iter().enumerate() {
        let kind = plugin.kind.trim();
        if kind.is_empty() {
            return Err(invalid(
                "plugins.integrations.kind",
                format!("item {} without `kind`", index + 1),
            ));
        }
        if plugin.program.as_os_str().is_empty() {
            return Err(invalid(
                "plugins.integrations.programa",
                format!("the plugin `{kind}` does not declare the program"),
            ));
        }
        if seen.iter().any(|listed| listed == kind) {
            return Err(invalid(
                "plugins.integrations.kind",
                format!("the kind `{kind}` is declared twice"),
            ));
        }
        seen.push(kind.to_owned());
    }
    Ok(())
}

fn validate_server(server: &ServerConfig) -> DomainResult<()> {
    if !(1024..=65535).contains(&server.port) {
        return Err(invalid(
            "server.port",
            format!("{} is outside the range 1024 to 65535", server.port),
        ));
    }
    Ok(())
}

fn validate_data(data: &DataConfig) -> DomainResult<()> {
    if data.directory.as_os_str().is_empty() {
        return Err(invalid("data.directory", "empty path"));
    }
    for (field, path) in [
        ("data.harness_db", &data.harness_db),
        ("data.rag_db", &data.rag_db),
        ("data.blobs", &data.blobs),
        ("data.models", &data.models),
        ("data.avatars", &data.avatars),
    ] {
        if path.as_ref().is_some_and(|c| c.as_os_str().is_empty()) {
            return Err(invalid(field, "empty path"));
        }
    }
    Ok(())
}

fn validate_log(log: &LogConfig) -> DomainResult<()> {
    const LEVELS: [&str; 5] = ["trace", "debug", "info", "warn", "error"];
    if !LEVELS.contains(&log.level.as_str()) {
        return Err(invalid(
            "log.level",
            format!(
                "`{}` is not a level; use trace, debug, info, warn or error",
                log.level
            ),
        ));
    }
    Ok(())
}

fn validate_limits(limits: &LimitsConfig) -> DomainResult<()> {
    if !(1..=10_000).contains(&limits.concurrent_turns) {
        return Err(invalid(
            "limits.simultaneous_turns",
            "must be between 1 and 10000",
        ));
    }
    if !(1..=limits.concurrent_turns).contains(&limits.concurrent_turns_per_org) {
        return Err(invalid(
            "limits.simultaneous_turns_per_org",
            "must be from 1 up to the total of simultaneous turns",
        ));
    }
    if !(1..=100_000).contains(&limits.rate_per_org_per_minute) {
        return Err(invalid(
            "limits.rate_per_org_per_minute",
            "must be between 1 and 100000",
        ));
    }
    Ok(())
}

fn validate_llm(llm: &LlmConfig) -> DomainResult<()> {
    validate_llm_with_mode(llm, true)
}

fn validate_llm_with_mode(llm: &LlmConfig, require_endpoint_pair: bool) -> DomainResult<()> {
    if llm.provider.trim().is_empty() {
        return Err(invalid(
            "llm.provider",
            "empty provider name; use openai_compativel",
        ));
    }
    if !llm_provider_accepted(&llm.provider) {
        return Err(invalid(
            "llm.provider",
            format!(
                "`{}` is not an accepted provider; use {} or {} (legacy name)",
                llm.provider, ACCEPTED_LLM_PROVIDERS[0], ACCEPTED_LLM_PROVIDERS[1]
            ),
        ));
    }
    let url_base = llm.url_base.trim();
    let model = llm.model.trim();
    if require_endpoint_pair && !url_base.is_empty() && model.is_empty() {
        return Err(invalid(
            "llm.model",
            "empty model name; set both url_base and model in [llm], or leave both empty to run without a model endpoint",
        ));
    }
    if require_endpoint_pair && url_base.is_empty() && !model.is_empty() {
        return Err(invalid(
            "llm.url_base",
            "empty url_base; set both url_base and model in [llm], or leave both empty to run without a model endpoint",
        ));
    }
    if !url_base.is_empty() {
        validate_url("llm.url_base", &llm.url_base)?;
    }
    if !valid_env_name(&llm.api_key_env) {
        return Err(invalid(
            "llm.key_env",
            "must be the name of an environment variable (letters, digits and `_`, starting with a letter or `_`)",
        ));
    }
    if !(1..=600).contains(&llm.timeout_seconds) {
        return Err(invalid("llm.timeout_seconds", "must be between 1 and 600"));
    }
    if llm.retries > 5 {
        return Err(invalid("llm.retries", "at most 5"));
    }
    if !(1..=1000).contains(&llm.concurrent_calls) {
        return Err(invalid("llm.simultaneous", "must be between 1 and 1000"));
    }
    if !(0.0..=2.0).contains(&llm.temperature) {
        return Err(invalid("llm.temperature", "must be between 0 and 2"));
    }
    if !(1..=131_072).contains(&llm.max_output_tokens) {
        return Err(invalid(
            "llm.max_output_tokens",
            "must be between 1 and 131072",
        ));
    }
    Ok(())
}

fn valid_provider_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn validate_jev(jev: &JevConfig) -> DomainResult<()> {
    validate_url("jev.url_base", &jev.url_base)?;
    if jev.model.trim().is_empty() {
        return Err(invalid("jev.model", "empty model name"));
    }
    if !(1..=60).contains(&jev.timeout_seconds) {
        return Err(invalid("jev.timeout_seconds", "must be between 1 and 60"));
    }
    if jev.retries > 3 {
        return Err(invalid("jev.retries", "at most 3"));
    }
    Ok(())
}

fn validate_turn(turn: &TurnConfig) -> DomainResult<()> {
    if !(100..=60_000).contains(&turn.dispatch_interval_ms) {
        return Err(invalid(
            "turn.dispatch_interval_ms",
            "must be between 100 and 60000 milliseconds",
        ));
    }
    if !(1..=10).contains(&turn.model_failure_attempts) {
        return Err(invalid(
            "turn.model_failure_attempts",
            "must be between 1 and 10",
        ));
    }
    if !(1_000..=600_000).contains(&turn.model_failure_delay_ms) {
        return Err(invalid(
            "turn.model_failure_delay_ms",
            "must be between 1000 and 600000 milliseconds",
        ));
    }
    if turn.inbound_quiet_ms > INBOUND_QUIET_MAX_MS {
        return Err(invalid(
            "turn.inbound_quiet_ms",
            "must be between 0 and 10000 milliseconds",
        ));
    }
    Ok(())
}

fn validate_handoff(handoff: &HandoffConfig) -> DomainResult<()> {
    if !(0.0..=1.0).contains(&handoff.guidance_confidence) {
        return Err(invalid(
            "handoff.guidance_confidence",
            "must be between 0 and 1",
        ));
    }
    if !(1..=60).contains(&handoff.guidance_timeout_seconds) {
        return Err(invalid(
            "handoff.guidance_timeout_seconds",
            "must be between 1 and 60",
        ));
    }
    if handoff.automatic_message.trim().is_empty() {
        return Err(invalid(
            "handoff.automatic_message",
            "the automatic handoff message cannot be empty",
        ));
    }
    Ok(())
}

fn validate_admin(admin: &AdminConfig) -> DomainResult<()> {
    for (position, token) in admin.global_tokens.iter().enumerate() {
        let label = token.label.trim();
        if label.is_empty() || label.chars().count() > 80 {
            return Err(invalid(
                "admin.global_tokens[].label",
                format!(
                    "entry {}: the label must have from 1 to 80 characters",
                    position + 1
                ),
            ));
        }
        if !token.hash.trim().starts_with("$argon2") {
            return Err(invalid(
                "admin.global_tokens[].hash",
                format!(
                    "entry {}: the hash must be argon2 in PHC format (`$argon2id$...`); \
                     generate it with `poph token global`",
                    position + 1
                ),
            ));
        }
    }
    Ok(())
}

fn validate_auth(auth: &AuthConfig, admin: &AdminConfig) -> DomainResult<()> {
    if auth.pop_auth && !auth.mode.uses_external() {
        return Err(invalid(
            "auth.pop_auth",
            "`pop_auth` needs `auth.mode` to be `external` or `token+external`: the account \
             screens of the Console sign in against the external identity, which an installation \
             in `token` mode does not accept",
        ));
    }
    if !auth.mode.uses_external() {
        return Ok(());
    }
    if auth.mode == AuthMode::External && !admin.global_tokens.is_empty() {
        return Err(invalid(
            "auth.mode",
            "`external` mode conflicts with [admin].global_tokens: remove the global tokens or \
             use `token+external` mode",
        ));
    }
    let external = &auth.external;
    validate_url("auth.external.issuer", &external.issuer)?;
    if external.audience.trim().is_empty() {
        return Err(invalid("auth.external.audience", "audience is empty"));
    }
    match (&external.jwks_url, &external.jwks_file) {
        (Some(url), None) => validate_url("auth.external.jwks_url", url)?,
        (None, Some(file)) if file.as_os_str().is_empty() => {
            return Err(invalid(
                "auth.external.jwks_file",
                "jwks_file path is empty",
            ));
        }
        (None, Some(_)) => {}
        (Some(_), Some(_)) => {
            return Err(invalid(
                "auth.external.jwks_url",
                "provide only one of jwks_url and jwks_file",
            ));
        }
        (None, None) => {
            return Err(invalid(
                "auth.external.jwks_url",
                "provide jwks_url or jwks_file",
            ));
        }
    }
    for (field, claim) in [
        ("auth.external.org_claim", external.org_claim.as_str()),
        ("auth.external.roles_claim", external.roles_claim.as_str()),
        ("auth.external.scope_claim", external.scope_claim.as_str()),
    ] {
        if !valid_claim_name(claim) {
            return Err(invalid(
                field,
                "claim name may contain only letters, digits, `.`, `_` or `-`",
            ));
        }
    }
    if !external.name_claim.is_empty() && !valid_claim_name(&external.name_claim) {
        return Err(invalid(
            "auth.external.name_claim",
            "claim name may contain only letters, digits, `.`, `_` or `-`",
        ));
    }
    if external
        .platform_scopes
        .iter()
        .any(|scope| scope.trim().is_empty())
    {
        return Err(invalid(
            "auth.external.platform_scopes",
            "the list contains an empty scope",
        ));
    }
    if external.clock_skew_seconds > 300 {
        return Err(invalid(
            "auth.external.clock_skew_seconds",
            "must be between 0 and 300 seconds",
        ));
    }
    if external.levels.keys().any(|role| role.trim().is_empty()) {
        return Err(invalid(
            "auth.external.levels",
            "the map contains an empty role",
        ));
    }
    Ok(())
}

fn valid_claim_name(claim: &str) -> bool {
    !claim.is_empty()
        && claim.len() <= 64
        && claim
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn validate_assistant(assistant: &AssistantConfig) -> DomainResult<()> {
    if assistant.call_limit == 0 || assistant.call_limit > 100 {
        return Err(invalid(
            "assistant.call_limit",
            "inform a value from 1 to 100 client calls per turn",
        ));
    }
    if !(100..=120_000).contains(&assistant.call_timeout_ms) {
        return Err(invalid(
            "assistant.call_timeout_ms",
            "inform a timeout from 100 to 120000 milliseconds",
        ));
    }
    if assistant.reauth_max_age_s == 0 || assistant.reauth_max_age_s > 86_400 {
        return Err(invalid(
            "assistant.reauth_max_age_s",
            "inform a reauthentication window from 1 to 86400 seconds",
        ));
    }
    if assistant.token_budget == 0 || assistant.token_budget > 100_000 {
        return Err(invalid(
            "assistant.token_budget",
            "inform a token budget from 1 to 100000",
        ));
    }
    Ok(())
}

fn validate_ui(ui: &UiConfig) -> DomainResult<()> {
    let product_name = ui.product_name.trim();
    if product_name.is_empty() {
        return Err(invalid(
            "ui.product_name",
            "the product name cannot be empty",
        ));
    }
    if product_name.chars().count() > 120 {
        return Err(invalid(
            "ui.product_name",
            "the product name must have at most 120 characters",
        ));
    }
    validate_optional_ui_url("ui.logo_url", &ui.logo_url)?;
    validate_optional_ui_url("ui.login_url", &ui.login_url)?;
    validate_optional_ui_url("ui.plans_url", &ui.plans_url)?;
    validate_optional_ui_url("ui.help.url", &ui.help.url)?;
    if ui.help.text.chars().count() > 120 {
        return Err(invalid(
            "ui.help.text",
            "the help text must have at most 120 characters",
        ));
    }
    for (key, value) in &ui.theme {
        if !UI_THEME_KEYS.contains(&key.as_str()) {
            return Err(invalid(
                "ui.theme",
                format!(
                    "`ui.theme.{key}` is not a theme key; use one of: {}",
                    UI_THEME_KEYS.join(", ")
                ),
            ));
        }
        if !valid_hex_colour(value) {
            return Err(invalid(
                "ui.theme",
                format!("`ui.theme.{key}` must be #RGB, #RRGGBB or #RRGGBBAA"),
            ));
        }
    }
    for (index, link) in ui.links.iter().enumerate() {
        let label = link.label.trim();
        if label.is_empty() || label.chars().count() > 80 {
            return Err(invalid(
                "ui.links",
                format!("`ui.links[{index}].label` must have from 1 to 80 characters"),
            ));
        }
        if !link.url.is_empty() && !valid_absolute_ui_url(&link.url) {
            return Err(invalid(
                "ui.links",
                format!(
                    "`ui.links[{index}].url` must be an absolute http:// or https:// address without whitespace"
                ),
            ));
        }
    }
    validate_ui_parameter("ui.return_param", &ui.return_param)?;
    validate_ui_parameter("ui.token_param", &ui.token_param)?;
    if !matches!(ui.default_locale.as_str(), "" | "pt-BR" | "en-US") {
        return Err(invalid(
            "ui.default_locale",
            "inform an empty value, `pt-BR` or `en-US`",
        ));
    }
    if let Some(section) = &ui.pop_flow_section
        && !UI_MODULE_SECTIONS.contains(&section.as_str())
    {
        return Err(invalid(
            "ui.pop_flow_section",
            format!(
                "`ui.pop_flow_section` `{section}` is not a rail section; use one of: {}, or omit it for the default placement",
                UI_MODULE_SECTIONS.join(", ")
            ),
        ));
    }
    if let Some(label) = &ui.pop_flow_label {
        for (locale, text) in label {
            if !matches!(locale.as_str(), "en-US" | "pt-BR") {
                return Err(invalid(
                    "ui.pop_flow_label",
                    format!(
                        "`ui.pop_flow_label` locale `{locale}` is not supported; use `en-US` or `pt-BR`"
                    ),
                ));
            }
            if text.trim().is_empty() || text.chars().count() > 80 {
                return Err(invalid(
                    "ui.pop_flow_label",
                    format!("`ui.pop_flow_label.{locale}` must have from 1 to 80 characters"),
                ));
            }
        }
    }
    validate_ui_modules(&ui.modules)?;
    Ok(())
}

fn valid_ui_module_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && !value.ends_with('-')
        && !value.contains("--")
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn validate_ui_modules(modules: &[UiModuleConfig]) -> DomainResult<()> {
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    let mut routes: BTreeSet<&str> = BTreeSet::new();
    for (index, module) in modules.iter().enumerate() {
        let at = format!("ui.modules[{index}]");
        if !valid_ui_module_slug(&module.id) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.id` must be a slug of lowercase letters, digits and `-`, starting with a letter"
                ),
            ));
        }
        if !ids.insert(module.id.as_str()) {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.id` `{}` is declared twice", module.id),
            ));
        }
        if !valid_ui_module_slug(&module.route) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.route` must be one slug segment of lowercase letters, digits and `-`, starting with a letter"
                ),
            ));
        }
        if UI_MODULE_RESERVED_ROUTES.contains(&module.route.as_str()) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.route` `{}` is a built-in Console segment; use one of: {}",
                    module.route,
                    UI_MODULE_RESERVED_ROUTES.join(", ")
                ),
            ));
        }
        if !routes.insert(module.route.as_str()) {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.route` `{}` is declared twice", module.route),
            ));
        }
        let Some(en_us) = module.label.get("en-US") else {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.label` must carry an `en-US` entry"),
            ));
        };
        if en_us.trim().is_empty() || en_us.chars().count() > 80 {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.label.en-US` must have from 1 to 80 characters"),
            ));
        }
        for (locale, text) in &module.label {
            if !matches!(locale.as_str(), "en-US" | "pt-BR") {
                return Err(invalid(
                    "ui.modules",
                    format!(
                        "`{at}.label` locale `{locale}` is not supported; use `en-US` or `pt-BR`"
                    ),
                ));
            }
            if text.trim().is_empty() || text.chars().count() > 80 {
                return Err(invalid(
                    "ui.modules",
                    format!("`{at}.label.{locale}` must have from 1 to 80 characters"),
                ));
            }
        }
        if !UI_MODULE_ICONS.contains(&module.icon.as_str()) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.icon` `{}` is not a SofaUI icon name; use one of: {}",
                    module.icon,
                    UI_MODULE_ICONS.join(", ")
                ),
            ));
        }
        let asset_slug = module
            .assets
            .strip_prefix("/_")
            .and_then(|rest| rest.strip_suffix('/'));
        let Some(asset_slug) = asset_slug.filter(|slug| valid_ui_module_slug(slug)) else {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.assets` must be a `/_<slug>/` prefix with a slug segment"),
            ));
        };
        if UI_MODULE_RESERVED_ASSET_SEGMENTS.contains(&asset_slug) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.assets` `{}` overlaps a Harness-owned prefix",
                    module.assets
                ),
            ));
        }
        let api_slug = module
            .api
            .strip_prefix("/v1/")
            .and_then(|rest| rest.strip_suffix('/'));
        let Some(api_slug) = api_slug.filter(|slug| valid_ui_module_slug(slug)) else {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.api` must be a `/v1/<slug>/` prefix with a slug segment"),
            ));
        };
        if UI_MODULE_RESERVED_API_SEGMENTS.contains(&api_slug) {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.api` `{}` overlaps a Harness-owned prefix (`/v1/orgs`, `/v1/auth`, `/v1/internal`, `/v1/ui`, `/admin`)",
                    module.api
                ),
            ));
        }
        if module.credential != "session" {
            return Err(invalid(
                "ui.modules",
                format!("`{at}.credential` only accepts `session`; inform `session`"),
            ));
        }
        if let Some(section) = &module.section
            && !UI_MODULE_SECTIONS.contains(&section.as_str())
        {
            return Err(invalid(
                "ui.modules",
                format!(
                    "`{at}.section` `{section}` is not a rail section; use one of: {}, or omit it for the default placement",
                    UI_MODULE_SECTIONS.join(", ")
                ),
            ));
        }
        for (other_index, other) in modules.iter().enumerate().take(index) {
            if module.assets == other.assets
                || module.assets.starts_with(&other.assets)
                || other.assets.starts_with(&module.assets)
            {
                return Err(invalid(
                    "ui.modules",
                    format!(
                        "`{at}.assets` `{}` overlaps `ui.modules[{other_index}].assets` `{}`",
                        module.assets, other.assets
                    ),
                ));
            }
            if module.api == other.api
                || module.api.starts_with(&other.api)
                || other.api.starts_with(&module.api)
            {
                return Err(invalid(
                    "ui.modules",
                    format!(
                        "`{at}.api` `{}` overlaps `ui.modules[{other_index}].api` `{}`",
                        module.api, other.api
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn validate_optional_ui_url(field: &'static str, url: &str) -> DomainResult<()> {
    if url.is_empty() || valid_absolute_ui_url(url) {
        return Ok(());
    }
    Err(invalid(
        field,
        "the address must be an absolute http:// or https:// address without whitespace",
    ))
}

fn validate_ui_parameter(field: &'static str, value: &str) -> DomainResult<()> {
    if value.is_empty()
        || value.len() > 40
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(invalid(
            field,
            "use from 1 to 40 characters between letters, digits, `_` and `-`",
        ));
    }
    Ok(())
}

fn valid_absolute_ui_url(url: &str) -> bool {
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    !host.is_empty()
}

fn valid_hex_colour(value: &str) -> bool {
    let Some(digits) = value.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 6 | 8) && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_evolution_websocket(websocket: &EvolutionWebsocketConfig) -> DomainResult<()> {
    if !(60..=604_800).contains(&websocket.catchup_max_lookback_secs) {
        return Err(invalid(
            "evolution.websocket.catchup_max_lookback_secs",
            "inform a value from 60 to 604800",
        ));
    }
    if !(0..=3_600).contains(&websocket.catchup_overlap_secs) {
        return Err(invalid(
            "evolution.websocket.catchup_overlap_secs",
            "inform a value from 0 to 3600",
        ));
    }
    if websocket.catchup_overlap_secs >= websocket.catchup_max_lookback_secs {
        return Err(invalid(
            "evolution.websocket.catchup_overlap_secs",
            "inform a value less than catchup_max_lookback_secs",
        ));
    }
    if !(1..=600).contains(&websocket.reconnect_max_backoff_secs) {
        return Err(invalid(
            "evolution.websocket.reconnect_max_backoff_secs",
            "inform a value from 1 to 600",
        ));
    }
    if !(60..=86_400).contains(&websocket.catchup_interval_secs) {
        return Err(invalid(
            "evolution.websocket.catchup_interval_secs",
            "inform a value from 60 to 86400",
        ));
    }
    Ok(())
}

fn validate_evolution_instances(instances: &[EvolutionInstanceConfig]) -> DomainResult<()> {
    use crate::ids::{IntegrationId, OrgId};
    use std::collections::BTreeSet;
    use std::str::FromStr;

    let mut seen = BTreeSet::new();
    for instance in instances {
        if OrgId::from_str(instance.org_id.trim()).is_err() {
            return Err(invalid(
                "evolution.instances.org_id",
                "it is not a valid org id",
            ));
        }
        if IntegrationId::from_str(instance.integration_id.trim()).is_err() {
            return Err(invalid(
                "evolution.instances.integracao_id",
                "it is not a valid integration id",
            ));
        }
        let name = instance.instance.trim();
        let safe_name = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !safe_name {
            return Err(invalid(
                "evolution.instances.instancia",
                "use letters, digits, `-` or `_` (up to 64 characters), like the instance name in Evolution",
            ));
        }
        let variable = instance.secret_env.trim();
        let valid_variable = !variable.is_empty()
            && variable
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && !variable.starts_with(|c: char| c.is_ascii_digit());
        if !valid_variable {
            return Err(invalid(
                "evolution.instances.segredo_env",
                "environment variable name in uppercase (e.g. POPH_EVO_SECRET_STORE)",
            ));
        }
        if !seen.insert((instance.org_id.trim().to_owned(), name.to_owned())) {
            return Err(invalid(
                "evolution.instances",
                "the same instance appears twice for the same org",
            ));
        }
    }
    Ok(())
}

fn validate_http_tools(tools: &HttpToolsConfig) -> DomainResult<()> {
    for definitions in tools.values() {
        for (name, definition) in definitions {
            if !(3..=41).contains(&name.len())
                || !matches!(name.as_bytes(), [b'a'..=b'z', ..])
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(invalid(
                    "http_tools",
                    "invalid HTTP tool name (use ^[a-z][a-z0-9_]{2,40}$)",
                ));
            }
            if name != REGISTER_LEAD
                && (TOOLS_V1.contains(&name.as_str()) || name.replace('_', "") == "registerlead")
            {
                return Err(invalid(
                    "http_tools",
                    format!("reserved HTTP tool name: {name}"),
                ));
            }
            validate_url("http_tools.url", &definition.url)?;
            if !(1..=60_000).contains(&definition.timeout_ms) {
                return Err(invalid(
                    "http_tools.timeout_ms",
                    "inform a value from 1 to 60000 ms",
                ));
            }
            if !definition.authorization_env.starts_with("POPH_HTTP_TOOL_")
                || !definition
                    .authorization_env
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(invalid(
                    "http_tools.authorization_env",
                    "use the name of a POPH_HTTP_TOOL_* variable",
                ));
            }
            if definition.description.trim().is_empty()
                || definition
                    .parameters
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    != Some("object")
            {
                return Err(invalid(
                    "http_tools.parameters",
                    "inform the description and a JSON schema of type object",
                ));
            }
            if definition.response_fields.is_empty()
                || definition
                    .response_fields
                    .iter()
                    .any(|(name, pointer)| name.is_empty() || !pointer.starts_with('/'))
            {
                return Err(invalid(
                    "http_tools.response_fields",
                    "inform field names and JSON pointers starting with /",
                ));
            }
        }
    }
    Ok(())
}

fn validate_http_effects(effects: &HttpEffectsConfig) -> DomainResult<()> {
    for definitions in effects.values() {
        for (kind, definition) in definitions {
            if !HTTP_EFFECT_KINDS.contains(&kind.as_str()) {
                return Err(invalid(
                    "http_effects",
                    format!("effect kind without HTTP delivery: {kind}"),
                ));
            }
            validate_url("http_effects.url", &definition.url)?;
            if !(1..=60_000).contains(&definition.timeout_ms) {
                return Err(invalid(
                    "http_effects.timeout_ms",
                    "inform a value from 1 to 60000 ms",
                ));
            }
            if !definition
                .authorization_env
                .starts_with("POPH_HTTP_EFFECT_")
                || !definition
                    .authorization_env
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(invalid(
                    "http_effects.authorization_env",
                    "use the name of a POPH_HTTP_EFFECT_* variable",
                ));
            }
        }
    }
    Ok(())
}

fn validate_webhook_base_url(value: &str) -> DomainResult<()> {
    let field = "evolution.webhook_base_url";
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
    {
        return Err(invalid(
            field,
            "the address must be an absolute http:// or https:// URL without whitespace",
        ));
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or("");
    if rest.contains(['?', '#']) {
        return Err(invalid(
            field,
            "the address must not carry a query or a fragment",
        ));
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return Err(invalid(
            field,
            "the address must not carry user information",
        ));
    }
    let invalid_host = || {
        invalid(
            field,
            "the address must be an absolute http:// or https:// URL with a host",
        )
    };
    let (host, port): (&str, Option<&str>) = if let Some(stripped) = authority.strip_prefix('[') {
        let Some(close) = stripped.find(']') else {
            return Err(invalid_host());
        };
        let host = &authority[..close + 2];
        let tail = &authority[close + 2..];
        if tail.is_empty() {
            (host, None)
        } else if let Some(port) = tail.strip_prefix(':') {
            (host, Some(port))
        } else {
            return Err(invalid_host());
        }
    } else if authority.matches(':').count() > 1 {
        return Err(invalid_host());
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() || host == "[]" {
        return Err(invalid_host());
    }
    if let Some(port) = port
        && port.parse::<u16>().is_err()
    {
        return Err(invalid(
            field,
            "the port in the address must be numeric and in range",
        ));
    }
    Ok(())
}

fn validate_url(field: &'static str, url: &str) -> DomainResult<()> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(invalid(
            field,
            "the address must start with http:// or https://",
        ));
    }
    Ok(())
}

fn validate_matrix(matrix: &MatrixConfig) -> DomainResult<()> {
    if !matrix.enabled {
        return Ok(());
    }
    validate_url("matrix.homeserver_url", &matrix.homeserver_url)?;
    if !valid_server_name(&matrix.server_name) {
        return Err(invalid(
            "matrix.server_name",
            "use the Synapse domain (letters, digits, `.`, `-` or `:port`), without a slash or a space",
        ));
    }
    if !prefix_valid(&matrix.prefix) {
        return Err(invalid(
            "matrix.prefix",
            "use from 1 to 12 characters between `a` and `z` or `0` and `9",
        ));
    }
    if !(1..=64).contains(&matrix.concurrency) {
        return Err(invalid("matrix.concurrency", "outside the range 1 to 64"));
    }
    if !(50..=60_000).contains(&matrix.interval_ms) {
        return Err(invalid(
            "matrix.interval_ms",
            "outside the range 50 to 60000",
        ));
    }
    if matrix.agent_power > 100 {
        return Err(invalid(
            "matrix.agent_power",
            "the Matrix power level goes from 0 to 100",
        ));
    }
    if !(1..=365).contains(&matrix.attachment_retention_days) {
        return Err(invalid(
            "matrix.attachment_retention_days",
            "outside the range 1 to 365 days",
        ));
    }
    Ok(())
}

fn validate_avatars(avatars: &AvatarsConfig) -> DomainResult<()> {
    if avatars.max_bytes == 0 {
        return Err(invalid("avatars.max_bytes", "inform a positive value"));
    }
    if avatars.per_org_entries == 0 {
        return Err(invalid(
            "avatars.per_org_entries",
            "inform a positive value",
        ));
    }
    if avatars.per_org_bytes == 0 {
        return Err(invalid("avatars.per_org_bytes", "inform a positive value"));
    }
    if avatars.total_bytes == 0 {
        return Err(invalid("avatars.total_bytes", "inform a positive value"));
    }
    if avatars.concurrency == 0 {
        return Err(invalid("avatars.concurrency", "inform a positive value"));
    }
    if avatars.per_integration_per_minute == 0 {
        return Err(invalid(
            "avatars.per_integration_per_minute",
            "inform a positive value",
        ));
    }
    if avatars.per_integration_per_day == 0 {
        return Err(invalid(
            "avatars.per_integration_per_day",
            "inform a positive value",
        ));
    }
    if avatars.download_hosts.is_empty() {
        return Err(invalid(
            "avatars.download_hosts",
            "inform at least one host",
        ));
    }
    for host in &avatars.download_hosts {
        if !valid_avatar_host(host) {
            return Err(invalid(
                "avatars.download_hosts",
                format!(
                    "invalid host `{host}`: use a lowercase host name without scheme, port or path"
                ),
            ));
        }
    }
    Ok(())
}

fn validate_media(media: &MediaConfig) -> DomainResult<()> {
    if !(1..=MEDIA_MAX_FILE_BYTES_LIMIT).contains(&media.max_file_bytes) {
        return Err(invalid(
            "media.max_file_bytes",
            format!("outside the range 1 to {MEDIA_MAX_FILE_BYTES_LIMIT}"),
        ));
    }
    if media.backend != MediaBackend::S3 {
        return Ok(());
    }
    let Some(s3) = &media.s3 else {
        return Err(invalid("media.s3", "required when media.backend is \"s3\""));
    };
    validate_media_s3(s3)
}

fn validate_transcription(transcription: &TranscriptionConfig) -> DomainResult<()> {
    validate_url("transcription.url_base", &transcription.url_base)?;
    if !valid_env_name(&transcription.key_env) {
        return Err(invalid(
            "transcription.key_env",
            "must be the name of an environment variable (letters, digits and `_`, starting with a letter or `_`)",
        ));
    }
    if transcription.model.trim().is_empty() {
        return Err(invalid("transcription.model", "empty model name"));
    }
    if !(1..=600).contains(&transcription.max_seconds) {
        return Err(invalid(
            "transcription.max_seconds",
            "must be between 1 and 600 seconds",
        ));
    }
    let language = transcription.language.trim();
    if !language.is_empty()
        && (language.len() > 16
            || !language
                .chars()
                .all(|c| c.is_ascii_alphabetic() || matches!(c, '-' | '_')))
    {
        return Err(invalid(
            "transcription.language",
            "use a language code such as `pt` or `pt-BR`, or leave it empty for automatic detection",
        ));
    }
    Ok(())
}

fn validate_media_s3(s3: &MediaS3Config) -> DomainResult<()> {
    if media_endpoint_parts(&s3.endpoint).is_none() {
        return Err(invalid(
            "media.s3.endpoint",
            "use an http(s) base URL without path, query or userinfo",
        ));
    }
    if s3.region.trim().is_empty() {
        return Err(invalid("media.s3.region", "inform the region"));
    }
    if s3.bucket.trim().is_empty() {
        return Err(invalid("media.s3.bucket", "inform the bucket name"));
    }
    if s3.prefix.starts_with('/') {
        return Err(invalid("media.s3.prefix", "cannot start with a slash"));
    }
    if !valid_env_name(&s3.access_key_env) {
        return Err(invalid(
            "media.s3.access_key_env",
            "must be the name of an environment variable (letters, digits and `_`, starting with a letter or `_`)",
        ));
    }
    if !valid_env_name(&s3.secret_key_env) {
        return Err(invalid(
            "media.s3.secret_key_env",
            "must be the name of an environment variable (letters, digits and `_`, starting with a letter or `_`)",
        ));
    }
    Ok(())
}

fn media_endpoint_parts(endpoint: &str) -> Option<(&str, &str)> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() || endpoint.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = if let Some(rest) = endpoint.strip_prefix("https://") {
        ("https", rest)
    } else {
        ("http", endpoint.strip_prefix("http://")?)
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
    {
        return None;
    }
    let host = if let Some(after_open) = rest.strip_prefix('[') {
        let (host, port_part) = after_open.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        if !port_part.is_empty() {
            let port = port_part.strip_prefix(':')?;
            if !valid_media_port(port) {
                return None;
            }
        }
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return None;
        }
        host
    } else if let Some((host, port)) = rest.split_once(':') {
        if host.is_empty() || !valid_media_port(port) {
            return None;
        }
        if !valid_media_hostname(host) {
            return None;
        }
        host
    } else {
        if !valid_media_hostname(rest) {
            return None;
        }
        rest
    };
    Some((scheme, host))
}

fn valid_media_hostname(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

fn valid_media_port(port: &str) -> bool {
    !port.is_empty()
        && port.len() <= 5
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok_and(|number| number != 0)
}

fn media_endpoint_is_loopback(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

fn valid_avatar_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-'
        })
        && !host.contains("..")
}

fn validate_flows(flows: &FlowsConfig) -> DomainResult<()> {
    fn range_u64(field: &'static str, value: u64, min: u64, max: u64) -> DomainResult<()> {
        if (min..=max).contains(&value) {
            Ok(())
        } else {
            Err(invalid(field, format!("outside the range {min} to {max}")))
        }
    }
    range_u64(
        "flows.max_flows_per_org",
        u64::from(flows.max_flows_per_org),
        1,
        10_000,
    )?;
    range_u64(
        "flows.max_source_bytes",
        flows.max_source_bytes,
        1_024,
        1_048_576,
    )?;
    range_u64("flows.max_nodes", u64::from(flows.max_nodes), 1, 60)?;
    range_u64(
        "flows.max_data_bytes",
        flows.max_data_bytes,
        1_024,
        10_485_760,
    )?;
    range_u64("flows.max_rule_ticks", flows.max_rule_ticks, 100, 1_000_000)?;
    range_u64(
        "flows.max_rule_heap",
        flows.max_rule_heap,
        65_536,
        67_108_864,
    )?;
    range_u64(
        "flows.max_decision_jumps",
        u64::from(flows.max_decision_hops),
        1,
        100,
    )?;
    range_u64(
        "flows.revision_cache_mb",
        u64::from(flows.revision_cache_mb),
        0,
        4096,
    )?;
    Ok(())
}

fn validate_auto_close(auto_close: &AutoCloseConfig) -> DomainResult<()> {
    if !(1..=1440).contains(&auto_close.interval_minutes) {
        return Err(invalid(
            "auto_close.interval_minutes",
            "outside the range 1 to 1440",
        ));
    }
    if !(1..=43200).contains(&auto_close.inactivity_minutes) {
        return Err(invalid(
            "auto_close.inactivity_minutes",
            "outside the range 1 to 43200",
        ));
    }
    if !(1..=10000).contains(&auto_close.max_per_cycle) {
        return Err(invalid(
            "auto_close.max_per_cycle",
            "outside the range 1 to 10000",
        ));
    }
    if auto_close.channels.is_empty() {
        return Err(invalid(
            "auto_close.channels",
            "inform at least one channel",
        ));
    }
    let mut seen = BTreeSet::new();
    for channel in &auto_close.channels {
        if channel.trim().is_empty() || *channel != channel.to_lowercase() {
            return Err(invalid(
                "auto_close.channels",
                format!("invalid channel `{channel}`: use a lowercase name"),
            ));
        }
        if AUTO_CLOSE_EXCLUDED_CHANNELS.contains(&channel.as_str()) {
            return Err(invalid(
                "auto_close.channels",
                format!("channel `{channel}` is always excluded from automatic close"),
            ));
        }
        if !seen.insert(channel.as_str()) {
            return Err(invalid(
                "auto_close.channels",
                format!("duplicate channel `{channel}`"),
            ));
        }
    }
    Ok(())
}

fn validate_mcp(mcp: &McpConfig) -> DomainResult<()> {
    if !mcp.public_base_url.is_empty() {
        let value = mcp.public_base_url.trim();
        if value != mcp.public_base_url || !valid_mcp_base_url(value) {
            return Err(invalid(
                "mcp.public_base_url",
                "use an http(s) base URL without user information, query or fragment",
            ));
        }
    }
    for origin in &mcp.allowed_origins {
        if !valid_mcp_origin(origin) {
            return Err(invalid(
                "mcp.allowed_origins",
                format!("`{origin}` is not an http(s) origin (scheme://host[:port])"),
            ));
        }
    }
    for (field, value) in [
        (
            "mcp.rate_limit_per_minute",
            u64::from(mcp.rate_limit_per_minute),
        ),
        (
            "mcp.write_rate_limit_per_minute",
            u64::from(mcp.write_rate_limit_per_minute),
        ),
    ] {
        if !(1..=100_000).contains(&value) {
            return Err(invalid(field, "outside the range 1 to 100000"));
        }
    }
    if !(1_024..=10_000_000).contains(&mcp.max_result_chars) {
        return Err(invalid(
            "mcp.max_result_chars",
            "outside the range 1024 to 10000000",
        ));
    }
    if !(1_024..=104_857_600).contains(&mcp.max_inline_bytes) {
        return Err(invalid(
            "mcp.max_inline_bytes",
            "outside the range 1024 to 104857600",
        ));
    }
    if !(1_024..=104_857_600).contains(&mcp.max_upload_bytes) {
        return Err(invalid(
            "mcp.max_upload_bytes",
            "outside the range 1024 to 104857600",
        ));
    }
    Ok(())
}

fn validate_documents(documents: &DocumentsConfig) -> DomainResult<()> {
    if !documents.public_base_url.is_empty() {
        let value = documents.public_base_url.trim();
        if value != documents.public_base_url || !valid_mcp_base_url(value) {
            return Err(invalid(
                "documents.public_base_url",
                "use an http(s) base URL without user information, query or fragment",
            ));
        }
    }
    if !(DOCUMENTS_LINK_TTL_MIN_DAYS..=DOCUMENTS_LINK_TTL_MAX_DAYS)
        .contains(&documents.link_ttl_days)
    {
        return Err(invalid(
            "documents.link_ttl_days",
            format!(
                "must be between {DOCUMENTS_LINK_TTL_MIN_DAYS} and {DOCUMENTS_LINK_TTL_MAX_DAYS} days"
            ),
        ));
    }
    Ok(())
}

fn valid_mcp_base_url(value: &str) -> bool {
    if value.is_empty()
        || value
            .chars()
            .any(|character| character.is_whitespace() || matches!(character, '?' | '#'))
    {
        return false;
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    valid_mcp_authority(authority)
}

fn valid_mcp_origin(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"));
    let Some(rest) = rest else {
        return false;
    };
    if rest
        .chars()
        .any(|character| character.is_whitespace() || matches!(character, '?' | '#' | '@' | '/'))
    {
        return false;
    }
    valid_mcp_authority(rest)
}

fn valid_mcp_authority(authority: &str) -> bool {
    if authority.is_empty() || authority.contains('@') || authority.contains('/') {
        return false;
    }
    let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
        let Some(end) = inner.find(']') else {
            return false;
        };
        let host = &inner[..end];
        let rest = &inner[end + 1..];
        if rest.is_empty() {
            (host, None)
        } else {
            let Some(port) = rest.strip_prefix(':') else {
                return false;
            };
            (host, Some(port))
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() || host.chars().any(|character| character.is_whitespace()) {
        return false;
    }
    if let Some(port) = port {
        if port.is_empty() || port.len() > 5 || !port.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        if port.parse::<u16>().map(|value| value == 0).unwrap_or(true) {
            return false;
        }
    }
    true
}

fn prefix_valid(prefix: &str) -> bool {
    (1..=12).contains(&prefix.len())
        && prefix
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn valid_server_name(server_name: &str) -> bool {
    let name = server_name.trim();
    if name.is_empty() || name.len() > 255 || name != server_name {
        return false;
    }
    let (domain, port) = match name.rsplit_once(':') {
        Some((domain, port)) => (domain, Some(port)),
        None => (name, None),
    };
    if let Some(port) = port {
        if port.is_empty() || port.len() > 5 || !port.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        if port.parse::<u16>().map(|value| value == 0).unwrap_or(true) {
            return false;
        }
    }
    !domain.is_empty()
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.starts_with('-')
        && !domain.ends_with('-')
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct ClusterConfig {
    pub instance_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_instance: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<ClusterInstance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub orgs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClusterInstance {
    pub id: String,
    pub url: String,
}

impl ClusterConfig {
    pub fn declares_cluster(&self) -> bool {
        !self.instances.is_empty() || !self.orgs.is_empty()
    }

    pub fn empty(&self) -> bool {
        self.instance_id.trim().is_empty()
            && self.default_instance.is_none()
            && !self.declares_cluster()
    }

    pub fn org_instance(&self, org: &str) -> Option<&str> {
        let org = org.trim();
        if let Some(target) = self.orgs.get(org) {
            return Some(target.trim());
        }
        if let Some(default_value) = self
            .default_instance
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return Some(default_value);
        }
        if let Some(only_instance) = self.instances.first() {
            return Some(only_instance.id.trim());
        }
        None
    }

    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.empty() {
            return problems;
        }
        let local = self.instance_id.trim();
        if local.is_empty() {
            problems.push(
                "instance_id: required when cluster.toml exists (it is the name of this \
                 instance in the map)"
                    .to_owned(),
            );
        } else if !valid_instance_id(local) {
            problems.push(
                "instance_id: use letters, digits, `-`, `_` or `.` (up to 64 characters)"
                    .to_owned(),
            );
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (position, instance) in self.instances.iter().enumerate() {
            let id = instance.id.trim();
            let field = format!("instances[{}].id", position + 1);
            if !valid_instance_id(id) {
                problems.push(format!(
                    "{field}: use letters, digits, `-`, `_` or `.` (up to 64 characters)"
                ));
            } else if !seen.insert(id.to_owned()) {
                problems.push(format!("{field}: the instance `{id}` appears twice"));
            }
            if !valid_instance_url(&instance.url) {
                problems.push(format!(
                    "instances[{}].url: the address must start with http:// or https:// and have \
                     a destination (e.g. https://harness-2.example)",
                    position + 1
                ));
            }
        }
        if !self.instances.is_empty() && !local.is_empty() && !seen.contains(local) {
            problems.push(format!(
                "instance_id: `{local}` is not declared in `instances`"
            ));
        }
        let default_value = self
            .default_instance
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        match default_value {
            Some(default_value) if !seen.contains(default_value) => problems.push(format!(
                "default_instance: `{default_value}` is not declared in `instances`"
            )),
            None if self.instances.len() > 1 => problems.push(
                "default_instance: required when the cluster has more than one instance (it is \
                 where the orgs outside the map go)"
                    .to_owned(),
            ),
            _ => {}
        }
        for (org, instance) in &self.orgs {
            let key = org.trim();
            if key.is_empty() {
                problems.push("orgs: empty org key".to_owned());
                continue;
            }
            if key.chars().any(char::is_whitespace) {
                problems.push(format!("orgs.{org}: the org key cannot have spaces"));
            }
            let target = instance.trim();
            if !seen.contains(target) {
                problems.push(format!(
                    "orgs.{org}: the instance `{target}` does not exist in `instances`"
                ));
            }
        }
        problems
    }

    pub fn validate(&self) -> DomainResult<()> {
        let problems = self.problems();
        if problems.is_empty() {
            Ok(())
        } else {
            Err(DomainError::Validation {
                field: "cluster",
                reason: problems.join("; "),
            })
        }
    }

    pub fn fingerprint(&self) -> String {
        Self::stable_hash(&self.normalized())
    }

    pub fn map_fingerprint(&self) -> String {
        Self::stable_hash(&self.normalized_map())
    }

    fn stable_hash(text: &str) -> String {
        let mut a: u64 = 0xcbf2_9ce4_8422_2325;
        let mut b: u64 = 0x8422_2325_cbf2_9ce4;
        for byte in text.bytes() {
            a ^= u64::from(byte);
            a = a.wrapping_mul(0x0000_0100_0000_01b3);
            b = b.rotate_left(5) ^ u64::from(byte);
            b = b.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        format!("{a:016x}{b:016x}")
    }

    pub fn normalized(&self) -> String {
        let mut text = String::from("poph-cluster-1\n");
        text.push_str(&format!("local={}\n", self.instance_id.trim()));
        text.push_str(&self.normalized_map());
        text
    }

    pub fn normalized_map(&self) -> String {
        let mut instances: Vec<(&str, &str)> = self
            .instances
            .iter()
            .map(|instance| (instance.id.trim(), instance.url.trim()))
            .collect();
        instances.sort_unstable();
        let default_value = self
            .default_instance
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                (self.instances.len() == 1)
                    .then(|| self.instances[0].id.trim())
                    .filter(|id| !id.is_empty())
            })
            .unwrap_or("");
        let mut text = String::from("poph-cluster-mapa-1\n");
        text.push_str(&format!("default={default_value}\n"));
        for (id, url) in instances {
            text.push_str(&format!("instance={id}\t{url}\n"));
        }
        for (org, target) in &self.orgs {
            text.push_str(&format!("org={}\t{}\n", org.trim(), target.trim()));
        }
        text
    }
}

fn valid_instance_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn valid_instance_url(url: &str) -> bool {
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"));
    matches!(rest, Some(target) if !target.is_empty() && !target.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert_eq!(HarnessConfig::default().validate(), Ok(()));
    }

    fn evolution_with_websocket(websocket: EvolutionWebsocketConfig) -> HarnessConfig {
        HarnessConfig {
            evolution: Some(EvolutionConfig {
                url_base: "http://127.0.0.1:8081".to_owned(),
                inbound: EvolutionInbound::Websocket,
                websocket: Some(websocket),
                ..EvolutionConfig::default()
            }),
            ..HarnessConfig::default()
        }
    }

    fn set_websocket_field(websocket: &mut EvolutionWebsocketConfig, name: &str, value: u64) {
        match name {
            "catchup_max_lookback_secs" => websocket.catchup_max_lookback_secs = value,
            "catchup_overlap_secs" => websocket.catchup_overlap_secs = value,
            "reconnect_max_backoff_secs" => websocket.reconnect_max_backoff_secs = value,
            "catchup_interval_secs" => websocket.catchup_interval_secs = value,
            other => panic!("key without a range in the test: {other}"),
        }
    }

    #[test]
    fn evolution_absent_inbound_defaults_to_webhook() {
        let config: EvolutionConfig =
            serde_json::from_str(r#"{"url_base":"http://127.0.0.1:8081"}"#)
                .expect("evolution without inbound");
        assert_eq!(config.inbound, EvolutionInbound::Webhook);
        assert_eq!(config.websocket, None);
        assert!(!config.webhook_ignored());
        let explicit: EvolutionConfig =
            serde_json::from_str(r#"{"url_base":"http://127.0.0.1:8081","inbound":"webhook"}"#)
                .expect("evolution with explicit webhook");
        assert_eq!(explicit.inbound, EvolutionInbound::Webhook);
    }

    #[test]
    fn evolution_websocket_inbound_parses_and_marks_the_webhook_ignored() {
        let config: EvolutionConfig =
            serde_json::from_str(r#"{"url_base":"http://127.0.0.1:8081","inbound":"websocket"}"#)
                .expect("evolution with websocket inbound");
        assert_eq!(config.inbound, EvolutionInbound::Websocket);
        assert!(!config.webhook_ignored());
        let with_webhook_url: EvolutionConfig = serde_json::from_str(
            r#"{"url_base":"http://127.0.0.1:8081","inbound":"websocket","webhook_base_url":"http://127.0.0.1:7480"}"#,
        )
        .expect("evolution websocket with a webhook url");
        assert!(with_webhook_url.webhook_ignored());
        let webhook_mode: EvolutionConfig = serde_json::from_str(
            r#"{"url_base":"http://127.0.0.1:8081","webhook_base_url":"http://127.0.0.1:7480"}"#,
        )
        .expect("evolution webhook with a webhook url");
        assert!(!webhook_mode.webhook_ignored());
    }

    #[test]
    fn evolution_unknown_inbound_value_is_rejected() {
        let parsed: Result<EvolutionConfig, _> =
            serde_json::from_str(r#"{"url_base":"http://127.0.0.1:8081","inbound":"polling"}"#);
        assert!(parsed.is_err(), "unknown inbound must be refused");
    }

    #[test]
    fn evolution_without_inbound_serializes_identically() {
        let source =
            r#"{"url_base":"http://127.0.0.1:8081","webhook_base_url":"http://127.0.0.1:7480"}"#;
        let config: EvolutionConfig = serde_json::from_str(source).expect("evolution config");
        let json = serde_json::to_string(&config).expect("serialize evolution");
        assert_eq!(json, source);
        let minimal = EvolutionConfig {
            url_base: "http://127.0.0.1:8081".to_owned(),
            ..EvolutionConfig::default()
        };
        assert_eq!(
            serde_json::to_string(&minimal).expect("serialize minimal evolution"),
            r#"{"url_base":"http://127.0.0.1:8081"}"#
        );
    }

    #[test]
    fn evolution_inbound_serializes_only_when_not_the_default() {
        let webhook = EvolutionConfig {
            url_base: "http://127.0.0.1:8081".to_owned(),
            inbound: EvolutionInbound::Webhook,
            ..EvolutionConfig::default()
        };
        let json = serde_json::to_string(&webhook).expect("serialize webhook evolution");
        assert!(!json.contains("inbound"), "json: {json}");
        let websocket = EvolutionConfig {
            inbound: EvolutionInbound::Websocket,
            ..webhook
        };
        assert_eq!(
            serde_json::to_string(&websocket).expect("serialize websocket evolution"),
            r#"{"url_base":"http://127.0.0.1:8081","inbound":"websocket"}"#
        );
    }

    #[test]
    fn evolution_websocket_defaults_and_partial_table() {
        let defaults = EvolutionWebsocketConfig::default();
        assert_eq!(defaults.catchup_max_lookback_secs, 21_600);
        assert_eq!(defaults.catchup_overlap_secs, 120);
        assert_eq!(defaults.reconnect_max_backoff_secs, 30);
        assert_eq!(defaults.catchup_interval_secs, 600);
        let config: EvolutionConfig = serde_json::from_str(
            r#"{"url_base":"http://127.0.0.1:8081","inbound":"websocket","websocket":{"catchup_interval_secs":900}}"#,
        )
        .expect("evolution with a partial websocket table");
        assert_eq!(
            config.websocket,
            Some(EvolutionWebsocketConfig {
                catchup_interval_secs: 900,
                ..EvolutionWebsocketConfig::default()
            })
        );
        let empty: EvolutionConfig =
            serde_json::from_str(r#"{"url_base":"http://127.0.0.1:8081","websocket":{}}"#)
                .expect("evolution with an empty websocket table");
        assert_eq!(empty.websocket, Some(EvolutionWebsocketConfig::default()));
    }

    #[test]
    fn evolution_websocket_unknown_key_is_rejected() {
        let parsed: Result<EvolutionConfig, _> = serde_json::from_str(
            r#"{"url_base":"http://127.0.0.1:8081","inbound":"websocket","websocket":{"unknown_tuning":1}}"#,
        );
        assert!(parsed.is_err(), "unknown websocket key must be refused");
    }

    #[test]
    fn evolution_websocket_ranges_accept_edges_and_refuse_outside() {
        let ranges: &[(&str, u64, u64)] = &[
            ("catchup_max_lookback_secs", 60, 604_800),
            ("catchup_overlap_secs", 0, 3_600),
            ("reconnect_max_backoff_secs", 1, 600),
            ("catchup_interval_secs", 60, 86_400),
        ];
        for (name, min, max) in ranges {
            for value in [*min, *max] {
                let mut websocket = EvolutionWebsocketConfig::default();
                if *name == "catchup_max_lookback_secs" {
                    websocket.catchup_overlap_secs = 0;
                }
                set_websocket_field(&mut websocket, name, value);
                assert_eq!(
                    evolution_with_websocket(websocket).validate(),
                    Ok(()),
                    "{name}={value} at the edge"
                );
            }
            let mut outside = vec![max + 1];
            if let Some(below) = min.checked_sub(1) {
                outside.push(below);
            }
            for value in outside {
                let mut websocket = EvolutionWebsocketConfig::default();
                set_websocket_field(&mut websocket, name, value);
                let expected = format!("evolution.websocket.{name}");
                match evolution_with_websocket(websocket).validate() {
                    Err(DomainError::Validation { field, .. }) => {
                        assert_eq!(field, expected, "{name}={value} outside");
                    }
                    other => {
                        panic!("expected a validation error for {name}={value}, got {other:?}")
                    }
                }
            }
        }
    }

    #[test]
    fn evolution_websocket_overlap_must_stay_below_the_lookback() {
        for (lookback, overlap) in [(120_u64, 120_u64), (60, 120), (3_600, 3_600)] {
            let websocket = EvolutionWebsocketConfig {
                catchup_max_lookback_secs: lookback,
                catchup_overlap_secs: overlap,
                ..EvolutionWebsocketConfig::default()
            };
            match evolution_with_websocket(websocket).validate() {
                Err(DomainError::Validation { field, .. }) => {
                    assert_eq!(field, "evolution.websocket.catchup_overlap_secs");
                }
                other => panic!("expected overlap refusal, got {other:?}"),
            }
        }
        let websocket = EvolutionWebsocketConfig {
            catchup_max_lookback_secs: 121,
            catchup_overlap_secs: 120,
            ..EvolutionWebsocketConfig::default()
        };
        assert_eq!(evolution_with_websocket(websocket).validate(), Ok(()));
    }

    #[test]
    fn evolution_webhook_url_is_still_validated_in_websocket_mode() {
        let mut cfg = evolution_with_websocket(EvolutionWebsocketConfig::default());
        cfg.evolution.as_mut().expect("evolution").webhook_base_url = Some("not a url".to_owned());
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "evolution.webhook_base_url");
            }
            other => panic!("expected webhook url refusal, got {other:?}"),
        }
        let mut cfg = evolution_with_websocket(EvolutionWebsocketConfig::default());
        cfg.evolution.as_mut().expect("evolution").webhook_base_url =
            Some("http://127.0.0.1:7480".to_owned());
        assert_eq!(cfg.validate(), Ok(()));
        assert!(cfg.evolution.expect("evolution").webhook_ignored());
    }

    #[test]
    fn auto_close_defaults_are_disabled_with_the_documented_values() {
        let config = AutoCloseConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.interval_minutes, 20);
        assert_eq!(config.inactivity_minutes, 60);
        assert_eq!(config.max_per_cycle, 500);
        assert_eq!(config.channels, ["whatsapp"]);
        assert_eq!(HarnessConfig::default().auto_close, config);
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn auto_close_partial_table_keeps_the_other_defaults() {
        let config: AutoCloseConfig = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "interval_minutes": 45
        }))
        .expect("partial auto_close table");
        assert!(config.enabled);
        assert_eq!(config.interval_minutes, 45);
        assert_eq!(config.inactivity_minutes, 60);
        assert_eq!(config.max_per_cycle, 500);
        assert_eq!(config.channels, ["whatsapp"]);
    }

    #[test]
    fn auto_close_zero_values_are_refused_naming_the_field() {
        for field in [
            "auto_close.interval_minutes",
            "auto_close.inactivity_minutes",
            "auto_close.max_per_cycle",
        ] {
            let mut cfg = HarnessConfig::default();
            match field {
                "auto_close.interval_minutes" => cfg.auto_close.interval_minutes = 0,
                "auto_close.inactivity_minutes" => cfg.auto_close.inactivity_minutes = 0,
                _ => cfg.auto_close.max_per_cycle = 0,
            }
            match cfg.validate() {
                Err(DomainError::Validation {
                    field: named,
                    reason,
                }) => {
                    assert_eq!(named, field);
                    assert!(reason.contains("1 to"), "{field}: {reason}");
                }
                other => panic!("expected a validation error for {field}, got {other:?}"),
            }
        }
    }

    #[test]
    fn auto_close_out_of_range_values_are_refused_naming_the_field() {
        let mut cfg = HarnessConfig::default();
        cfg.auto_close.interval_minutes = 1441;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "auto_close.interval_minutes")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        let mut cfg = HarnessConfig::default();
        cfg.auto_close.inactivity_minutes = 43_201;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "auto_close.inactivity_minutes")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        let mut cfg = HarnessConfig::default();
        cfg.auto_close.max_per_cycle = 10_001;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "auto_close.max_per_cycle")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        let mut cfg = HarnessConfig::default();
        cfg.auto_close.interval_minutes = 1440;
        cfg.auto_close.inactivity_minutes = 43_200;
        cfg.auto_close.max_per_cycle = 10_000;
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auto_close_channels_must_be_non_empty_lowercase_unique_and_not_excluded() {
        let refused: Vec<Vec<String>> = vec![
            Vec::new(),
            vec!["WhatsApp".to_owned()],
            vec!["whatsapp".to_owned(), "whatsapp".to_owned()],
        ];
        for channels in refused {
            let mut cfg = HarnessConfig::default();
            cfg.auto_close.channels = channels;
            match cfg.validate() {
                Err(DomainError::Validation { field, .. }) => {
                    assert_eq!(field, "auto_close.channels")
                }
                other => panic!("expected a validation error, got {other:?}"),
            }
        }
        for excluded in AUTO_CLOSE_EXCLUDED_CHANNELS {
            let mut cfg = HarnessConfig::default();
            cfg.auto_close.channels = vec![excluded.to_owned()];
            match cfg.validate() {
                Err(DomainError::Validation { field, .. }) => {
                    assert_eq!(field, "auto_close.channels")
                }
                other => panic!("expected a validation error for {excluded}, got {other:?}"),
            }
        }
    }

    #[test]
    fn auto_close_unknown_key_is_refused() {
        let result = serde_json::from_value::<AutoCloseConfig>(serde_json::json!({
            "interval": 5
        }));
        assert!(result.is_err(), "an unknown auto_close key must be refused");
    }

    #[test]
    fn inbound_quiet_defaults_to_zero_and_accepts_the_range() {
        let turn: TurnConfig = serde_json::from_value(serde_json::json!({
            "dispatch_interval_ms": 1000
        }))
        .expect("turn without the quiet key");
        assert_eq!(turn.inbound_quiet_ms, 0);
        for value in [0, 1, 2_500, INBOUND_QUIET_MAX_MS] {
            let mut cfg = HarnessConfig::default();
            cfg.turn.inbound_quiet_ms = value;
            assert_eq!(cfg.validate(), Ok(()), "inbound_quiet_ms = {value}");
        }
    }

    #[test]
    fn inbound_quiet_above_the_range_is_a_named_validation_error() {
        let mut cfg = HarnessConfig::default();
        cfg.turn.inbound_quiet_ms = INBOUND_QUIET_MAX_MS + 1;
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "turn.inbound_quiet_ms");
                assert!(reason.contains("10000"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn http_tool_is_not_terminal_by_default() {
        let base = serde_json::json!({
            "url": "https://store.internal/orders",
            "method": "POST",
            "authorization_env": "POPH_HTTP_TOOL_STORE",
            "description": "Look up one order.",
            "parameters": {"type": "object"},
            "response_fields": {"status": "/status"}
        });
        let definition: HttpToolConfig =
            serde_json::from_value(base.clone()).expect("definition without terminal");
        assert!(!definition.terminal);
        let mut terminal = base;
        terminal["terminal"] = serde_json::Value::Bool(true);
        let definition: HttpToolConfig =
            serde_json::from_value(terminal).expect("definition with terminal");
        assert!(definition.terminal);
    }

    fn http_effect_config(kind: &str, definition: HttpEffectConfig) -> HarnessConfig {
        let org: OrgId = "0199a11d-2000-7000-8000-000000000001".parse().expect("org");
        let mut kinds = BTreeMap::new();
        kinds.insert(kind.to_owned(), definition);
        let mut cfg = HarnessConfig::default();
        cfg.http_effects.insert(org, kinds);
        cfg
    }

    fn valid_http_effect() -> HttpEffectConfig {
        HttpEffectConfig {
            url: "https://pop-api-cases.internal/internal/v1/cases/calendar-effects".to_owned(),
            authorization_env: "POPH_HTTP_EFFECT_CALENDAR_AUTHORIZATION".to_owned(),
            timeout_ms: 5_000,
        }
    }

    #[test]
    fn http_effects_accept_calendar_and_parked_schedule_kinds() {
        let cfg = http_effect_config("sync_calendar", valid_http_effect());
        assert_eq!(cfg.validate(), Ok(()));
        let cfg = http_effect_config("schedule_transition", valid_http_effect());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn http_effects_refuse_kinds_without_http_delivery() {
        let cfg = http_effect_config("notify_whatsapp", valid_http_effect());
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => assert_eq!(field, "http_effects"),
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn http_effects_name_the_bad_timeout_and_credential_variable() {
        let mut definition = valid_http_effect();
        definition.timeout_ms = 0;
        let cfg = http_effect_config("sync_calendar", definition);
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "http_effects.timeout_ms")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }

        let mut definition = valid_http_effect();
        definition.authorization_env = "POPH_HTTP_TOOL_CALENDAR".to_owned();
        let cfg = http_effect_config("sync_calendar", definition);
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "http_effects.authorization_env")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn http_effects_url_must_be_http_or_https() {
        let mut definition = valid_http_effect();
        definition.url = "pop-api-cases.internal/calendar".to_owned();
        let cfg = http_effect_config("sync_calendar", definition);
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "http_effects.url")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn model_failure_out_of_range_names_the_field() {
        let mut cfg = HarnessConfig::default();
        cfg.turn.model_failure_attempts = 0;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "turn.model_failure_attempts")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
        let mut cfg = HarnessConfig::default();
        cfg.turn.model_failure_delay_ms = 999;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "turn.model_failure_delay_ms")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn out_of_range_port_names_the_field() {
        let mut cfg = HarnessConfig::default();
        cfg.server.port = 80;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => assert_eq!(field, "server.port"),
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn per_org_turns_cannot_exceed_total() {
        let mut cfg = HarnessConfig::default();
        cfg.limits.concurrent_turns = 10;
        cfg.limits.concurrent_turns_per_org = 11;
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "limits.simultaneous_turns_per_org")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn url_without_http_scheme_is_rejected() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.url_base = "example.test/v1".to_owned();
        cfg.llm.model = "example-model".to_owned();
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => assert_eq!(field, "llm.url_base"),
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn default_llm_is_unconfigured_and_valid() {
        let cfg = HarnessConfig::default();
        assert_eq!(cfg.llm.provider, "openai_compativel");
        assert_eq!(cfg.llm.api_key_env, "LLM_API_KEY");
        assert_eq!(cfg.llm.url_base, "");
        assert_eq!(cfg.llm.model, "");
        assert!(!cfg.llm.endpoint_configured());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn one_of_url_base_and_model_empty_is_rejected_naming_both() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.url_base = "https://api.example.test/v1".to_owned();
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "llm.model");
                assert!(reason.contains("url_base"), "{reason}");
                assert!(reason.contains("model"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }

        let mut cfg = HarnessConfig::default();
        cfg.llm.model = "example-model".to_owned();
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "llm.url_base");
                assert!(reason.contains("url_base"), "{reason}");
                assert!(reason.contains("model"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn configured_provider_validates_and_reports_endpoint_configured() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.url_base = "https://api.example.test/v1".to_owned();
        cfg.llm.model = "example-model".to_owned();
        cfg.validate().expect("valid configuration");
        assert!(cfg.llm.endpoint_configured());
    }

    #[test]
    fn compatible_provider_with_own_key_and_no_refusal_validates() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.provider = "openai_compativel".to_owned();
        cfg.llm.api_key_env = "MY_LLM_KEY".to_owned();
        cfg.llm.refuse_model_turn = false;
        cfg.validate().expect("valid configuration");
        assert_eq!(cfg.llm.api_key_env, "MY_LLM_KEY");
        assert!(!cfg.llm.refuse_model_turn);
    }

    #[test]
    fn empty_or_unknown_provider_rejected_with_clear_message() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.provider = String::new();
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "llm.provider");
                assert!(reason.contains("empty"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }

        cfg.llm.provider = "openai".to_owned();
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "llm.provider");
                assert!(reason.contains("openai_compativel"), "{reason}");
                assert!(reason.contains("antigravity2api"), "{reason}");
                assert!(reason.contains("legacy name"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn named_provider_inherits_from_llm_block() {
        let mut cfg = HarnessConfig::default();
        cfg.llm.url_base = "https://llm.example.test/v1".to_owned();
        cfg.llm.model = "default-model".to_owned();
        cfg.llm.concurrent_calls = 32;
        cfg.providers.insert(
            "openai-forte".to_owned(),
            ProviderConfig {
                url_base: Some("https://api.exemplo.com/v1".to_owned()),
                api_key_env: Some("STRONG_KEY".to_owned()),
                concurrent_calls: Some(4),
                ..ProviderConfig::default()
            },
        );
        cfg.validate().expect("valid configuration");
        let effective = cfg
            .effective_provider("openai-forte")
            .expect("provedor existe");
        assert_eq!(effective.url_base, "https://api.exemplo.com/v1");
        assert_eq!(effective.api_key_env, "STRONG_KEY");
        assert_eq!(effective.model, "default-model");
        assert_eq!(effective.concurrent_calls, 4);
        assert_eq!(effective.provider, cfg.llm.provider);
        assert_eq!(effective.timeout_seconds, cfg.llm.timeout_seconds);
    }

    #[test]
    fn reserved_empty_or_odd_provider_name_is_rejected() {
        for name in [
            "openai_compativel",
            "antigravity2api",
            "",
            "With Space",
            "Uppercase",
        ] {
            let mut cfg = HarnessConfig::default();
            cfg.providers
                .insert(name.to_owned(), ProviderConfig::default());
            match cfg.validate() {
                Err(DomainError::Validation { field, reason }) => {
                    assert_eq!(field, "providers", "nome `{name}`");
                    assert!(
                        reason.contains(name)
                            || reason.contains("empty")
                            || reason.contains("invalid"),
                        "{reason}"
                    );
                }
                other => panic!("expected a validation error for `{name}`, got {other:?}"),
            }
        }
    }

    #[test]
    fn provider_without_model_is_clear_error_when_llm_is_unconfigured() {
        let mut cfg = HarnessConfig::default();
        cfg.providers.insert(
            "no-model".to_owned(),
            ProviderConfig {
                url_base: Some("https://api.example.test/v1".to_owned()),
                ..ProviderConfig::default()
            },
        );
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "providers");
                assert!(reason.contains("model"), "{reason}");
                assert!(reason.contains("no-model"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn provider_with_own_endpoint_validates_with_unconfigured_llm() {
        let mut cfg = HarnessConfig::default();
        cfg.providers.insert(
            "strong".to_owned(),
            ProviderConfig {
                url_base: Some("https://api.example.test/v1".to_owned()),
                api_key_env: Some("STRONG_KEY".to_owned()),
                model: Some("strong-model".to_owned()),
                ..ProviderConfig::default()
            },
        );
        cfg.validate().expect("valid configuration");
        let effective = cfg.effective_provider("strong").expect("provider exists");
        assert_eq!(effective.url_base, "https://api.example.test/v1");
        assert_eq!(effective.api_key_env, "STRONG_KEY");
        assert_eq!(effective.model, "strong-model");
        assert_eq!(effective.provider, "openai_compativel");
    }

    #[test]
    fn provider_without_url_or_key_is_clear_error() {
        let mut cfg = HarnessConfig::default();
        cfg.providers.insert(
            "no-address".to_owned(),
            ProviderConfig {
                url_base: Some(String::new()),
                ..ProviderConfig::default()
            },
        );
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "providers");
                assert!(reason.contains("url_base"), "{reason}");
                assert!(reason.contains("no-address"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }

        let mut cfg = HarnessConfig::default();
        cfg.providers.insert(
            "no-key".to_owned(),
            ProviderConfig {
                url_base: Some("https://api.exemplo.com/v1".to_owned()),
                api_key_env: Some(String::new()),
                ..ProviderConfig::default()
            },
        );
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "providers");
                assert!(reason.contains("key_env"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn agent_provider_choice_accepts_empty_protocol_and_declared() {
        let mut cfg = HarnessConfig::default();
        cfg.providers.insert(
            "openai-forte".to_owned(),
            ProviderConfig {
                url_base: Some("https://api.exemplo.com/v1".to_owned()),
                ..ProviderConfig::default()
            },
        );
        for choice in ["", "openai_compativel", "antigravity2api", "openai-forte"] {
            cfg.validate_provider_choice(choice)
                .unwrap_or_else(|error| panic!("`{choice}` deveria valer: {error}"));
        }
        let error = cfg
            .validate_provider_choice("missing")
            .expect_err("recusa nome desconhecido")
            .to_string();
        assert!(error.contains("missing"), "{error}");
        assert!(error.contains("openai-forte"), "{error}");
    }

    #[test]
    fn empty_or_spaced_api_key_env_is_rejected() {
        for name in ["", "MY KEY", "1_KEY"] {
            let mut cfg = HarnessConfig::default();
            cfg.llm.api_key_env = name.to_owned();
            match cfg.validate() {
                Err(DomainError::Validation { field, .. }) => assert_eq!(field, "llm.key_env"),
                other => panic!("expected a validation error for `{name}`, got {other:?}"),
            }
        }
    }

    #[test]
    fn derived_paths_stay_in_data_dir() {
        let cfg = HarnessConfig::default();
        assert_eq!(cfg.harness_db(), PathBuf::from("data/harness.db"));
        assert_eq!(cfg.rag_db(), PathBuf::from("data/rag.db"));
        assert_eq!(cfg.blobs(), PathBuf::from("data/blobs"));
        assert_eq!(cfg.models(), PathBuf::from("data/models"));
    }

    #[test]
    fn given_path_wins_over_derived() {
        let mut cfg = HarnessConfig::default();
        cfg.data.rag_db = Some(PathBuf::from("/var/poph/rag.sqlite"));
        assert_eq!(cfg.rag_db(), PathBuf::from("/var/poph/rag.sqlite"));
    }

    #[test]
    fn global_token_without_argon2_hash_is_rejected() {
        let mut cfg = HarnessConfig::default();
        cfg.admin.global_tokens.push(GlobalTokenConfig {
            label: "console".to_owned(),
            hash: "plain-text".to_owned(),
        });
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "admin.global_tokens[].hash");
                assert!(reason.contains("argon2"), "motivo: {reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn global_token_with_hash_and_label_passes() {
        let mut cfg = HarnessConfig::default();
        cfg.admin.global_tokens.push(GlobalTokenConfig {
            label: "console".to_owned(),
            hash: "$argon2id$v=19$m=19456,t=2,p=1$c2Fs$aGFzaA".to_owned(),
        });
        assert_eq!(cfg.validate(), Ok(()));
    }

    fn valid_external_auth() -> AuthConfig {
        AuthConfig {
            mode: AuthMode::External,
            pop_auth: false,
            external: ExternalAuthConfig {
                issuer: "https://auth.example.com".to_owned(),
                audience: "pop-harness".to_owned(),
                jwks_url: Some("https://auth.example.com/.well-known/jwks.json".to_owned()),
                platform_scopes: ["poph:platform".to_owned()].into_iter().collect(),
                levels: [
                    ("viewer".to_owned(), AuthLevel::Read),
                    ("operator".to_owned(), AuthLevel::Write),
                    ("admin".to_owned(), AuthLevel::Admin),
                ]
                .into_iter()
                .collect(),
                ..ExternalAuthConfig::default()
            },
        }
    }

    #[test]
    fn mcp_config_validation_refuses_bad_values() {
        let mut mcp = McpConfig::default();
        assert!(mcp.validate().is_ok());
        mcp.public_base_url = "https://mcp.example.test/base/".to_owned();
        assert!(mcp.validate().is_ok());
        mcp.public_base_url = "ftp://mcp.example.test".to_owned();
        assert!(matches!(
            mcp.validate(),
            Err(DomainError::Validation { field, .. }) if field == "mcp.public_base_url"
        ));
        mcp.public_base_url = "https://user:pass@mcp.example.test".to_owned();
        assert!(mcp.validate().is_err());
        let mut mcp = McpConfig {
            allowed_origins: vec!["https://app.example.test".to_owned()],
            ..McpConfig::default()
        };
        assert!(mcp.validate().is_ok());
        mcp.allowed_origins = vec!["https://app.example.test/path".to_owned()];
        assert!(matches!(
            mcp.validate(),
            Err(DomainError::Validation { field, .. }) if field == "mcp.allowed_origins"
        ));
        let mcp = McpConfig {
            rate_limit_per_minute: 0,
            ..McpConfig::default()
        };
        assert!(matches!(
            mcp.validate(),
            Err(DomainError::Validation { field, .. }) if field == "mcp.rate_limit_per_minute"
        ));
        let mcp = McpConfig {
            max_result_chars: 10,
            ..McpConfig::default()
        };
        assert!(matches!(
            mcp.validate(),
            Err(DomainError::Validation { field, .. }) if field == "mcp.max_result_chars"
        ));
    }

    #[test]
    fn documents_defaults_have_no_public_base_and_seven_day_links() {
        let documents = DocumentsConfig::default();
        assert!(documents.public_base_url.is_empty());
        assert_eq!(documents.link_ttl_days, 7);
        assert_eq!(documents.public_base(), None);
        assert_eq!(documents.link_ttl_ms(), 7 * 24 * 60 * 60 * 1000);
        assert_eq!(documents.validate(), Ok(()));
        assert_eq!(HarnessConfig::default().documents, documents);
    }

    #[test]
    fn documents_partial_table_keeps_the_other_defaults() {
        let config: DocumentsConfig = serde_json::from_value(serde_json::json!({
            "link_ttl_days": 3
        }))
        .expect("partial documents table");
        assert!(config.public_base_url.is_empty());
        assert_eq!(config.link_ttl_days, 3);
        let config: DocumentsConfig = serde_json::from_value(serde_json::json!({
            "public_base_url": "https://app.example.test"
        }))
        .expect("documents table with only the base");
        assert_eq!(config.public_base_url, "https://app.example.test");
        assert_eq!(config.link_ttl_days, 7);
        assert_eq!(config.public_base(), Some("https://app.example.test"));
    }

    #[test]
    fn documents_base_url_is_normalized_and_invalid_values_are_refused() {
        let mut config = DocumentsConfig::default();
        for base in [
            "http://127.0.0.1:18491",
            "https://app.example.test",
            "https://app.example.test/app/",
        ] {
            config.public_base_url = base.to_owned();
            assert_eq!(config.validate(), Ok(()), "{base}");
        }
        config.public_base_url = "https://app.example.test/app/".to_owned();
        assert_eq!(config.public_base(), Some("https://app.example.test/app"));
        for base in [
            "ftp://app.example.test",
            "https://user:pass@app.example.test",
            "app.example.test",
            "https://app.example.test?x=1",
            "https://app.example.test#frag",
            " https://app.example.test",
        ] {
            config.public_base_url = base.to_owned();
            assert!(
                matches!(
                    config.validate(),
                    Err(DomainError::Validation { field, .. }) if field == "documents.public_base_url"
                ),
                "{base}: {:?}",
                config.validate()
            );
        }
    }

    #[test]
    fn documents_link_ttl_accepts_one_to_thirty_days_only() {
        for days in [1, 7, 30] {
            let mut cfg = HarnessConfig::default();
            cfg.documents.link_ttl_days = days;
            assert_eq!(cfg.validate(), Ok(()), "{days}");
        }
        for days in [0, 31, u32::MAX] {
            let mut cfg = HarnessConfig::default();
            cfg.documents.link_ttl_days = days;
            match cfg.validate() {
                Err(DomainError::Validation { field, reason }) => {
                    assert_eq!(field, "documents.link_ttl_days");
                    assert!(reason.contains("1 and 30"), "{reason}");
                }
                other => panic!("expected a validation error for {days}, got {other:?}"),
            }
        }
    }

    #[test]
    fn documents_unknown_key_and_old_config_without_section_are_handled() {
        let unknown = serde_json::from_value::<DocumentsConfig>(serde_json::json!({
            "public_base": "https://app.example.test"
        }));
        assert!(unknown.is_err(), "an unknown documents key must be refused");
        let whole = serde_json::from_value::<serde_json::Value>(serde_json::json!({}));
        assert!(whole.is_ok());
        let config: HarnessConfig =
            serde_json::from_value(serde_json::json!({})).expect("config without documents");
        assert_eq!(config.documents, DocumentsConfig::default());
        assert_eq!(config.validate(), Ok(()));
    }

    fn external_config() -> HarnessConfig {
        HarnessConfig {
            auth: valid_external_auth(),
            ..HarnessConfig::default()
        }
    }

    fn argon2_global_token() -> GlobalTokenConfig {
        GlobalTokenConfig {
            label: "console".to_owned(),
            hash: "$argon2id$v=19$m=19456,t=2,p=1$c2Fs$aGFzaA".to_owned(),
        }
    }

    #[test]
    fn auth_defaults_to_token_mode() {
        let cfg = HarnessConfig::default();
        assert_eq!(cfg.auth.mode, AuthMode::Token);
        assert_eq!(cfg.auth.external.name_claim, "name");
        assert!(cfg.auth.is_default());
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(!json.contains("\"auth\""), "json: {json}");
    }

    #[test]
    fn auth_token_mode_ignores_external_section() {
        let mut cfg = HarnessConfig::default();
        cfg.auth.external.issuer = "not-a-url".to_owned();
        cfg.admin.global_tokens.push(argon2_global_token());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_external_accepts_a_valid_section_without_global_tokens() {
        let cfg = external_config();
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_external_refuses_global_tokens_and_names_the_conflict() {
        let mut cfg = external_config();
        cfg.admin.global_tokens.push(argon2_global_token());
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => {
                assert_eq!(field, "auth.mode");
                assert!(reason.contains("external"), "{reason}");
                assert!(reason.contains("global_tokens"), "{reason}");
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn auth_token_and_external_accepts_global_tokens() {
        let mut cfg = external_config();
        cfg.auth.mode = AuthMode::TokenAndExternal;
        cfg.admin.global_tokens.push(argon2_global_token());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_external_reads_every_published_key() {
        let cfg: HarnessConfig = serde_json::from_str(
            r#"{
                "auth": {
                    "mode": "external",
                    "external": {
                        "issuer": "https://auth.example.com",
                        "audience": "pop-harness",
                        "jwks_file": "/etc/poph/jwks.json",
                        "org_claim": "org_id",
                        "roles_claim": "roles",
                        "scope_claim": "scope",
                        "name_claim": "display_name",
                        "platform_scopes": ["poph:platform"],
                        "clock_skew_seconds": 30,
                        "levels": {
                            "viewer": "read",
                            "operator": "write",
                            "manager": "write",
                            "admin": "admin",
                            "owner": "admin",
                            "service": "write"
                        }
                    }
                }
            }"#,
        )
        .expect("auth configuration");
        assert_eq!(cfg.auth.mode, AuthMode::External);
        assert!(cfg.auth.mode.uses_external());
        assert!(!cfg.auth.mode.uses_tokens());
        assert_eq!(cfg.auth.external.issuer, "https://auth.example.com");
        assert_eq!(cfg.auth.external.audience, "pop-harness");
        assert_eq!(cfg.auth.external.jwks_url, None);
        assert_eq!(
            cfg.auth.external.jwks_file,
            Some(PathBuf::from("/etc/poph/jwks.json"))
        );
        assert_eq!(cfg.auth.external.org_claim, "org_id");
        assert_eq!(cfg.auth.external.roles_claim, "roles");
        assert_eq!(cfg.auth.external.scope_claim, "scope");
        assert_eq!(cfg.auth.external.name_claim, "display_name");
        assert_eq!(
            cfg.auth.external.platform_scopes,
            ["poph:platform".to_owned()].into_iter().collect()
        );
        assert_eq!(cfg.auth.external.clock_skew_seconds, 30);
        assert_eq!(
            cfg.auth.external.levels.get("owner"),
            Some(&AuthLevel::Admin)
        );
        assert_eq!(cfg.auth.external.levels.len(), 6);
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_external_requires_issuer_audience_and_one_jwks_source() {
        let mut cfg = external_config();
        cfg.auth.external.issuer = String::new();
        assert_auth_field(cfg, "auth.external.issuer");

        let mut cfg = external_config();
        cfg.auth.external.audience = String::new();
        assert_auth_field(cfg, "auth.external.audience");

        let mut cfg = external_config();
        cfg.auth.external.jwks_url = None;
        assert_auth_field(cfg, "auth.external.jwks_url");

        let mut cfg = external_config();
        cfg.auth.external.clock_skew_seconds = 301;
        assert_auth_field(cfg, "auth.external.clock_skew_seconds");

        let mut cfg = external_config();
        cfg.auth.external.org_claim = String::new();
        assert_auth_field(cfg, "auth.external.org_claim");
    }

    #[test]
    fn auth_external_name_claim_is_optional_and_rejects_an_invalid_name() {
        let mut cfg = external_config();
        cfg.auth.external.name_claim = String::new();
        assert_eq!(cfg.validate(), Ok(()));

        let mut cfg = external_config();
        cfg.auth.external.name_claim = "name claim".to_owned();
        assert_auth_field(cfg, "auth.external.name_claim");
    }

    fn assert_auth_field(cfg: HarnessConfig, field: &str) {
        match cfg.validate() {
            Err(DomainError::Validation { field: got, .. }) => assert_eq!(got, field),
            other => panic!("expected a validation error for {field}, got {other:?}"),
        }
    }

    #[test]
    fn auth_external_refuses_two_jwks_sources() {
        let mut cfg = external_config();
        cfg.auth.external.jwks_file = Some(PathBuf::from("/etc/poph/jwks.json"));
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => {
                assert_eq!(field, "auth.external.jwks_url")
            }
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn auth_pop_auth_is_off_by_default() {
        let cfg = HarnessConfig::default();
        assert!(!cfg.auth.pop_auth);
        assert!(cfg.auth.is_default());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_pop_auth_is_accepted_by_the_modes_that_take_the_external_identity() {
        let mut cfg = external_config();
        cfg.auth.pop_auth = true;
        assert_eq!(cfg.validate(), Ok(()));

        let mut cfg = external_config();
        cfg.auth.mode = AuthMode::TokenAndExternal;
        cfg.auth.pop_auth = true;
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn auth_pop_auth_needs_a_mode_that_takes_the_external_identity() {
        let mut cfg = HarnessConfig::default();
        cfg.auth.pop_auth = true;
        assert_auth_field(cfg, "auth.pop_auth");
    }

    #[test]
    fn auth_pop_auth_reads_the_published_key() {
        let cfg: HarnessConfig = serde_json::from_str(
            r#"{
                "auth": {
                    "mode": "external",
                    "pop_auth": true,
                    "external": {
                        "issuer": "https://auth.example.com",
                        "audience": "pop-harness",
                        "jwks_url": "https://auth.example.com/.well-known/jwks.json"
                    }
                }
            }"#,
        )
        .expect("auth configuration");
        assert!(cfg.auth.pop_auth);
        assert_eq!(cfg.validate(), Ok(()));
    }

    fn ui_error(cfg: &HarnessConfig) -> (&'static str, String) {
        match cfg.validate() {
            Err(DomainError::Validation { field, reason }) => (field, reason),
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    const FULL_UI: &str = r##"{
        "ui": {
            "product_name": "POP Atende",
            "logo_url": "https://cdn.example.com/logo.svg",
            "login_url": "https://auth.example.com/login",
            "return_param": "return_to",
            "token_param": "access_token",
            "help": {
                "text": "Talk to our support team",
                "url": "https://help.example.com"
            },
            "theme": {
                "bg": "#151719",
                "accent": "#0af",
                "accent-hover": "#00AAFFCC"
            },
            "links": [
                { "label": "Docs", "url": "https://docs.example.com" },
                { "label": "Plain text", "url": "" }
            ],
            "pop_flow": true
        }
    }"##;

    #[test]
    fn default_ui_is_not_serialized() {
        let cfg = HarnessConfig::default();
        assert!(cfg.ui.is_default());
        assert_eq!(cfg.ui.product_name, "POP Harness");
        assert_eq!(cfg.ui.logo_url, "");
        assert_eq!(cfg.ui.login_url, "");
        assert_eq!(cfg.ui.return_param, "return_to");
        assert_eq!(cfg.ui.token_param, "token");
        assert_eq!(cfg.ui.help, UiHelpConfig::default());
        assert!(cfg.ui.theme.is_empty());
        assert!(cfg.ui.links.is_empty());
        assert!(!cfg.ui.pop_flow);
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(!json.contains("\"ui\":"), "json: {json}");
    }

    #[test]
    fn full_ui_table_deserializes_validates_and_round_trips() {
        let cfg: HarnessConfig = serde_json::from_str(FULL_UI).expect("ui configuration");
        assert_eq!(cfg.ui.product_name, "POP Atende");
        assert_eq!(cfg.ui.logo_url, "https://cdn.example.com/logo.svg");
        assert_eq!(cfg.ui.login_url, "https://auth.example.com/login");
        assert_eq!(cfg.ui.return_param, "return_to");
        assert_eq!(cfg.ui.token_param, "access_token");
        assert_eq!(cfg.ui.help.text, "Talk to our support team");
        assert_eq!(cfg.ui.help.url, "https://help.example.com");
        assert_eq!(cfg.ui.theme.len(), 3);
        assert_eq!(cfg.ui.theme.get("accent"), Some(&"#0af".to_owned()));
        assert_eq!(cfg.ui.links.len(), 2);
        assert_eq!(cfg.ui.links[0].label, "Docs");
        assert!(cfg.ui.pop_flow);
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(json.contains("\"ui\":"), "json: {json}");
        let back: HarnessConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, cfg);
    }

    #[test]
    fn partial_ui_table_fills_the_defaults() {
        let cfg: HarnessConfig =
            serde_json::from_str(r#"{"ui": {"product_name": "Console"}}"#).expect("ui");
        assert_eq!(cfg.ui.product_name, "Console");
        assert_eq!(cfg.ui.return_param, "return_to");
        assert_eq!(cfg.ui.token_param, "token");
        assert_eq!(cfg.ui.help, UiHelpConfig::default());
        assert!(!cfg.ui.pop_flow);
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_pop_flow_is_off_by_default_and_reads_the_published_key() {
        let cfg: HarnessConfig = serde_json::from_str(r#"{"ui": {"pop_flow": true}}"#).expect("ui");
        assert!(cfg.ui.pop_flow);
        assert_eq!(cfg.validate(), Ok(()));

        let cfg: HarnessConfig =
            serde_json::from_str(r#"{"ui": {"pop_flow": false}}"#).expect("ui");
        assert!(!cfg.ui.pop_flow);
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_pop_flow_overrides_are_absent_by_default() {
        let cfg = HarnessConfig::default();
        assert_eq!(cfg.ui.pop_flow_section, None);
        assert_eq!(cfg.ui.pop_flow_label, None);
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg.ui).expect("serialize");
        assert!(!json.contains("pop_flow_section"), "json: {json}");
        assert!(!json.contains("pop_flow_label"), "json: {json}");
    }

    #[test]
    fn ui_pop_flow_overrides_accept_the_management_section_and_a_label_map() {
        let cfg: HarnessConfig = serde_json::from_str(
            r#"{"ui": {"pop_flow": true, "pop_flow_section": "management", "pop_flow_label": {"en-US": "Example Flows", "pt-BR": "Exemplo"}}}"#,
        )
        .expect("ui");
        assert_eq!(cfg.ui.pop_flow_section, Some("management".to_owned()));
        assert_eq!(
            cfg.ui
                .pop_flow_label
                .as_ref()
                .and_then(|label| label.get("en-US")),
            Some(&"Example Flows".to_owned())
        );
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(
            json.contains("\"pop_flow_section\":\"management\""),
            "json: {json}"
        );
        assert!(json.contains("\"pop_flow_label\""), "json: {json}");
        let back: HarnessConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, cfg);
        assert_eq!(back.validate(), Ok(()));
    }

    #[test]
    fn ui_pop_flow_label_accepts_a_single_locale_and_an_empty_map() {
        for label_json in [
            r#"{"pt-BR": "Exemplo"}"#,
            r#"{"en-US": "Example Flows"}"#,
            "{}",
        ] {
            let text = format!(r#"{{"ui": {{"pop_flow_label": {label_json}}}}}"#);
            let cfg: HarnessConfig = serde_json::from_str(&text).expect("ui");
            assert_eq!(cfg.validate(), Ok(()), "{label_json}");
        }
    }

    #[test]
    fn ui_pop_flow_section_rejects_unknown_values() {
        for section in ["", "top", "Management", "departments"] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.pop_flow = true;
            cfg.ui.pop_flow_section = Some(section.to_owned());
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.pop_flow_section", "{section}");
            assert!(reason.contains("section"), "{section}: {reason}");
            assert!(reason.contains("management"), "{section}: {reason}");
        }
    }

    #[test]
    fn ui_pop_flow_label_rejects_bad_entries() {
        let mut cfg = HarnessConfig::default();
        cfg.ui.pop_flow_label = Some(
            [("fr-FR".to_owned(), "Exemple".to_owned())]
                .into_iter()
                .collect(),
        );
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.pop_flow_label");
        assert!(reason.contains("fr-FR"), "{reason}");

        for text in ["", "   "] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.pop_flow_label = Some(
                [("en-US".to_owned(), text.to_owned())]
                    .into_iter()
                    .collect(),
            );
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.pop_flow_label", "{text:?}");
            assert!(reason.contains("en-US"), "{reason}");
        }

        let mut cfg = HarnessConfig::default();
        cfg.ui.pop_flow_label = Some([("en-US".to_owned(), "x".repeat(81))].into_iter().collect());
        assert_eq!(ui_error(&cfg).0, "ui.pop_flow_label");
    }

    #[test]
    fn ui_default_locale_accepts_empty_and_the_two_console_locales() {
        for locale in ["", "pt-BR", "en-US"] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.default_locale = locale.to_owned();
            assert_eq!(cfg.validate(), Ok(()), "{locale}");
        }
        let cfg: HarnessConfig =
            serde_json::from_str(r#"{"ui": {"default_locale": "pt-BR"}}"#).expect("ui");
        assert_eq!(cfg.ui.default_locale, "pt-BR");
        assert_eq!(cfg.validate(), Ok(()));
        let cfg: HarnessConfig = serde_json::from_str(r#"{"ui": {}}"#).expect("ui");
        assert_eq!(cfg.ui.default_locale, "");
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_default_locale_rejects_another_locale() {
        for locale in ["fr-FR", "pt-br", "en", "pt_BR", "pt-PT", " pt-BR"] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.default_locale = locale.to_owned();
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.default_locale", "{locale}");
            assert!(reason.contains("pt-BR"), "{reason}");
            assert!(reason.contains("en-US"), "{reason}");
        }
    }

    #[test]
    fn unknown_ui_key_is_rejected() {
        let error = serde_json::from_str::<HarnessConfig>(r##"{"ui": {"colour": "#ffffff"}}"##)
            .expect_err("unknown key");
        assert!(error.to_string().contains("colour"), "{error}");
        let error = serde_json::from_str::<HarnessConfig>(r#"{"ui": {"help": {"body": "x"}}}"#)
            .expect_err("unknown help key");
        assert!(error.to_string().contains("body"), "{error}");
    }

    fn ui_module(id: &str, route: &str, assets: &str, api: &str) -> UiModuleConfig {
        UiModuleConfig::new(
            id,
            route,
            [
                ("en-US".to_owned(), "Example".to_owned()),
                ("pt-BR".to_owned(), "Exemplo".to_owned()),
            ]
            .into_iter()
            .collect(),
            "grid",
            assets,
            api,
        )
    }

    fn config_with_ui_module(module: UiModuleConfig) -> HarnessConfig {
        let mut cfg = HarnessConfig::default();
        cfg.ui.modules = vec![module];
        cfg
    }

    #[test]
    fn ui_config_without_modules_serializes_as_before() {
        let json = serde_json::to_string(&UiConfig::default()).expect("serialize");
        assert!(!json.contains("modules"), "json: {json}");
        let cfg = HarnessConfig::default();
        let json = serde_json::to_string(&cfg.ui).expect("serialize");
        assert!(!json.contains("modules"), "json: {json}");
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_module_accepts_a_valid_entry_and_round_trips() {
        let module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        let cfg = config_with_ui_module(module.clone());
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        let back: HarnessConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.ui.modules, vec![module]);
        assert_eq!(back.validate(), Ok(()));
    }

    #[test]
    fn ui_module_reads_from_toml_shape_and_defaults_the_credential() {
        let cfg: HarnessConfig = serde_json::from_str(
            r#"{"ui": {"modules": [{"id": "example-module", "route": "example", "label": {"en-US": "Example"}, "icon": "grid", "assets": "/_example-module/", "api": "/v1/example-module/"}]}}"#,
        )
        .expect("ui");
        assert_eq!(cfg.ui.modules[0].credential, "session");
        assert_eq!(cfg.ui.modules[0].section, None);
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_module_accepts_the_management_section_and_round_trips() {
        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module.section = Some("management".to_owned());
        let cfg = config_with_ui_module(module.clone());
        assert_eq!(cfg.validate(), Ok(()));
        let json = serde_json::to_string(&cfg).expect("serialize");
        assert!(json.contains("\"section\":\"management\""), "json: {json}");
        let back: HarnessConfig = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.ui.modules, vec![module]);
        assert_eq!(back.validate(), Ok(()));

        let parsed: HarnessConfig = serde_json::from_str(
            r#"{"ui": {"modules": [{"id": "example-module", "route": "example", "label": {"en-US": "Example"}, "icon": "grid", "assets": "/_example-module/", "api": "/v1/example-module/", "section": "management"}]}}"#,
        )
        .expect("ui");
        assert_eq!(parsed.ui.modules[0].section, Some("management".to_owned()));
        assert_eq!(parsed.validate(), Ok(()));
    }

    #[test]
    fn ui_module_without_a_section_serializes_without_the_field() {
        let module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        let json = serde_json::to_string(&module).expect("serialize");
        assert!(!json.contains("section"), "json: {json}");
    }

    #[test]
    fn ui_module_rejects_an_unknown_section() {
        for section in ["", "top", "Management", "departments"] {
            let mut module = ui_module(
                "example-module",
                "example",
                "/_example-module/",
                "/v1/example-module/",
            );
            module.section = Some(section.to_owned());
            let (field, reason) = ui_error(&config_with_ui_module(module));
            assert_eq!(field, "ui.modules", "{section}");
            assert!(reason.contains("section"), "{section}: {reason}");
            assert!(reason.contains("management"), "{section}: {reason}");
        }
    }

    #[test]
    fn ui_module_rejects_duplicate_id_and_route() {
        let first = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        let mut cfg = config_with_ui_module(first.clone());
        cfg.ui.modules.push(ui_module(
            "example-module",
            "other",
            "/_other/",
            "/v1/other/",
        ));
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("declared twice"), "{reason}");

        let mut cfg = config_with_ui_module(first);
        cfg.ui.modules.push(ui_module(
            "other-module",
            "example",
            "/_other/",
            "/v1/other/",
        ));
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("route"), "{reason}");
        assert!(reason.contains("declared twice"), "{reason}");
    }

    #[test]
    fn ui_module_rejects_a_built_in_route_segment() {
        for route in [
            "inicio",
            "empresa",
            "knowledge",
            "inbox",
            "channels",
            "contacts",
            "ajuda",
            "departamentos",
            "usuarios",
            "structure",
            "equipe",
            "products",
            "operacao",
            "diagnostico",
            "matrix",
            "agents",
        ] {
            let cfg = config_with_ui_module(ui_module(
                "example-module",
                route,
                "/_example-module/",
                "/v1/example-module/",
            ));
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.modules", "{route}");
            assert!(
                reason.contains("built-in Console segment"),
                "{route}: {reason}"
            );
        }
    }

    #[test]
    fn ui_module_rejects_bad_slugs() {
        for id in [
            "",
            "Example",
            "-example",
            "example-",
            "example--module",
            "exa_mple",
            "example.module",
            "1example",
        ] {
            let cfg = config_with_ui_module(ui_module(
                id,
                "example",
                "/_example-module/",
                "/v1/example-module/",
            ));
            assert_eq!(ui_error(&cfg).0, "ui.modules", "id {id}");
        }
        for route in ["", "Example", "a/b", "a b", "-example", "example-"] {
            let cfg = config_with_ui_module(ui_module(
                "example-module",
                route,
                "/_example-module/",
                "/v1/example-module/",
            ));
            assert_eq!(ui_error(&cfg).0, "ui.modules", "route {route}");
        }
    }

    #[test]
    fn ui_module_requires_an_en_us_label() {
        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module.label.remove("en-US");
        let (field, reason) = ui_error(&config_with_ui_module(module));
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("en-US"), "{reason}");

        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module.label.insert("en-US".to_owned(), "  ".to_owned());
        assert_eq!(ui_error(&config_with_ui_module(module)).0, "ui.modules");

        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module
            .label
            .insert("fr-FR".to_owned(), "Exemple".to_owned());
        assert_eq!(ui_error(&config_with_ui_module(module)).0, "ui.modules");
    }

    #[test]
    fn ui_module_rejects_an_unknown_icon_and_credential() {
        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module.icon = "rocket".to_owned();
        let (field, reason) = ui_error(&config_with_ui_module(module));
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("icon"), "{reason}");

        let mut module = ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        );
        module.credential = "token".to_owned();
        let (field, reason) = ui_error(&config_with_ui_module(module));
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("credential"), "{reason}");
        assert!(reason.contains("session"), "{reason}");
    }

    #[test]
    fn ui_module_rejects_overlapping_and_reserved_prefixes() {
        for api in [
            "/v1/orgs/",
            "/v1/auth/",
            "/v1/internal/",
            "/v1/ui/",
            "/v1/pop-flow/",
        ] {
            let cfg = config_with_ui_module(ui_module(
                "example-module",
                "example",
                "/_example-module/",
                api,
            ));
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.modules", "{api}");
            assert!(reason.contains("overlaps"), "{api}: {reason}");
        }
        for assets in [
            "/_pop-flow/",
            "/_Example/",
            "example/",
            "/example/",
            "/_example-module",
            "/_exa_mple/",
        ] {
            let cfg = config_with_ui_module(ui_module(
                "example-module",
                "example",
                assets,
                "/v1/example-module/",
            ));
            assert_eq!(ui_error(&cfg).0, "ui.modules", "assets {assets}");
        }
        for api in [
            "/v1/example-module",
            "/example/",
            "/v2/example-module/",
            "/v1/Example/",
        ] {
            let cfg = config_with_ui_module(ui_module(
                "example-module",
                "example",
                "/_example-module/",
                api,
            ));
            assert_eq!(ui_error(&cfg).0, "ui.modules", "api {api}");
        }

        let mut cfg = config_with_ui_module(ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        ));
        cfg.ui.modules.push(ui_module(
            "other-module",
            "other",
            "/_example-module/",
            "/v1/other/",
        ));
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("overlaps"), "{reason}");

        let mut cfg = config_with_ui_module(ui_module(
            "example-module",
            "example",
            "/_example-module/",
            "/v1/example-module/",
        ));
        cfg.ui.modules.push(ui_module(
            "other-module",
            "other",
            "/_other/",
            "/v1/example-module/",
        ));
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.modules");
        assert!(reason.contains("overlaps"), "{reason}");
    }

    #[test]
    fn ui_product_name_is_required_and_bounded() {
        for name in ["", "   "] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.product_name = name.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.product_name");
        }
        let mut cfg = HarnessConfig::default();
        cfg.ui.product_name = "x".repeat(121);
        assert_eq!(ui_error(&cfg).0, "ui.product_name");
        cfg.ui.product_name = format!("  {}  ", "x".repeat(120));
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_urls_accept_empty_and_absolute_addresses() {
        let mut cfg = HarnessConfig::default();
        cfg.ui.logo_url = "https://cdn.example.com/logo.svg".to_owned();
        cfg.ui.login_url = "http://auth.example.com/login?next=/".to_owned();
        cfg.ui.help.url = "https://help.example.com".to_owned();
        cfg.ui.links = vec![
            UiLinkConfig {
                label: "Docs".to_owned(),
                url: "https://docs.example.com".to_owned(),
            },
            UiLinkConfig {
                label: "Plain".to_owned(),
                url: String::new(),
            },
        ];
        assert_eq!(cfg.validate(), Ok(()));
        cfg.ui.logo_url = String::new();
        cfg.ui.login_url = String::new();
        cfg.ui.help.url = String::new();
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_urls_refuse_relative_or_spaced_addresses() {
        for url in [
            "/logo.svg",
            "cdn.example.com/logo.svg",
            "ftp://cdn.example.com",
            "https://exa mple.com",
            "https://",
            "https:///path",
        ] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.logo_url = url.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.logo_url", "{url}");

            let mut cfg = HarnessConfig::default();
            cfg.ui.login_url = url.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.login_url", "{url}");

            let mut cfg = HarnessConfig::default();
            cfg.ui.help.url = url.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.help.url", "{url}");

            let mut cfg = HarnessConfig::default();
            cfg.ui.links = vec![UiLinkConfig {
                label: "Docs".to_owned(),
                url: url.to_owned(),
            }];
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.links", "{url}");
            assert!(reason.contains("ui.links[0].url"), "{reason}");
        }
    }

    #[test]
    fn ui_help_text_is_bounded() {
        let mut cfg = HarnessConfig::default();
        cfg.ui.help.text = "x".repeat(120);
        assert_eq!(cfg.validate(), Ok(()));
        cfg.ui.help.text = "x".repeat(121);
        assert_eq!(ui_error(&cfg).0, "ui.help.text");
    }

    #[test]
    fn ui_link_labels_are_required_and_bounded() {
        let long = "x".repeat(81);
        for label in ["", "   ", long.as_str()] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.links = vec![UiLinkConfig {
                label: label.to_owned(),
                url: String::new(),
            }];
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.links");
            assert!(reason.contains("ui.links[0].label"), "{reason}");
        }
        let mut cfg = HarnessConfig::default();
        cfg.ui.links = vec![
            UiLinkConfig {
                label: "Docs".to_owned(),
                url: String::new(),
            },
            UiLinkConfig {
                label: String::new(),
                url: String::new(),
            },
        ];
        let (_, reason) = ui_error(&cfg);
        assert!(reason.contains("ui.links[1].label"), "{reason}");
        cfg.ui.links[1].label = format!("  {}  ", "x".repeat(80));
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn ui_theme_accepts_the_allowlisted_keys_and_hex_forms() {
        let mut cfg = HarnessConfig::default();
        cfg.ui.theme = UI_THEME_KEYS
            .iter()
            .map(|key| ((*key).to_owned(), "#0af".to_owned()))
            .collect();
        assert_eq!(cfg.validate(), Ok(()));
        for colour in ["#abc", "#AABBCC", "#aabbccdd", "#00112233"] {
            cfg.ui.theme.insert("bg".to_owned(), colour.to_owned());
            assert_eq!(cfg.validate(), Ok(()), "{colour}");
        }
    }

    #[test]
    fn ui_theme_refuses_unknown_keys_and_bad_colours() {
        let mut cfg = HarnessConfig::default();
        cfg.ui.theme.insert("colour".to_owned(), "#fff".to_owned());
        let (field, reason) = ui_error(&cfg);
        assert_eq!(field, "ui.theme");
        assert!(reason.contains("ui.theme.colour"), "{reason}");

        for colour in ["fff", "#ff", "#ffff", "#fffff", "#ggg", ""] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.theme.insert("accent".to_owned(), colour.to_owned());
            let (field, reason) = ui_error(&cfg);
            assert_eq!(field, "ui.theme", "{colour}");
            assert!(reason.contains("ui.theme.accent"), "{reason}");
        }
    }

    #[test]
    fn ui_return_and_token_params_are_restricted() {
        let long = "x".repeat(41);
        for value in ["", "with space", "a.b", long.as_str()] {
            let mut cfg = HarnessConfig::default();
            cfg.ui.return_param = value.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.return_param", "{value}");

            let mut cfg = HarnessConfig::default();
            cfg.ui.token_param = value.to_owned();
            assert_eq!(ui_error(&cfg).0, "ui.token_param", "{value}");
        }
        let mut cfg = HarnessConfig::default();
        cfg.ui.return_param = "return-to_2".to_owned();
        cfg.ui.token_param = "x".repeat(40);
        assert_eq!(cfg.validate(), Ok(()));
    }
}

#[cfg(test)]
mod gates_tests {
    use super::*;

    #[test]
    fn missing_field_falls_back_to_install_default() {
        let empty: JevGates = serde_json::from_str("{}").expect("desserializa");
        assert_eq!(empty, JevGates::default_value());
        let so_g1: JevGates = serde_json::from_str(r#"{"g1": true}"#).expect("desserializa");
        assert!(so_g1.g1 && so_g1.g3 && so_g1.g5);
        assert!(so_g1.g8);
    }

    #[test]
    fn stored_g2_key_is_ignored() {
        let stored: JevGates =
            serde_json::from_str(r#"{"g1": true, "g2": true}"#).expect("desserializa");
        assert_eq!(
            stored,
            JevGates {
                g1: true,
                ..JevGates::default_value()
            }
        );
        let off: JevGates = serde_json::from_str(r#"{"g2": false}"#).expect("desserializa");
        assert_eq!(off, JevGates::default_value());
        assert!(
            !serde_json::to_string(&off)
                .expect("serializa")
                .contains("\"g2\"")
        );
    }

    #[test]
    fn derived_default_stays_all_off() {
        assert_eq!(
            JevGates::default(),
            JevGates {
                g1: false,
                g3: false,
                g4: false,
                g5: false,
                g6: false,
                g7: false,
                g8: false,
                g9: false,
            }
        );
    }
}

#[cfg(test)]
mod cluster_tests {
    use super::*;

    fn example() -> ClusterConfig {
        ClusterConfig {
            instance_id: "a".to_owned(),
            default_instance: Some("b".to_owned()),
            instances: vec![
                ClusterInstance {
                    id: "b".to_owned(),
                    url: "https://harness-b.example".to_owned(),
                },
                ClusterInstance {
                    id: "a".to_owned(),
                    url: "http://127.0.0.1:7480".to_owned(),
                },
            ],
            orgs: BTreeMap::from([
                ("org_01".to_owned(), "a".to_owned()),
                ("org_02".to_owned(), "b".to_owned()),
            ]),
        }
    }

    #[test]
    fn good_map_is_valid() {
        assert_eq!(example().validate(), Ok(()));
    }

    #[test]
    fn empty_single_instance_is_valid() {
        let empty = ClusterConfig::default();
        assert!(empty.empty());
        assert!(!empty.declares_cluster());
        assert_eq!(empty.validate(), Ok(()));
        assert_eq!(empty.org_instance("org_01"), None);
    }

    #[test]
    fn each_broken_rule_shows_in_problems() {
        let mut without_local = example();
        without_local.instance_id = "  ".to_owned();
        assert!(
            without_local
                .problems()
                .iter()
                .any(|p| p.starts_with("instance_id: required"))
        );

        let mut bad_id = example();
        bad_id.instance_id = "a with space".to_owned();
        assert!(
            bad_id
                .problems()
                .iter()
                .any(|p| p.starts_with("instance_id: use letters"))
        );

        let mut duplicated = example();
        duplicated.instances[1].id = "b".to_owned();
        assert!(
            duplicated
                .problems()
                .iter()
                .any(|p| p.contains("appears twice"))
        );

        let mut bad_url = example();
        bad_url.instances[0].url = "harness-b.example".to_owned();
        assert!(
            bad_url
                .problems()
                .iter()
                .any(|p| p.contains("instances[1].url"))
        );

        let mut local_undeclared = example();
        local_undeclared.instance_id = "c".to_owned();
        assert!(
            local_undeclared
                .problems()
                .iter()
                .any(|p| p.contains("is not declared"))
        );

        let mut default_undeclared = example();
        default_undeclared.default_instance = Some("c".to_owned());
        assert!(
            default_undeclared
                .problems()
                .iter()
                .any(|p| p.starts_with("default_instance"))
        );

        let mut org_undeclared = example();
        org_undeclared
            .orgs
            .insert("org_03".to_owned(), "c".to_owned());
        assert!(
            org_undeclared
                .problems()
                .iter()
                .any(|p| p.starts_with("orgs.org_03"))
        );

        let mut org_with_space = example();
        org_with_space
            .orgs
            .insert("org 04".to_owned(), "a".to_owned());
        assert!(
            org_with_space
                .problems()
                .iter()
                .any(|p| p.contains("cannot have spaces"))
        );

        let mut without_default = example();
        without_default.default_instance = None;
        assert!(
            without_default
                .problems()
                .iter()
                .any(|p| p.starts_with("default_instance: required"))
        );
    }

    #[test]
    fn single_instance_needs_no_default() {
        let mut single = ClusterConfig {
            instance_id: "a".to_owned(),
            instances: vec![ClusterInstance {
                id: "a".to_owned(),
                url: "http://127.0.0.1:7480".to_owned(),
            }],
            ..Default::default()
        };
        assert_eq!(single.validate(), Ok(()));
        assert_eq!(single.org_instance("org_nova"), Some("a"));
        single.default_instance = Some("a".to_owned());
        assert_eq!(single.validate(), Ok(()));
    }

    #[test]
    fn map_defines_the_org_target() {
        let map = example();
        assert_eq!(map.org_instance("org_01"), Some("a"));
        assert_eq!(map.org_instance("org_02"), Some("b"));
        assert_eq!(map.org_instance("org_nova"), Some("b"));
    }

    #[test]
    fn fingerprint_is_stable_and_map_sensitive() {
        let map = example();
        assert_eq!(map.fingerprint(), example().fingerprint());
        let mut invertido = example();
        invertido.instances.reverse();
        assert_eq!(map.fingerprint(), invertido.fingerprint());
        let mut swapped = example();
        swapped.orgs.insert("org_01".to_owned(), "b".to_owned());
        assert_ne!(map.fingerprint(), swapped.fingerprint());
        let mut other_local = example();
        other_local.instance_id = "b".to_owned();
        assert_ne!(map.fingerprint(), other_local.fingerprint());
        assert!(!map.normalized().to_lowercase().contains("secret"));
        assert_eq!(map.fingerprint().len(), 32);
    }
}

#[cfg(test)]
mod matrix_tests {
    use super::*;

    fn enabled_matrix() -> MatrixConfig {
        MatrixConfig {
            enabled: true,
            homeserver_url: "http://127.0.0.1:18008".to_owned(),
            server_name: "matrix-dev.local".to_owned(),
            prefix: "ph".to_owned(),
            ..Default::default()
        }
    }

    fn config_with(matrix: MatrixConfig) -> HarnessConfig {
        HarnessConfig {
            matrix: Some(matrix),
            ..Default::default()
        }
    }

    fn error_field(cfg: &HarnessConfig) -> &'static str {
        match cfg.validate() {
            Err(DomainError::Validation { field, .. }) => field,
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn enabled_section_validates() {
        assert_eq!(config_with(enabled_matrix()).validate(), Ok(()));
        let mut with_port = enabled_matrix();
        with_port.server_name = "localhost:18008".to_owned();
        assert_eq!(config_with(with_port).validate(), Ok(()));
    }

    #[test]
    fn absent_section_keeps_module_off() {
        let cfg = HarnessConfig::default();
        assert!(cfg.matrix.is_none());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn disabled_section_checks_nothing() {
        let cfg = config_with(MatrixConfig::default());
        assert_eq!(cfg.validate(), Ok(()));

        let disabled_with_garbage = MatrixConfig {
            enabled: false,
            homeserver_url: "no-scheme".to_owned(),
            server_name: "with space and slash/".to_owned(),
            prefix: "PH_UPPERCASE".to_owned(),
            concurrency: 0,
            interval_ms: 0,
            agent_power: 200,
            attachment_retention_days: 0,
        };
        assert_eq!(config_with(disabled_with_garbage).validate(), Ok(()));
    }

    #[test]
    fn section_defaults_match_the_prd() {
        let default_value = MatrixConfig::default();
        assert!(!default_value.enabled);
        assert_eq!(default_value.prefix, "ph");
        assert_eq!(default_value.concurrency, 8);
        assert_eq!(default_value.interval_ms, 500);
        assert_eq!(default_value.agent_power, 50);
        assert_eq!(default_value.attachment_retention_days, 4);
    }

    #[test]
    fn invalid_url_names_key_without_value() {
        for address in ["", "127.0.0.1:18008", "ftp://synapse.local"] {
            let mut matrix = enabled_matrix();
            matrix.homeserver_url = address.to_owned();
            let cfg = config_with(matrix);
            assert_eq!(error_field(&cfg), "matrix.homeserver_url");
            let message = cfg.validate().unwrap_err().to_string();
            if !address.is_empty() {
                assert!(
                    !message.contains(address),
                    "the error must not repeat the value: {message}"
                );
            }
        }
    }

    #[test]
    fn invalid_prefix_names_key_without_value() {
        for prefix in ["", "PH", "ph-matrix", "ph_matrix", "0123456789abc"] {
            let mut matrix = enabled_matrix();
            matrix.prefix = prefix.to_owned();
            let cfg = config_with(matrix);
            assert_eq!(error_field(&cfg), "matrix.prefix");
            let message = cfg.validate().unwrap_err().to_string();
            if !prefix.is_empty() {
                assert!(
                    !message.contains(prefix),
                    "the error must not repeat the value: {message}"
                );
            }
        }
        for prefix in ["ph", "a", "0123456789ab"] {
            let mut matrix = enabled_matrix();
            matrix.prefix = prefix.to_owned();
            assert_eq!(config_with(matrix).validate(), Ok(()), "prefixo {prefix}");
        }
    }

    #[test]
    fn invalid_server_name_names_the_key() {
        for name in [
            "",
            " matrix-dev.local",
            "matrix dev local",
            "https://matrix-dev.local",
            "-x.local",
            "x.local:",
            "x.local:70000",
        ] {
            let mut matrix = enabled_matrix();
            matrix.server_name = name.to_owned();
            let cfg = config_with(matrix);
            assert_eq!(error_field(&cfg), "matrix.server_name", "nome {name:?}");
        }
    }

    #[test]
    fn limits_out_of_range_name_the_key() {
        let mut cases: Vec<(MatrixConfig, &'static str)> = Vec::new();
        let mut matrix = enabled_matrix();
        matrix.concurrency = 0;
        cases.push((matrix, "matrix.concurrency"));
        let mut matrix = enabled_matrix();
        matrix.concurrency = 65;
        cases.push((matrix, "matrix.concurrency"));
        let mut matrix = enabled_matrix();
        matrix.interval_ms = 49;
        cases.push((matrix, "matrix.interval_ms"));
        let mut matrix = enabled_matrix();
        matrix.interval_ms = 60_001;
        cases.push((matrix, "matrix.interval_ms"));
        let mut matrix = enabled_matrix();
        matrix.agent_power = 101;
        cases.push((matrix, "matrix.agent_power"));
        let mut matrix = enabled_matrix();
        matrix.attachment_retention_days = 0;
        cases.push((matrix, "matrix.attachment_retention_days"));
        let mut matrix = enabled_matrix();
        matrix.attachment_retention_days = 366;
        cases.push((matrix, "matrix.attachment_retention_days"));
        for (matrix, expected) in cases {
            assert_eq!(error_field(&config_with(matrix)), expected);
        }
    }

    #[test]
    fn unknown_key_in_section_is_rejected() {
        let error = serde_json::from_str::<HarnessConfig>(
            r#"{"matrix": {"enabled": true, "doesnotexist": 1}}"#,
        )
        .expect_err("an unknown key must be refused");
        assert!(
            error.to_string().contains("doesnotexist"),
            "the error must name the key: {error}"
        );
    }

    #[test]
    fn serialization_does_not_write_absent_section() {
        let cfg = HarnessConfig::default();
        let json = serde_json::to_string(&cfg).expect("serializa");
        assert!(!json.contains("matrix"), "json: {json}");
    }
}

#[cfg(test)]
mod flows_tests {
    use super::*;

    const RANGES: &[(&str, u64, u64)] = &[
        ("max_flows_per_org", 1, 10_000),
        ("max_source_bytes", 1_024, 1_048_576),
        ("max_nodes", 1, 60),
        ("max_data_bytes", 1_024, 10_485_760),
        ("max_rule_ticks", 100, 1_000_000),
        ("max_rule_heap", 65_536, 67_108_864),
        ("max_decision_jumps", 1, 100),
        ("revision_cache_mb", 0, 4096),
    ];

    fn set(flows: &mut FlowsConfig, name: &str, value: u64) {
        match name {
            "max_flows_per_org" => flows.max_flows_per_org = u32::try_from(value).unwrap(),
            "max_source_bytes" => flows.max_source_bytes = value,
            "max_nodes" => flows.max_nodes = u32::try_from(value).unwrap(),
            "max_data_bytes" => flows.max_data_bytes = value,
            "max_rule_ticks" => flows.max_rule_ticks = value,
            "max_rule_heap" => flows.max_rule_heap = value,
            "max_decision_jumps" => flows.max_decision_hops = u32::try_from(value).unwrap(),
            "revision_cache_mb" => flows.revision_cache_mb = u32::try_from(value).unwrap(),
            other => panic!("key without a range in the test: {other}"),
        }
    }

    fn with(flows: FlowsConfig) -> HarnessConfig {
        HarnessConfig {
            flows,
            ..Default::default()
        }
    }

    fn error_field(flows: FlowsConfig) -> &'static str {
        match with(flows).validate() {
            Err(DomainError::Validation { field, .. }) => field,
            other => panic!("expected a validation error, got {other:?}"),
        }
    }

    #[test]
    fn section_defaults_match_the_prd() {
        let default_value = FlowsConfig::default();
        assert!(default_value.enabled);
        assert_eq!(default_value.max_flows_per_org, 100);
        assert_eq!(default_value.max_source_bytes, 32_768);
        assert_eq!(default_value.max_nodes, 60);
        assert_eq!(default_value.max_data_bytes, 65_536);
        assert_eq!(default_value.max_rule_ticks, 10_000);
        assert_eq!(default_value.max_rule_heap, 1_048_576);
        assert_eq!(default_value.max_decision_hops, 10);
        assert_eq!(default_value.revision_cache_mb, 16);
    }

    #[test]
    fn absent_section_uses_default_and_passes() {
        let cfg = HarnessConfig::default();
        assert_eq!(cfg.flows, FlowsConfig::default());
        assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn each_range_accepts_edges() {
        for (name, min, max) in RANGES {
            let mut flows = FlowsConfig::default();
            set(&mut flows, name, *min);
            assert_eq!(
                with(flows.clone()).validate(),
                Ok(()),
                "{name} at the minimum"
            );
            set(&mut flows, name, *max);
            assert_eq!(with(flows).validate(), Ok(()), "{name} at the maximum");
        }
    }

    #[test]
    fn each_range_rejects_outside_and_names_key() {
        for (name, min, max) in RANGES {
            let expected = format!("flows.{name}");
            let mut above = FlowsConfig::default();
            set(&mut above, name, max + 1);
            assert_eq!(error_field(above), expected, "{name} above the maximum");
            if let Some(below) = min.checked_sub(1) {
                let mut below_minimum = FlowsConfig::default();
                set(&mut below_minimum, name, below);
                assert_eq!(
                    error_field(below_minimum),
                    expected,
                    "{name} below the minimum"
                );
            }
        }
    }

    #[test]
    fn error_message_has_key_and_range_but_not_value() {
        let flows = FlowsConfig {
            max_nodes: 61,
            ..FlowsConfig::default()
        };
        let error = with(flows)
            .validate()
            .expect_err("61 nodes goes past the limit");
        let text = error.to_string();
        assert!(text.contains("flows.max_nodes"), "{text}");
        assert!(text.contains("1 to 60"), "{text}");
        assert!(
            !text.contains("61"),
            "the received value does not enter the message: {text}"
        );
    }

    #[test]
    fn zero_cache_is_valid_and_means_no_storage() {
        let flows = FlowsConfig {
            revision_cache_mb: 0,
            ..FlowsConfig::default()
        };
        assert_eq!(with(flows).validate(), Ok(()));
    }

    #[test]
    fn engine_off_still_checks_caps() {
        let flows = FlowsConfig {
            enabled: false,
            max_decision_hops: 0,
            ..FlowsConfig::default()
        };
        assert_eq!(error_field(flows), "flows.max_decision_jumps");
    }

    #[test]
    fn negative_number_in_section_is_rejected_by_type() {
        let error = serde_json::from_str::<HarnessConfig>(r#"{"flows": {"max_nodes": -1}}"#)
            .expect_err("a negative number does not fit in u32");
        assert!(error.to_string().contains("u32"), "{error}");
    }

    #[test]
    fn unknown_key_in_flows_section_is_rejected() {
        let error = serde_json::from_str::<HarnessConfig>(r#"{"flows": {"doesnotexist": 1}}"#)
            .expect_err("an unknown key must be refused");
        assert!(error.to_string().contains("doesnotexist"), "{error}");
    }

    #[test]
    fn g9_on_in_install_default_off_in_derived() {
        assert!(JevGates::default_value().g9);
        assert!(!JevGates::default().g9);
        let without_gates: HarnessConfig =
            serde_json::from_str(r#"{"jev": {"gates": {"g1": true}}}"#).expect("reads");
        assert!(
            without_gates.jev.gates.g9,
            "g9 missing from the file falls back to the default"
        );
        let disabled: HarnessConfig =
            serde_json::from_str(r#"{"jev": {"gates": {"g9": false}}}"#).expect("reads");
        assert!(!disabled.jev.gates.g9);
    }

    #[test]
    fn avatars_defaults_and_folder_are_stable() {
        let config = HarnessConfig::default();
        assert_eq!(config.validate(), Ok(()));
        assert!(config.avatars.enabled);
        assert_eq!(config.avatars.max_age_days, 20);
        assert_eq!(config.avatars.refresh_after_days, 14);
        assert_eq!(config.avatars.absent_days, 3);
        assert_eq!(config.avatars.max_bytes, 262_144);
        assert_eq!(config.avatars.download_hosts, vec!["pps.whatsapp.net"]);
        assert!(config.avatars.require_https);
        assert_eq!(config.avatars.per_org_entries, 5_000);
        assert_eq!(config.avatars.per_org_bytes, 256 * 1024 * 1024);
        assert_eq!(config.avatars.total_bytes, 1024 * 1024 * 1024);
        assert_eq!(config.avatars.concurrency, 2);
        assert_eq!(config.avatars.per_integration_per_minute, 20);
        assert_eq!(config.avatars.per_integration_per_day, 500);
        assert_eq!(config.avatars_folder(), PathBuf::from("data/avatars"));
        let mut custom = config;
        custom.data.avatars = Some(PathBuf::from("/tmp/avatars"));
        assert_eq!(custom.avatars_folder(), PathBuf::from("/tmp/avatars"));
        assert_eq!(custom.validate(), Ok(()));
    }

    #[test]
    fn avatars_days_are_clamped() {
        let loaded: HarnessConfig = serde_json::from_str(
            r#"{"avatars": {"max_age_days": 50, "refresh_after_days": 99, "absent_days": 99}}"#,
        )
        .expect("reads");
        assert_eq!(loaded.avatars.max_age_days, 20);
        assert_eq!(loaded.avatars.refresh_after_days, 19);
        assert_eq!(loaded.avatars.absent_days, 20);
        assert_eq!(loaded.validate(), Ok(()));
        let low: HarnessConfig = serde_json::from_str(
            r#"{"avatars": {"max_age_days": 0, "refresh_after_days": 14, "absent_days": 0}}"#,
        )
        .expect("reads");
        assert_eq!(low.avatars.max_age_days, 1);
        assert_eq!(low.avatars.refresh_after_days, 0);
        assert_eq!(low.avatars.absent_days, 0);
        assert_eq!(low.validate(), Ok(()));
        let mixed: HarnessConfig =
            serde_json::from_str(r#"{"avatars": {"max_age_days": 10, "refresh_after_days": 14}}"#)
                .expect("reads");
        assert_eq!(mixed.avatars.max_age_days, 10);
        assert_eq!(mixed.avatars.refresh_after_days, 9);
        let mut programmatic = AvatarsConfig {
            max_age_days: 80,
            refresh_after_days: 70,
            absent_days: 40,
            ..AvatarsConfig::default()
        };
        assert_eq!(programmatic.effective_max_age_days(), 20);
        assert_eq!(programmatic.effective_refresh_after_days(), 19);
        assert_eq!(programmatic.effective_absent_days(), 20);
        assert_eq!(programmatic.clamped().max_age_days, 20);
        assert_eq!(programmatic.clamped().refresh_after_days, 19);
        assert_eq!(programmatic.clamped().absent_days, 20);
        programmatic.max_age_days = 1;
        assert_eq!(programmatic.clamped().refresh_after_days, 0);
    }

    #[test]
    fn avatars_https_warning_is_emitted_when_disabled() {
        let config = AvatarsConfig::default();
        assert!(config.startup_warnings().is_empty());
        let insecure = AvatarsConfig {
            require_https: false,
            ..AvatarsConfig::default()
        };
        let warnings = insecure.startup_warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("require_https"));
        assert_eq!(insecure.validate(), Ok(()));
    }

    #[test]
    fn avatars_validation_rejects_bad_hosts_and_zero_limits() {
        let cases = [
            (
                AvatarsConfig {
                    download_hosts: Vec::new(),
                    ..AvatarsConfig::default()
                },
                "avatars.download_hosts",
            ),
            (
                AvatarsConfig {
                    download_hosts: vec!["https://pps.whatsapp.net".to_owned()],
                    ..AvatarsConfig::default()
                },
                "avatars.download_hosts",
            ),
            (
                AvatarsConfig {
                    max_bytes: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.max_bytes",
            ),
            (
                AvatarsConfig {
                    concurrency: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.concurrency",
            ),
            (
                AvatarsConfig {
                    per_org_entries: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.per_org_entries",
            ),
            (
                AvatarsConfig {
                    per_org_bytes: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.per_org_bytes",
            ),
            (
                AvatarsConfig {
                    total_bytes: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.total_bytes",
            ),
            (
                AvatarsConfig {
                    per_integration_per_minute: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.per_integration_per_minute",
            ),
            (
                AvatarsConfig {
                    per_integration_per_day: 0,
                    ..AvatarsConfig::default()
                },
                "avatars.per_integration_per_day",
            ),
        ];
        for (avatars, expected) in cases {
            match avatars.validate() {
                Err(DomainError::Validation { field, .. }) => assert_eq!(field, expected),
                other => panic!("expected validation error for {expected}, got {other:?}"),
            }
        }
        let local = AvatarsConfig {
            download_hosts: vec!["127.0.0.1".to_owned()],
            require_https: false,
            ..AvatarsConfig::default()
        };
        assert_eq!(local.validate(), Ok(()));
    }
}

#[cfg(test)]
mod media_tests {
    use super::*;

    fn s3_config(endpoint: &str, prefix: &str) -> MediaConfig {
        MediaConfig {
            backend: MediaBackend::S3,
            s3: Some(MediaS3Config {
                endpoint: endpoint.to_owned(),
                prefix: prefix.to_owned(),
                ..MediaS3Config::default()
            }),
            ..MediaConfig::default()
        }
    }

    #[test]
    fn media_defaults_match_the_prd() {
        let config = HarnessConfig::default();
        assert_eq!(config.media.max_file_bytes, 104_857_600);
        assert_eq!(config.media.backend, MediaBackend::Disk);
        assert!(config.media.s3.is_none());
        assert_eq!(config.validate(), Ok(()));
        let s3 = MediaS3Config::default();
        assert_eq!(s3.endpoint, "http://127.0.0.1:9000");
        assert_eq!(s3.region, "us-east-1");
        assert_eq!(s3.bucket, "pop-harness-media");
        assert_eq!(s3.prefix, "");
        assert!(s3.path_style);
        assert_eq!(s3.access_key_env, "POPH_MEDIA_S3_ACCESS_KEY");
        assert_eq!(s3.secret_key_env, "POPH_MEDIA_S3_SECRET_KEY");
        assert_eq!(s3.validate(), Ok(()));
        let json = serde_json::to_string(&config).expect("serialize");
        assert!(json.contains("\"media\""), "{json}");
        assert!(json.contains("\"backend\":\"disk\""), "{json}");
    }

    #[test]
    fn media_bounds_accept_one_and_the_maximum_and_reject_outside() {
        for value in [1, 20_971_520, 104_857_600] {
            let mut config = HarnessConfig::default();
            config.media.max_file_bytes = value;
            assert_eq!(config.validate(), Ok(()), "{value}");
        }
        for value in [0, 104_857_601] {
            let mut config = HarnessConfig::default();
            config.media.max_file_bytes = value;
            match config.validate() {
                Err(DomainError::Validation { field, reason }) => {
                    assert_eq!(field, "media.max_file_bytes");
                    assert!(reason.contains("1 to 104857600"), "{reason}");
                    assert!(
                        !reason.contains(&format!("{value} ")),
                        "the message must not repeat the value: {reason}"
                    );
                }
                other => panic!("expected validation error for {value}, got {other:?}"),
            }
        }
    }

    #[test]
    fn media_unknown_keys_are_rejected_in_both_sections() {
        let error = serde_json::from_str::<HarnessConfig>(
            r#"{"media": {"max_file_bytes": 100, "doesnotexist": 1}}"#,
        )
        .expect_err("unknown media key");
        assert!(error.to_string().contains("doesnotexist"), "{error}");
        let error = serde_json::from_str::<HarnessConfig>(
            r#"{"media": {"backend": "s3", "s3": {"bucket": "b", "doesnotexist": 1}}}"#,
        )
        .expect_err("unknown media.s3 key");
        assert!(error.to_string().contains("doesnotexist"), "{error}");
        let error = serde_json::from_str::<HarnessConfig>(r#"{"media": {"backend": "ftp"}}"#)
            .expect_err("invalid backend");
        assert!(error.to_string().contains("ftp"), "{error}");
    }

    #[test]
    fn media_s3_backend_requires_the_section() {
        let mut config = HarnessConfig::default();
        config.media.backend = MediaBackend::S3;
        match config.validate() {
            Err(DomainError::Validation { field, .. }) => assert_eq!(field, "media.s3"),
            other => panic!("expected validation error, got {other:?}"),
        }
    }

    #[test]
    fn media_s3_validation_names_the_field_without_the_value() {
        let cases: Vec<(MediaS3Config, &'static str)> = vec![
            (
                MediaS3Config {
                    endpoint: String::new(),
                    ..MediaS3Config::default()
                },
                "media.s3.endpoint",
            ),
            (
                MediaS3Config {
                    endpoint: "127.0.0.1:9000".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.endpoint",
            ),
            (
                MediaS3Config {
                    endpoint: "http://127.0.0.1:9000/path".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.endpoint",
            ),
            (
                MediaS3Config {
                    endpoint: "http://user:pass@127.0.0.1:9000".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.endpoint",
            ),
            (
                MediaS3Config {
                    endpoint: "http://127.0.0.1:9000?query=1".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.endpoint",
            ),
            (
                MediaS3Config {
                    region: " ".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.region",
            ),
            (
                MediaS3Config {
                    bucket: String::new(),
                    ..MediaS3Config::default()
                },
                "media.s3.bucket",
            ),
            (
                MediaS3Config {
                    prefix: "/media".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.prefix",
            ),
            (
                MediaS3Config {
                    access_key_env: String::new(),
                    ..MediaS3Config::default()
                },
                "media.s3.access_key_env",
            ),
            (
                MediaS3Config {
                    access_key_env: "MY KEY".to_owned(),
                    ..MediaS3Config::default()
                },
                "media.s3.access_key_env",
            ),
            (
                MediaS3Config {
                    secret_key_env: String::new(),
                    ..MediaS3Config::default()
                },
                "media.s3.secret_key_env",
            ),
        ];
        for (s3, expected) in cases {
            let config = HarnessConfig {
                media: MediaConfig {
                    backend: MediaBackend::S3,
                    s3: Some(s3),
                    ..MediaConfig::default()
                },
                ..HarnessConfig::default()
            };
            match config.validate() {
                Err(DomainError::Validation { field, .. }) => assert_eq!(field, expected),
                other => panic!("expected validation error for {expected}, got {other:?}"),
            }
        }
        for endpoint in [
            "http://127.0.0.1:9000",
            "http://127.0.0.1:9000/",
            "http://localhost:9000",
            "http://[::1]:9000",
            "https://s3.example.test",
            "https://s3.example.test:443",
        ] {
            assert_eq!(
                s3_config(endpoint, "media/").validate(),
                Ok(()),
                "{endpoint}"
            );
        }
        assert_eq!(
            s3_config("http://127.0.0.1:9000", "sim-1/").validate(),
            Ok(())
        );
    }

    #[test]
    fn media_plain_http_to_non_loopback_logs_a_warning() {
        for endpoint in ["http://minio.example:9000", "http://10.0.0.5:9000"] {
            let config = s3_config(endpoint, "");
            let warnings = config.startup_warnings();
            assert_eq!(warnings.len(), 1, "{endpoint}: {warnings:?}");
            assert!(warnings[0].contains("media.s3.endpoint"), "{warnings:?}");
            assert!(warnings[0].to_lowercase().contains("http"), "{warnings:?}");
            let harness = HarnessConfig {
                media: config,
                ..HarnessConfig::default()
            };
            assert_eq!(harness.validate(), Ok(()));
        }
        for endpoint in [
            "http://127.0.0.1:9000",
            "http://localhost:9000",
            "http://[::1]:9000",
            "https://minio.example:9000",
        ] {
            let config = s3_config(endpoint, "");
            assert!(
                config.startup_warnings().is_empty(),
                "{endpoint}: {:?}",
                config.startup_warnings()
            );
        }
        let disk = MediaConfig {
            s3: Some(MediaS3Config {
                endpoint: "http://minio.example:9000".to_owned(),
                ..MediaS3Config::default()
            }),
            ..MediaConfig::default()
        };
        assert!(disk.startup_warnings().is_empty());
        assert_eq!(disk.validate(), Ok(()));
    }

    #[test]
    fn media_debug_never_contains_secret_values() {
        let config = HarnessConfig {
            media: s3_config("http://127.0.0.1:9000", ""),
            ..HarnessConfig::default()
        };
        let text = format!("{:?}", config.media);
        assert!(!text.contains("secret-value"), "{text}");
        assert!(!text.contains("access-value"), "{text}");
        assert!(text.contains("POPH_MEDIA_S3_SECRET_KEY"), "{text}");
    }
}

#[cfg(test)]
mod transcription_config_tests {
    use super::*;

    #[test]
    fn old_configuration_without_transcription_and_vision_stays_valid() {
        let config: HarnessConfig = serde_json::from_str(
            r#"{
                "server": {"port": 7490},
                "llm": {
                    "provider": "openai_compativel",
                    "url_base": "https://api.example.test/v1",
                    "model": "example-model"
                }
            }"#,
        )
        .expect("old configuration");
        assert_eq!(config.transcription, None);
        assert_eq!(config.llm.vision, VisionMode::Auto);
        assert_eq!(config.media.max_file_bytes, 104_857_600);
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn transcription_section_parses_the_prd_fields_and_defaults_max_seconds() {
        let config: HarnessConfig = serde_json::from_str(
            r#"{
                "transcription": {
                    "url_base": "https://openrouter.ai/api/v1",
                    "key_env": "OPENROUTER_API_KEY",
                    "model": "openai/whisper-large-v3-turbo",
                    "language": "",
                    "zero_data_retention": true
                }
            }"#,
        )
        .expect("transcription section");
        let transcription = config.transcription.as_ref().expect("present");
        assert_eq!(transcription.url_base, "https://openrouter.ai/api/v1");
        assert_eq!(transcription.key_env, "OPENROUTER_API_KEY");
        assert_eq!(transcription.model, "openai/whisper-large-v3-turbo");
        assert_eq!(transcription.max_seconds, 120);
        assert_eq!(transcription.language, "");
        assert!(transcription.zero_data_retention);
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn transcription_section_rejects_unknown_keys_and_invalid_values() {
        let error = serde_json::from_str::<HarnessConfig>(
            r#"{"transcription": {"url_base": "https://openrouter.ai/api/v1", "key_env": "OPENROUTER_API_KEY", "model": "m", "unknown": 1}}"#,
        )
        .expect_err("unknown key");
        assert!(error.to_string().contains("unknown"), "{error}");

        let cases: [(serde_json::Value, &str); 5] = [
            (
                serde_json::json!({"url_base": "openrouter.ai/api/v1", "key_env": "OPENROUTER_API_KEY", "model": "m"}),
                "transcription.url_base",
            ),
            (
                serde_json::json!({"url_base": "https://openrouter.ai/api/v1", "key_env": "bad name", "model": "m"}),
                "transcription.key_env",
            ),
            (
                serde_json::json!({"url_base": "https://openrouter.ai/api/v1", "key_env": "OPENROUTER_API_KEY", "model": " "}),
                "transcription.model",
            ),
            (
                serde_json::json!({"url_base": "https://openrouter.ai/api/v1", "key_env": "OPENROUTER_API_KEY", "model": "m", "max_seconds": 0}),
                "transcription.max_seconds",
            ),
            (
                serde_json::json!({"url_base": "https://openrouter.ai/api/v1", "key_env": "OPENROUTER_API_KEY", "model": "m", "language": "portugues brasil"}),
                "transcription.language",
            ),
        ];
        for (transcription, field) in cases {
            let config: HarnessConfig =
                serde_json::from_value(serde_json::json!({"transcription": transcription}))
                    .expect("valid JSON shape");
            match config.validate() {
                Err(DomainError::Validation { field: got, .. }) => assert_eq!(got, field),
                other => panic!("expected validation error for {field}, got {other:?}"),
            }
        }
    }

    #[test]
    fn vision_accepts_auto_on_and_off_and_refuses_other_values() {
        for (text, expected) in [
            ("auto", VisionMode::Auto),
            ("on", VisionMode::On),
            ("off", VisionMode::Off),
        ] {
            let config: HarnessConfig = serde_json::from_value(serde_json::json!({
                "llm": {"vision": text}
            }))
            .expect("vision value");
            assert_eq!(config.llm.vision, expected);
            assert_eq!(config.validate(), Ok(()));
        }
        let error = serde_json::from_value::<HarnessConfig>(serde_json::json!({
            "llm": {"vision": "sometimes"}
        }))
        .expect_err("unknown vision");
        assert!(error.to_string().contains("sometimes"), "{error}");
    }

    #[test]
    fn provider_override_carries_vision_when_set() {
        let config: HarnessConfig =
            serde_json::from_str(r#"{"providers": {"strong": {"model": "m2", "vision": "off"}}}"#)
                .expect("provider");
        let effective = config.effective_provider("strong").expect("effective");
        assert_eq!(effective.vision, VisionMode::Off);
        assert_eq!(config.llm.vision, VisionMode::Auto);
    }

    #[test]
    fn update_check_is_on_by_default_and_off_when_account_screens_are_enabled() {
        let config = HarnessConfig::default();
        assert!(config.update_check_enabled());
        assert_eq!(config.validate(), Ok(()));

        let auth = AuthConfig {
            pop_auth: true,
            ..AuthConfig::default()
        };
        assert!(!UpdateCheckConfig::default().resolved_enabled(&auth));
        assert!(
            !UpdateCheckConfig {
                enabled: Some(false),
            }
            .resolved_enabled(&AuthConfig::default())
        );
    }

    #[test]
    fn update_check_explicit_value_wins_over_the_account_default() {
        let auth = AuthConfig {
            pop_auth: true,
            ..AuthConfig::default()
        };
        assert!(
            UpdateCheckConfig {
                enabled: Some(true),
            }
            .resolved_enabled(&auth)
        );

        let mut config = HarnessConfig::default();
        config.update_check.enabled = Some(false);
        assert!(!config.update_check_enabled());
        assert_eq!(config.validate(), Ok(()));

        let parsed: HarnessConfig =
            serde_json::from_str(r#"{"update_check": {"enabled": false}}"#).expect("update_check");
        assert_eq!(parsed.update_check.enabled, Some(false));
        assert!(!parsed.update_check_enabled());
        assert_eq!(parsed.validate(), Ok(()));

        let error = serde_json::from_str::<HarnessConfig>(
            r#"{"update_check": {"enabled": true, "extra": 1}}"#,
        )
        .expect_err("unknown key");
        assert!(error.to_string().contains("extra"), "{error}");
    }
}
