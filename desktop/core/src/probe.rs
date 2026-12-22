use crate::product::is_http_origin;
use serde_json::Value;
use std::time::Duration;
use url::Url;

pub const PROBE_TIMEOUT_MS: u64 = 5_000;

pub fn probe_timeout() -> Duration {
    Duration::from_millis(PROBE_TIMEOUT_MS)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProbeErrorCode {
    InvalidAddress,
    Unreachable,
    Timeout,
    TlsError,
    NotHarness,
    InvalidResponse,
}

impl ProbeErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidAddress => "invalid_address",
            Self::Unreachable => "unreachable",
            Self::Timeout => "timeout",
            Self::TlsError => "tls_error",
            Self::NotHarness => "not_harness",
            Self::InvalidResponse => "invalid_response",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProbeSuccess {
    pub product_name: String,
    pub login_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProbeResult {
    Ok(ProbeSuccess),
    Err(ProbeErrorCode),
}

impl ProbeResult {
    pub fn code(&self) -> Option<ProbeErrorCode> {
        match self {
            Self::Ok(_) => None,
            Self::Err(code) => Some(*code),
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HttpErrorKind {
    Timeout,
    Tls,
    Unreachable,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpError {
    pub kind: HttpErrorKind,
    pub code: Option<String>,
    pub message: String,
}

impl HttpError {
    pub fn new(kind: HttpErrorKind, message: &str) -> Self {
        Self {
            kind,
            code: None,
            message: message.to_string(),
        }
    }

    pub fn with_code(kind: HttpErrorKind, code: &str, message: &str) -> Self {
        Self {
            kind,
            code: Some(code.to_string()),
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}

pub trait HttpClient {
    fn get(&self, url: &str, timeout: Duration) -> Result<HttpResponse, HttpError>;
}

pub fn classify_probe_error(error: &HttpError) -> ProbeErrorCode {
    classify_parts(error.kind, error.code.as_deref(), &error.message)
}

pub fn classify_probe_error_parts(
    kind: HttpErrorKind,
    code: Option<&str>,
    message: &str,
) -> ProbeErrorCode {
    classify_parts(kind, code, message)
}

fn classify_parts(kind: HttpErrorKind, code: Option<&str>, message: &str) -> ProbeErrorCode {
    if kind == HttpErrorKind::Timeout {
        return ProbeErrorCode::Timeout;
    }
    let normalized_code = code.unwrap_or_default().to_uppercase();
    if normalized_code.contains("ETIMEDOUT")
        || normalized_code.contains("TIMEOUT")
        || normalized_code.contains("ERR_TIMED_OUT")
    {
        return ProbeErrorCode::Timeout;
    }
    if kind == HttpErrorKind::Tls
        || normalized_code.contains("CERT")
        || normalized_code.contains("TLS")
        || normalized_code.contains("SSL")
        || normalized_code.contains("SELF_SIGNED")
        || normalized_code.contains("UNABLE_TO_VERIFY")
    {
        return ProbeErrorCode::TlsError;
    }
    let lowered = message.to_lowercase();
    if lowered.contains("err_cert_")
        || lowered.contains("err_ssl_")
        || lowered.contains("err_tls_")
        || lowered.contains("certificate")
        || lowered.contains("self signed")
        || lowered.contains("self-signed")
        || lowered.contains("unable to verify")
        || lowered.contains("tls")
        || lowered.contains("ssl")
    {
        return ProbeErrorCode::TlsError;
    }
    if lowered.contains("timed out") || lowered.contains("timeout") {
        return ProbeErrorCode::Timeout;
    }
    if lowered.contains("abort") && kind == HttpErrorKind::Other {
        return ProbeErrorCode::Unreachable;
    }
    ProbeErrorCode::Unreachable
}

enum RawResponse {
    Ok(HttpResponse),
    Err(ProbeErrorCode),
}

fn fetch_text(url: &str, client: &dyn HttpClient, timeout: Duration) -> RawResponse {
    match client.get(url, timeout) {
        Ok(response) => RawResponse::Ok(response),
        Err(error) => RawResponse::Err(classify_probe_error(&error)),
    }
}

enum UiConfigParse {
    InvalidJson,
    InvalidResponse,
    Ok(ProbeSuccess),
}

fn parse_ui_config(body: &str) -> UiConfigParse {
    let parsed: Value = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(_) => return UiConfigParse::InvalidJson,
    };
    let Some(record) = parsed.as_object() else {
        return UiConfigParse::InvalidResponse;
    };
    let Some(product_name) = record.get("product_name").and_then(|v| v.as_str()) else {
        return UiConfigParse::InvalidResponse;
    };
    let login_url = record
        .get("login_url")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    UiConfigParse::Ok(ProbeSuccess {
        product_name: product_name.to_string(),
        login_url,
    })
}

pub fn login_url_origin(login_url: &str) -> Option<String> {
    if login_url.trim().is_empty() {
        return None;
    }
    let parsed = Url::parse(login_url).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    if host.is_empty() {
        return None;
    }
    Some(parsed.origin().ascii_serialization())
}

pub fn probe_server(origin: &str, client: &dyn HttpClient) -> ProbeResult {
    probe_server_with_timeout(origin, client, probe_timeout())
}

pub fn probe_server_with_timeout(
    origin: &str,
    client: &dyn HttpClient,
    timeout: Duration,
) -> ProbeResult {
    if !is_http_origin(origin) {
        return ProbeResult::Err(ProbeErrorCode::InvalidAddress);
    }
    let health_url = format!("{origin}/healthz");
    let health = match fetch_text(&health_url, client, timeout) {
        RawResponse::Ok(response) => response,
        RawResponse::Err(code) => return ProbeResult::Err(code),
    };
    if health.status != 200 {
        return ProbeResult::Err(ProbeErrorCode::NotHarness);
    }
    let config_url = format!("{origin}/admin/v1/ui-config");
    let config = match fetch_text(&config_url, client, timeout) {
        RawResponse::Ok(response) => response,
        RawResponse::Err(code) => return ProbeResult::Err(code),
    };
    if config.status != 200 {
        return ProbeResult::Err(ProbeErrorCode::NotHarness);
    }
    match parse_ui_config(&config.body) {
        UiConfigParse::InvalidJson => ProbeResult::Err(ProbeErrorCode::NotHarness),
        UiConfigParse::InvalidResponse => ProbeResult::Err(ProbeErrorCode::InvalidResponse),
        UiConfigParse::Ok(success) => ProbeResult::Ok(success),
    }
}

pub struct ReqwestClient {
    client: reqwest::blocking::Client,
}

impl Default for ReqwestClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ReqwestClient {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self { client }
    }
}

impl HttpClient for ReqwestClient {
    fn get(&self, url: &str, timeout: Duration) -> Result<HttpResponse, HttpError> {
        let request = self
            .client
            .get(url)
            .timeout(timeout)
            .header("Accept", "application/json, text/plain;q=0.9, */*;q=0.1");
        let response = request.send().map_err(|error| map_reqwest_error(&error))?;
        let status = response.status().as_u16();
        let body = response.text().map_err(|error| map_reqwest_error(&error))?;
        Ok(HttpResponse { status, body })
    }
}

fn map_reqwest_error(error: &reqwest::Error) -> HttpError {
    let message = error.to_string();
    if error.is_timeout() {
        return HttpError::new(HttpErrorKind::Timeout, &message);
    }
    let lowered = message.to_lowercase();
    if lowered.contains("certificate")
        || lowered.contains("tls")
        || lowered.contains("ssl")
        || lowered.contains("self signed")
        || lowered.contains("self-signed")
    {
        return HttpError::new(HttpErrorKind::Tls, &message);
    }
    HttpError::new(HttpErrorKind::Unreachable, &message)
}
