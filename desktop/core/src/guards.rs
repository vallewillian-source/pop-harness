use serde::Deserialize;
use std::sync::LazyLock;
use url::Url;

pub const ALLOWED_PERMISSIONS: [&str; 4] = [
    "notifications",
    "clipboard-sanitized-write",
    "clipboard-read",
    "fullscreen",
];

pub const APP_ORIGIN_GLOBAL: &str = "__POPH_APP_ORIGIN__";
pub const SERVER_ORIGIN_GLOBAL: &str = "__POPH_SERVER_ORIGIN__";
pub const REPORT_PAGE_READY_GLOBAL: &str = "__POPH_REPORT_PAGE_READY__";
pub const REMOTE_LOAD_ERROR_CODE: i32 = -105;

#[derive(Deserialize)]
struct LocalOriginsFile {
    tauri: String,
    windows: String,
}

static LOCAL_ORIGINS: LazyLock<LocalOriginsFile> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../local-origins.json"))
        .expect("local origins file is valid JSON")
});

pub fn tauri_local_origin() -> &'static str {
    LOCAL_ORIGINS.tauri.as_str()
}

pub fn windows_local_origin() -> &'static str {
    LOCAL_ORIGINS.windows.as_str()
}

#[cfg(target_os = "windows")]
pub fn local_app_origin() -> &'static str {
    windows_local_origin()
}

#[cfg(not(target_os = "windows"))]
pub fn local_app_origin() -> &'static str {
    tauri_local_origin()
}

pub fn is_local_app_origin(origin: &str) -> bool {
    origin == tauri_local_origin() || origin == windows_local_origin()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BridgeScriptConfig {
    pub app_origin: String,
    pub server_origin: Option<String>,
    pub report_page_ready: bool,
}

pub fn render_bridge_init_script(config: &BridgeScriptConfig, bundle: &str) -> String {
    let app_origin =
        serde_json::to_string(&config.app_origin).unwrap_or_else(|_| "null".to_string());
    let server_origin =
        serde_json::to_string(&config.server_origin).unwrap_or_else(|_| "null".to_string());
    let report_page_ready = if config.report_page_ready {
        "true"
    } else {
        "false"
    };
    format!(
        "window.{APP_ORIGIN_GLOBAL}={app_origin};\nwindow.{SERVER_ORIGIN_GLOBAL}={server_origin};\nwindow.{REPORT_PAGE_READY_GLOBAL}={report_page_ready};\n{bundle}"
    )
}

pub fn bridge_script_update_needed(installed: Option<Option<&str>>, next: Option<&str>) -> bool {
    match installed {
        None => true,
        Some(last) => last != next,
    }
}

const EXTERNAL_SCHEMES: [&str; 4] = ["http", "https", "mailto", "tel"];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GuardContext {
    pub server_origin: Option<String>,
    pub login_origin: Option<String>,
    pub app_origin: String,
}

impl GuardContext {
    pub fn new(
        server_origin: Option<String>,
        login_origin: Option<String>,
        app_origin: impl Into<String>,
    ) -> Self {
        Self {
            server_origin,
            login_origin,
            app_origin: app_origin.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NavigationPolicy {
    pub allow_app_origin: bool,
    pub allow_server_origins: bool,
    pub allow_external_open: bool,
}

impl Default for NavigationPolicy {
    fn default() -> Self {
        Self {
            allow_app_origin: true,
            allow_server_origins: true,
            allow_external_open: true,
        }
    }
}

pub const LOCAL_CONTENTS_POLICY: NavigationPolicy = NavigationPolicy {
    allow_app_origin: true,
    allow_server_origins: false,
    allow_external_open: true,
};

pub const REMOTE_CONTENTS_POLICY: NavigationPolicy = NavigationPolicy {
    allow_app_origin: false,
    allow_server_origins: true,
    allow_external_open: true,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NavigationDecision {
    Allow { reason: &'static str },
    Deny { reason: String },
    External { url: String, reason: &'static str },
}

impl NavigationDecision {
    pub fn action(&self) -> &'static str {
        match self {
            Self::Allow { .. } => "allow",
            Self::Deny { .. } => "deny",
            Self::External { .. } => "external",
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Self::Allow { reason } => reason,
            Self::Deny { reason } => reason,
            Self::External { reason, .. } => reason,
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::External { url, .. } => Some(url),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WindowOpenDecision {
    Allow { reason: &'static str },
    Deny { reason: String },
    External { url: String, reason: &'static str },
}

impl WindowOpenDecision {
    pub fn action(&self) -> &'static str {
        match self {
            Self::Allow { .. } => "allow",
            Self::Deny { .. } => "deny",
            Self::External { .. } => "external",
        }
    }

    pub fn reason(&self) -> &str {
        match self {
            Self::Allow { reason } => reason,
            Self::Deny { reason } => reason,
            Self::External { reason, .. } => reason,
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::External { url, .. } => Some(url),
            _ => None,
        }
    }
}

fn parse_url(value: &str) -> Option<Url> {
    if value.trim().is_empty() {
        return None;
    }
    Url::parse(value).ok()
}

fn has_credentials(parsed: &Url) -> bool {
    !parsed.username().is_empty() || parsed.password().is_some()
}

fn is_http_or_https(parsed: &Url) -> bool {
    parsed.scheme() == "http" || parsed.scheme() == "https"
}

fn is_app_scheme(scheme: &str) -> bool {
    scheme == "app" || scheme == "tauri"
}

fn app_style_origin(parsed: &Url) -> Option<String> {
    if !is_app_scheme(parsed.scheme()) || has_credentials(parsed) || parsed.port().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(format!("{}://{}", parsed.scheme(), host))
}

fn matches_app_origin(parsed: &Url, app_origin: &str) -> bool {
    if is_http_or_https(parsed) {
        if has_credentials(parsed) {
            return false;
        }
        return parsed.origin().ascii_serialization() == app_origin;
    }
    match app_style_origin(parsed) {
        Some(origin) => origin == app_origin,
        None => false,
    }
}

pub fn is_app_origin_url(value: &str, app_origin: &str) -> bool {
    let Some(parsed) = parse_url(value) else {
        return false;
    };
    matches_app_origin(&parsed, app_origin)
}

pub fn decide_navigation(
    target_url: &str,
    is_main_frame: bool,
    context: &GuardContext,
    policy: NavigationPolicy,
) -> NavigationDecision {
    let Some(parsed) = parse_url(target_url) else {
        return NavigationDecision::Deny {
            reason: "invalid_url".to_string(),
        };
    };
    let scheme = parsed.scheme().to_string();
    if matches_app_origin(&parsed, &context.app_origin) {
        if policy.allow_app_origin {
            return NavigationDecision::Allow {
                reason: "app_origin",
            };
        }
        return NavigationDecision::Deny {
            reason: "app_origin_disallowed".to_string(),
        };
    }
    if is_app_scheme(&scheme) {
        return NavigationDecision::Deny {
            reason: if policy.allow_app_origin {
                "foreign_app_origin".to_string()
            } else {
                "app_origin_disallowed".to_string()
            },
        };
    }
    if scheme == "http" || scheme == "https" {
        if has_credentials(&parsed) {
            return NavigationDecision::Deny {
                reason: "credentials_in_url".to_string(),
            };
        }
        let origin = parsed.origin().ascii_serialization();
        let matches_server = context.server_origin.as_deref() == Some(origin.as_str())
            || context.login_origin.as_deref() == Some(origin.as_str());
        if matches_server {
            if !policy.allow_server_origins {
                return NavigationDecision::Deny {
                    reason: "server_navigation_disallowed".to_string(),
                };
            }
            return NavigationDecision::Allow {
                reason: "server_origin",
            };
        }
        if is_main_frame && policy.allow_external_open {
            return NavigationDecision::External {
                url: target_url.to_string(),
                reason: "foreign_http",
            };
        }
        return NavigationDecision::Deny {
            reason: "foreign_http".to_string(),
        };
    }
    if scheme == "mailto" || scheme == "tel" {
        if is_main_frame && policy.allow_external_open {
            return NavigationDecision::External {
                url: target_url.to_string(),
                reason: "external_scheme",
            };
        }
        return NavigationDecision::Deny {
            reason: "external_scheme".to_string(),
        };
    }
    NavigationDecision::Deny {
        reason: format!("blocked_scheme:{scheme}:"),
    }
}

pub fn blob_origin(target_url: &str) -> Option<String> {
    let inner = target_url.strip_prefix("blob:")?;
    let parsed = parse_url(inner)?;
    if is_http_or_https(&parsed) {
        if has_credentials(&parsed) {
            return None;
        }
        return Some(parsed.origin().ascii_serialization());
    }
    app_style_origin(&parsed)
}

fn origin_of_opener(value: Option<&str>) -> Option<String> {
    let value = value?;
    let parsed = parse_url(value)?;
    if is_http_or_https(&parsed) {
        if has_credentials(&parsed) {
            return None;
        }
        return Some(parsed.origin().ascii_serialization());
    }
    if parsed.scheme() == "blob" {
        return blob_origin(value);
    }
    app_style_origin(&parsed)
}

pub fn decide_window_open(
    target_url: &str,
    context: &GuardContext,
    opener_url: Option<&str>,
) -> WindowOpenDecision {
    let Some(parsed) = parse_url(target_url) else {
        return WindowOpenDecision::Deny {
            reason: "invalid_url".to_string(),
        };
    };
    let scheme = parsed.scheme().to_string();
    if scheme == "http" || scheme == "https" {
        if has_credentials(&parsed) {
            return WindowOpenDecision::Deny {
                reason: "credentials_in_url".to_string(),
            };
        }
        return WindowOpenDecision::External {
            url: target_url.to_string(),
            reason: "external_http",
        };
    }
    if scheme == "mailto" || scheme == "tel" {
        return WindowOpenDecision::External {
            url: target_url.to_string(),
            reason: "external_scheme",
        };
    }
    if scheme == "blob" {
        let Some(origin) = blob_origin(target_url) else {
            return WindowOpenDecision::Deny {
                reason: "invalid_blob_origin".to_string(),
            };
        };
        if context.server_origin.as_deref() != Some(origin.as_str()) {
            return WindowOpenDecision::Deny {
                reason: "blob_not_server_origin".to_string(),
            };
        }
        let Some(opener_origin) = origin_of_opener(opener_url) else {
            return WindowOpenDecision::Deny {
                reason: "missing_opener".to_string(),
            };
        };
        if context.server_origin.as_deref() != Some(opener_origin.as_str()) {
            return WindowOpenDecision::Deny {
                reason: "opener_not_server_origin".to_string(),
            };
        }
        return WindowOpenDecision::Allow {
            reason: "same_origin_blob",
        };
    }
    WindowOpenDecision::Deny {
        reason: format!("blocked_scheme:{scheme}:"),
    }
}

pub fn decide_permission(permission: &str, requesting_url: &str, context: &GuardContext) -> bool {
    if !ALLOWED_PERMISSIONS.contains(&permission) {
        return false;
    }
    let Some(server_origin) = context.server_origin.as_deref() else {
        return false;
    };
    let Some(parsed) = parse_url(requesting_url) else {
        return false;
    };
    if !is_http_or_https(&parsed) || has_credentials(&parsed) {
        return false;
    }
    parsed.origin().ascii_serialization() == server_origin
}

pub fn is_allowed_external_url(value: &str) -> bool {
    let Some(parsed) = parse_url(value) else {
        return false;
    };
    let scheme = parsed.scheme();
    if !EXTERNAL_SCHEMES.contains(&scheme) {
        return false;
    }
    if (scheme == "http" || scheme == "https") && has_credentials(&parsed) {
        return false;
    }
    true
}

pub fn is_offline_failure_trigger(error_code: i32, is_main_frame: bool) -> bool {
    if !is_main_frame {
        return false;
    }
    error_code != -3
}

pub fn origin_for_current_url(value: &str) -> Option<String> {
    let parsed = parse_url(value)?;
    if is_http_or_https(&parsed) {
        return Some(parsed.origin().ascii_serialization());
    }
    if let Some(origin) = app_style_origin(&parsed) {
        return Some(origin);
    }
    let origin = parsed.origin().ascii_serialization();
    if origin == "null" || origin.is_empty() {
        None
    } else {
        Some(origin)
    }
}
