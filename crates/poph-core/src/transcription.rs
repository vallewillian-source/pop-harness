use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_types::Secret;
use poph_types::config::TranscriptionConfig;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};
use thiserror::Error;

use super::llm::{base64, tls};

pub const TRANSCRIPTION_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TranscriptionError {
    #[error("invalid transcription configuration: {0}")]
    Configuration(String),

    #[error("audio type not accepted for transcription: {0}")]
    UnsupportedFormat(String),

    #[error("the provider refused the transcription (HTTP {status}): {message}")]
    Rejected { status: u16, message: String },

    #[error("the transcription request went past {seconds} s")]
    TimedOut { seconds: u64 },

    #[error("the connection to the transcription provider failed: {0}")]
    Network(String),

    #[error("provider response outside the expected format: {0}")]
    InvalidResponse(String),
}

impl TranscriptionError {
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Rejected { status, .. } => *status == 429 || (500..=599).contains(status),
            Self::TimedOut { .. } | Self::Network(_) => true,
            Self::Configuration(_) | Self::UnsupportedFormat(_) | Self::InvalidResponse(_) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transcription {
    pub text: String,
    pub language: Option<String>,
    pub seconds: Option<f64>,
    pub cost_micros: Option<u64>,
}

impl Transcription {
    pub fn empty() -> Self {
        Self {
            text: String::new(),
            language: None,
            seconds: None,
            cost_micros: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct TranscriptionClientConfig {
    pub url_base: String,
    pub key: Secret,
    pub model: String,
    pub language: String,
    pub zero_data_retention: bool,
    pub timeout: Duration,
}

impl TranscriptionClientConfig {
    pub fn from_config(
        config: &TranscriptionConfig,
        key: Secret,
    ) -> Result<Self, TranscriptionError> {
        Ok(Self {
            url_base: config.url_base.trim().trim_end_matches('/').to_owned(),
            key,
            model: config.model.trim().to_owned(),
            language: config.language.trim().to_owned(),
            zero_data_retention: config.zero_data_retention,
            timeout: TRANSCRIPTION_TIMEOUT,
        })
    }
}

#[derive(Clone)]
pub struct TranscriptionClient(Arc<Inner>);

struct Inner {
    http: reqwest::Client,
    endpoint: String,
    key: Secret,
    model: String,
    language: String,
    zero_data_retention: bool,
    timeout: Duration,
}

pub fn key_from_environment(config: &TranscriptionConfig) -> Option<Secret> {
    std::env::var(&config.key_env)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(Secret::new)
}

pub fn format_for_mime(mime: &str) -> Option<&'static str> {
    let base = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "audio/ogg" | "audio/opus" | "audio/vorbis" | "application/ogg" => Some("ogg"),
        "audio/mpeg" | "audio/mp3" | "audio/mpeg3" | "audio/x-mpeg" => Some("mp3"),
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "audio/mp4a-latm" => Some("m4a"),
        "audio/aac" | "audio/x-aac" | "audio/aacp" => Some("aac"),
        "audio/wav" | "audio/x-wav" | "audio/wave" | "audio/vnd.wave" => Some("wav"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/webm" | "video/webm" => Some("webm"),
        _ => None,
    }
}

impl TranscriptionClient {
    pub fn new(config: TranscriptionClientConfig) -> Result<Self, TranscriptionError> {
        let url_base = config.url_base.trim().trim_end_matches('/').to_owned();
        if !(url_base.starts_with("http://") || url_base.starts_with("https://")) {
            return Err(TranscriptionError::Configuration(
                "the transcription address must start with http:// or https://".to_owned(),
            ));
        }
        let model = config.model.trim().to_owned();
        if model.is_empty() {
            return Err(TranscriptionError::Configuration(
                "the transcription model cannot be empty".to_owned(),
            ));
        }
        let key = Secret::new(config.key.expose().trim().to_owned());
        if key.expose().is_empty() {
            return Err(TranscriptionError::Configuration(
                "the transcription provider key is missing".to_owned(),
            ));
        }
        if config.timeout.is_zero() {
            return Err(TranscriptionError::Configuration(
                "the transcription timeout must be greater than zero".to_owned(),
            ));
        }
        let http = reqwest::Client::builder().build().map_err(|error| {
            TranscriptionError::Configuration(format!("HTTP client: {}", error.without_url()))
        })?;
        Ok(Self(Arc::new(Inner {
            http,
            endpoint: format!("{url_base}/audio/transcriptions"),
            key,
            model,
            language: config.language.trim().to_owned(),
            zero_data_retention: config.zero_data_retention,
            timeout: config.timeout,
        })))
    }

    pub fn from_config(
        config: &TranscriptionConfig,
        key: Secret,
    ) -> Result<Self, TranscriptionError> {
        let client_config = TranscriptionClientConfig::from_config(config, key)?;
        Self::new(client_config)
    }

    pub fn model(&self) -> &str {
        &self.0.model
    }

    pub fn from_environment(config: &TranscriptionConfig) -> Result<Self, TranscriptionError> {
        let key = key_from_environment(config).ok_or_else(|| {
            TranscriptionError::Configuration(format!(
                "provider key missing: set {} in the environment",
                config.key_env
            ))
        })?;
        Self::from_config(config, key)
    }

    pub async fn transcribe(
        &self,
        audio: &[u8],
        mime: &str,
    ) -> Result<Transcription, TranscriptionError> {
        let format = format_for_mime(mime)
            .ok_or_else(|| TranscriptionError::UnsupportedFormat(mime.trim().to_owned()))?;
        let body = build_body(
            &self.0.model,
            &self.0.language,
            self.0.zero_data_retention,
            audio,
            format,
        );
        let started = Instant::now();
        let outcome = tokio::time::timeout(self.0.timeout, async {
            let response = self
                .0
                .http
                .post(&self.0.endpoint)
                .header(AUTHORIZATION, format!("Bearer {}", self.0.key.expose()))
                .header(CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await?;
            let status = response.status();
            let body = response.text().await?;
            Ok::<_, reqwest::Error>((status, body))
        })
        .await;
        let elapsed_ms = started.elapsed().as_millis() as u64;

        let (status, body) = match outcome {
            Err(_) => {
                tracing::warn!(
                    model = %self.0.model,
                    timeout_seconds = self.0.timeout.as_secs(),
                    "transcription request timed out"
                );
                return Err(TranscriptionError::TimedOut {
                    seconds: self.0.timeout.as_secs(),
                });
            }
            Ok(Err(error)) => {
                let detail = classify_network(&error);
                tracing::warn!(
                    model = %self.0.model,
                    duration_ms = elapsed_ms,
                    reason = %detail,
                    "transcription request failed"
                );
                return Err(detail);
            }
            Ok(Ok(response)) => response,
        };

        let status_code = status.as_u16();
        if !status.is_success() {
            let message = summarize_error(&body, self.0.key.expose());
            tracing::warn!(
                model = %self.0.model,
                status = status_code,
                duration_ms = elapsed_ms,
                "transcription request refused"
            );
            return Err(TranscriptionError::Rejected {
                status: status_code,
                message,
            });
        }
        let transcription = parse_response(&body)?;
        tracing::debug!(
            model = %self.0.model,
            status = status_code,
            duration_ms = elapsed_ms,
            text_chars = transcription.text.chars().count(),
            seconds = transcription.seconds,
            cost_micros = transcription.cost_micros,
            "transcription response received"
        );
        Ok(transcription)
    }
}

fn classify_network(error: &reqwest::Error) -> TranscriptionError {
    if error.is_timeout() {
        return TranscriptionError::TimedOut { seconds: 0 };
    }
    if let Some(detail) = tls::tls_failure_detail(error) {
        return TranscriptionError::Network(format!("TLS failure: {detail}"));
    }
    if error.is_connect() {
        return TranscriptionError::Network("connection failed".to_owned());
    }
    TranscriptionError::Network("network failure".to_owned())
}

fn build_body(
    model: &str,
    language: &str,
    zero_data_retention: bool,
    audio: &[u8],
    format: &str,
) -> String {
    let mut body = json!({
        "model": model,
        "input_audio": {
            "data": base64::encode(audio),
            "format": format,
        },
    });
    if !language.is_empty() {
        body["language"] = Value::String(language.to_owned());
    }
    if zero_data_retention {
        body["provider"] = json!({"zdr": true});
    }
    body.to_string()
}

fn parse_response(body: &str) -> Result<Transcription, TranscriptionError> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Ok(Transcription::empty());
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|_| {
        TranscriptionError::InvalidResponse("the response is not valid JSON".to_owned())
    })?;
    let text = lookup(&value, "text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    let language = lookup(&value, "language")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .map(str::to_owned);
    let seconds = lookup(&value, "seconds")
        .or_else(|| lookup(&value, "duration"))
        .and_then(as_f64);
    let cost_micros = match lookup(&value, "cost_micros").and_then(as_u64) {
        Some(micros) => Some(micros),
        None => lookup(&value, "cost")
            .and_then(as_f64)
            .map(|dollars| (dollars * 1_000_000.0).round() as u64),
    };
    Ok(Transcription {
        text,
        language,
        seconds,
        cost_micros,
    })
}

fn lookup<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value
        .get(key)
        .or_else(|| value.get("usage").and_then(|usage| usage.get(key)))
}

fn as_f64(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }?;
    (number.is_finite() && number >= 0.0).then_some(number)
}

fn as_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64().or_else(|| {
            number
                .as_f64()
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map(|value| value.round() as u64)
        }),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn summarize_error(body: &str, key: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| {
            value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| body.to_owned());
    let mut sanitized: String = message.chars().take(300).collect();
    if !key.is_empty() {
        sanitized = sanitized.replace(key, "[hidden]");
    }
    sanitized.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_mimes_to_provider_formats() {
        for (mime, expected) in [
            ("audio/ogg", "ogg"),
            ("audio/ogg; codecs=opus", "ogg"),
            ("audio/opus", "ogg"),
            ("audio/mpeg", "mp3"),
            ("audio/mp3", "mp3"),
            ("audio/mp4", "m4a"),
            ("audio/x-m4a", "m4a"),
            ("audio/aac", "aac"),
            ("audio/wav", "wav"),
            ("audio/x-wav", "wav"),
            ("audio/flac", "flac"),
            ("audio/webm", "webm"),
        ] {
            assert_eq!(format_for_mime(mime), Some(expected), "{mime}");
        }
        assert_eq!(format_for_mime("audio/amr"), None);
        assert_eq!(format_for_mime("image/png"), None);
        assert_eq!(format_for_mime(""), None);
    }

    #[test]
    fn parses_empty_and_missing_text_as_empty_transcription() {
        for body in ["", "   ", "{}", r#"{"text":""}"#, r#"{"text":null}"#] {
            let result = parse_response(body).expect("empty transcription");
            assert!(result.text.is_empty(), "{body}");
            assert!(result.is_empty());
        }
    }

    #[test]
    fn parses_text_language_seconds_and_cost_in_micros() {
        let result = parse_response(
            r#"{"text":" Oi, tudo bem? ","language":"pt","usage":{"seconds":4.2,"cost":0.000042}}"#,
        )
        .expect("parsed");
        assert_eq!(result.text, "Oi, tudo bem?");
        assert_eq!(result.language.as_deref(), Some("pt"));
        assert_eq!(result.seconds, Some(4.2));
        assert_eq!(result.cost_micros, Some(42));
        let nested = parse_response(
            r#"{"text":"hello","usage":{"language":"en","seconds":"2.5","cost_micros":70}}"#,
        )
        .expect("parsed");
        assert_eq!(nested.language.as_deref(), Some("en"));
        assert_eq!(nested.seconds, Some(2.5));
        assert_eq!(nested.cost_micros, Some(70));
    }

    #[test]
    fn invalid_json_is_an_invalid_response_without_repeating_the_body() {
        let error = parse_response("not json with secret text").expect_err("invalid");
        assert!(!error.is_retryable());
        assert!(!error.to_string().contains("secret text"));
        assert!(!format!("{error:?}").contains("secret text"));
    }

    #[test]
    fn error_classification_matches_the_provider_status() {
        for status in [429, 500, 502, 503, 599] {
            assert!(
                TranscriptionError::Rejected {
                    status,
                    message: String::new(),
                }
                .is_retryable(),
                "{status}"
            );
        }
        for status in [400, 401, 402, 403, 404, 422] {
            assert!(
                !TranscriptionError::Rejected {
                    status,
                    message: String::new(),
                }
                .is_retryable(),
                "{status}"
            );
        }
        assert!(TranscriptionError::Network("x".into()).is_retryable());
        assert!(TranscriptionError::TimedOut { seconds: 60 }.is_retryable());
        assert!(!TranscriptionError::Configuration("x".into()).is_retryable());
        assert!(!TranscriptionError::UnsupportedFormat("audio/amr".into()).is_retryable());
        assert!(!TranscriptionError::InvalidResponse("x".into()).is_retryable());
    }

    #[test]
    fn body_carries_audio_language_and_zero_data_retention() {
        let body: Value = serde_json::from_str(&build_body(
            "openai/whisper-large-v3-turbo",
            "pt",
            true,
            b"abc",
            "ogg",
        ))
        .expect("json");
        assert_eq!(body["model"], "openai/whisper-large-v3-turbo");
        assert_eq!(body["input_audio"]["data"], "YWJj");
        assert_eq!(body["input_audio"]["format"], "ogg");
        assert_eq!(body["language"], "pt");
        assert_eq!(body["provider"]["zdr"], true);

        let minimal: Value = serde_json::from_str(&build_body(
            "openai/whisper-large-v3-turbo",
            "",
            false,
            b"abc",
            "wav",
        ))
        .expect("json");
        assert!(minimal.get("language").is_none());
        assert!(minimal.get("provider").is_none());
    }

    #[test]
    fn provider_error_does_not_echo_the_key() {
        let text = summarize_error(
            r#"{"error":{"message":"invalid key abc-123-secret"}}"#,
            "abc-123-secret",
        );
        assert!(!text.contains("abc-123-secret"));
        assert!(text.contains("[hidden]"));
    }
}
