use crate::local::secrets::redact_secrets;
use crate::probe::{HttpError, HttpErrorKind, HttpResponse};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub const LLM_TEST_TIMEOUT_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmConnectionErrorCode {
    InvalidUrl,
    Timeout,
    Unreachable,
    HttpError,
}

impl LlmConnectionErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            LlmConnectionErrorCode::InvalidUrl => "invalid_url",
            LlmConnectionErrorCode::Timeout => "timeout",
            LlmConnectionErrorCode::Unreachable => "unreachable",
            LlmConnectionErrorCode::HttpError => "http_error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConnectionFailure {
    pub code: LlmConnectionErrorCode,
    pub status: Option<u16>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmConnectionResult {
    Ok {
        status: u16,
        model_count: Option<u32>,
    },
    Err(LlmConnectionFailure),
}

impl LlmConnectionResult {
    pub fn is_ok(&self) -> bool {
        matches!(self, LlmConnectionResult::Ok { .. })
    }

    pub fn code(&self) -> Option<LlmConnectionErrorCode> {
        match self {
            LlmConnectionResult::Ok { .. } => None,
            LlmConnectionResult::Err(failure) => Some(failure.code),
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            LlmConnectionResult::Ok { status, .. } => Some(*status),
            LlmConnectionResult::Err(failure) => failure.status,
        }
    }

    pub fn message(&self) -> Option<&str> {
        match self {
            LlmConnectionResult::Ok { .. } => None,
            LlmConnectionResult::Err(failure) => Some(&failure.message),
        }
    }
}

pub trait LlmHttpClient: Send + Sync {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError>;
}

pub struct ReqwestLlmClient {
    client: reqwest::blocking::Client,
}

impl Default for ReqwestLlmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ReqwestLlmClient {
    pub fn new() -> Self {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self { client }
    }
}

impl LlmHttpClient for ReqwestLlmClient {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let mut request = self.client.get(url).timeout(timeout);
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }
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
    HttpError::new(HttpErrorKind::Unreachable, &message)
}

#[derive(Clone)]
pub struct LlmConnectionOptions {
    pub url_base: String,
    pub api_key: Option<String>,
    pub timeout_ms: Option<u64>,
    pub client: Option<Arc<dyn LlmHttpClient>>,
}

impl LlmConnectionOptions {
    pub fn new(url_base: impl Into<String>) -> Self {
        Self {
            url_base: url_base.into(),
            api_key: None,
            timeout_ms: None,
            client: None,
        }
    }

    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = Some(timeout_ms);
        self
    }

    pub fn with_client(mut self, client: Arc<dyn LlmHttpClient>) -> Self {
        self.client = Some(client);
        self
    }
}

pub fn is_valid_llm_base(value: &str) -> bool {
    if value != value.trim() {
        return false;
    }
    let Ok(parsed) = Url::parse(value) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    match parsed.host_str() {
        Some(host) if !host.is_empty() => {}
        _ => return false,
    }
    parsed.query().is_none() && parsed.fragment().is_none()
}

fn invalid_url(message: &str) -> LlmConnectionResult {
    LlmConnectionResult::Err(LlmConnectionFailure {
        code: LlmConnectionErrorCode::InvalidUrl,
        status: None,
        message: message.to_string(),
    })
}

fn non_empty(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn redact_key(message: &str, api_key: Option<&str>) -> String {
    match api_key {
        Some(key) => redact_secrets(message, std::slice::from_ref(&key)),
        None => redact_secrets(message, &[] as &[&str]),
    }
}

fn test_llm_connection_blocking(options: &LlmConnectionOptions) -> LlmConnectionResult {
    let url_base = options.url_base.trim().trim_end_matches('/');
    if url_base.is_empty() {
        return invalid_url("the provider address is empty");
    }
    let parsed = match Url::parse(url_base) {
        Ok(parsed) => parsed,
        Err(_) => return invalid_url("the provider address is not a valid URL"),
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return invalid_url("the provider address must use http or https");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return invalid_url("the provider address must not contain credentials");
    }
    let api_key = non_empty(options.api_key.as_deref());
    let timeout_ms = match options.timeout_ms {
        Some(value) if value > 0 => value,
        _ => LLM_TEST_TIMEOUT_MS,
    };
    let mut headers: Vec<(String, String)> =
        vec![("Accept".to_string(), "application/json".to_string())];
    if let Some(key) = &api_key {
        headers.push(("Authorization".to_string(), format!("Bearer {key}")));
    }
    let client: Arc<dyn LlmHttpClient> = match &options.client {
        Some(client) => client.clone(),
        None => Arc::new(ReqwestLlmClient::new()),
    };
    let url = format!("{url_base}/models");
    let response = match client.get(&url, &headers, Duration::from_millis(timeout_ms)) {
        Ok(response) => response,
        Err(error) => {
            if error.kind == HttpErrorKind::Timeout {
                return LlmConnectionResult::Err(LlmConnectionFailure {
                    code: LlmConnectionErrorCode::Timeout,
                    status: None,
                    message: format!("connection test timed out after {timeout_ms} ms"),
                });
            }
            return LlmConnectionResult::Err(LlmConnectionFailure {
                code: LlmConnectionErrorCode::Unreachable,
                status: None,
                message: format!(
                    "could not reach the provider: {}",
                    redact_key(&error.message, api_key.as_deref())
                ),
            });
        }
    };
    if !(200..300).contains(&response.status) {
        return LlmConnectionResult::Err(LlmConnectionFailure {
            code: LlmConnectionErrorCode::HttpError,
            status: Some(response.status),
            message: format!("provider answered HTTP {}", response.status),
        });
    }
    let mut model_count: Option<u32> = None;
    if let Ok(parsed_body) = serde_json::from_str::<Value>(&response.body)
        && let Some(data) = parsed_body.get("data").and_then(Value::as_array)
    {
        model_count = u32::try_from(data.len()).ok();
    }
    LlmConnectionResult::Ok {
        status: response.status,
        model_count,
    }
}

pub async fn test_llm_connection(options: LlmConnectionOptions) -> LlmConnectionResult {
    match tokio::task::spawn_blocking(move || test_llm_connection_blocking(&options)).await {
        Ok(result) => result,
        Err(_) => LlmConnectionResult::Err(LlmConnectionFailure {
            code: LlmConnectionErrorCode::Unreachable,
            status: None,
            message: "could not reach the provider: connection test failed".to_string(),
        }),
    }
}
