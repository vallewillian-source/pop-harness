use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use futures::stream;
use poph_types::{BaseMetrics, LlmConfig, Secret};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::{Value, json};

use super::base64;
use super::error::LlmError;
use super::limits::{LlmLimiter, LlmPermit};
use super::provider::{LlmProvider, LlmStream, validate_request};
use super::sse::SseReader;
use super::tls;
use super::types::{
    Cancellation, FinishReason, LlmEvent, Message, Part, Request, Tool, ToolCall, Usage,
};
use super::vision::{VisionSupport, parse_models_vision};

pub const OPENAI_COMPATIBLE_PROVIDER: &str = "openai_compativel";
pub const ANTIGRAVITY_PROVIDER: &str = "antigravity2api";

const MAXIMUM_WAIT: Duration = Duration::from_secs(30);

const VISION_CACHE_VALIDITY: Duration = Duration::from_secs(300);

#[derive(Clone, Debug)]
pub struct OpenAiCompatibleConfig {
    pub url_base: String,
    pub key: Secret,
    pub model: String,
    pub timeout: Duration,
    pub retries: u32,
    pub base_wait: Duration,
    pub temperature: f32,
    pub max_output_tokens: u32,
    pub model_turn_refusal: bool,
}

impl OpenAiCompatibleConfig {
    pub fn from_config(llm: &LlmConfig, key: Secret) -> Result<Self, LlmError> {
        if !poph_types::llm_provider_accepted(&llm.provider) {
            return Err(LlmError::Configuration(format!(
                "provider {} not supported; use {OPENAI_COMPATIBLE_PROVIDER} or {ANTIGRAVITY_PROVIDER} (legacy name)",
                llm.provider
            )));
        }
        if key.expose().trim().is_empty() {
            return Err(LlmError::Configuration(
                "provider API key missing".to_owned(),
            ));
        }
        let url_base = llm.url_base.trim_end_matches('/').to_owned();
        if !(url_base.starts_with("http://") || url_base.starts_with("https://")) {
            return Err(LlmError::Configuration(
                "the provider address must start with http:// or https://".to_owned(),
            ));
        }
        let parsed = reqwest::Url::parse(&url_base).map_err(|_| {
            LlmError::Configuration("the provider address is not a valid URL".to_owned())
        })?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(LlmError::Configuration(
                "the provider address must be an http:// or https:// URL with a host".to_owned(),
            ));
        }
        reqwest::header::HeaderValue::from_str(&format!("Bearer {}", key.expose())).map_err(
            |_| {
                LlmError::Configuration(
                    "the provider API key is not a valid HTTP header value".to_owned(),
                )
            },
        )?;
        Ok(Self {
            url_base,
            key,
            model: llm.model.clone(),
            timeout: Duration::from_secs(u64::from(llm.timeout_seconds)),
            retries: llm.retries,
            base_wait: Duration::from_secs(1),
            temperature: llm.temperature,
            max_output_tokens: llm.max_output_tokens,
            model_turn_refusal: llm.refuse_model_turn,
        })
    }
}

struct Inner {
    http: reqwest::Client,
    endpoint: String,
    config: OpenAiCompatibleConfig,
    limits: LlmLimiter,
    metrics: BaseMetrics,
    vision_cache: Mutex<HashMap<String, (VisionSupport, Instant)>>,
}

#[derive(Clone)]
pub struct OpenAiCompatibleClient(Arc<Inner>);

impl OpenAiCompatibleClient {
    pub fn new(
        config: OpenAiCompatibleConfig,
        limits: LlmLimiter,
        metrics: BaseMetrics,
    ) -> Result<Self, LlmError> {
        let http = build_http(None)?;
        let endpoint = format!("{}/chat/completions", config.url_base);
        Ok(Self(Arc::new(Inner {
            http,
            endpoint,
            config,
            limits,
            metrics,
            vision_cache: Mutex::new(HashMap::new()),
        })))
    }

    #[doc(hidden)]
    pub fn with_test_root(self, root_der: &[u8]) -> Result<Self, LlmError> {
        let http = build_http(Some(root_der))?;
        Ok(Self(Arc::new(Inner {
            http,
            endpoint: self.0.endpoint.clone(),
            config: self.0.config.clone(),
            limits: self.0.limits.clone(),
            metrics: self.0.metrics.clone(),
            vision_cache: Mutex::new(HashMap::new()),
        })))
    }
}

fn build_http(extra_root: Option<&[u8]>) -> Result<reqwest::Client, LlmError> {
    let mut builder = reqwest::Client::builder();
    if let Some(der) = extra_root {
        let certificate = reqwest::Certificate::from_der(der).map_err(|error| {
            LlmError::Configuration(format!("invalid trust root: {}", error.without_url()))
        })?;
        builder = builder.add_root_certificate(certificate);
    }
    builder
        .build()
        .map_err(|error| LlmError::Configuration(format!("HTTP client: {}", error.without_url())))
}

impl LlmProvider for OpenAiCompatibleClient {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(open_stream(Arc::clone(&self.0), request))
    }

    fn vision_support<'a>(&'a self, model: &'a str) -> BoxFuture<'a, VisionSupport> {
        Box::pin(query_vision_support(Arc::clone(&self.0), model))
    }
}

async fn query_vision_support(inner: Arc<Inner>, model: &str) -> VisionSupport {
    let model = model.trim();
    if model.is_empty() {
        return VisionSupport::Unknown;
    }
    if let Some(found) = cached_vision_support(&inner, model) {
        return found;
    }
    let url = format!("{}/models", inner.config.url_base.trim_end_matches('/'));
    let request = inner
        .http
        .get(&url)
        .timeout(inner.config.timeout.min(Duration::from_secs(10)))
        .header(
            AUTHORIZATION,
            format!("Bearer {}", inner.config.key.expose()),
        );
    let support = match request.send().await {
        Ok(response) if response.status().is_success() => match response.text().await {
            Ok(body) => parse_models_vision(&body, model),
            Err(_) => VisionSupport::Unknown,
        },
        Ok(_) => VisionSupport::Unknown,
        Err(_) => VisionSupport::Unknown,
    };
    if let Ok(mut cache) = inner.vision_cache.lock() {
        cache.insert(model.to_owned(), (support, Instant::now()));
    }
    tracing::debug!(
        model = %model,
        vision = ?support,
        "provider model vision support consulted"
    );
    support
}

fn cached_vision_support(inner: &Inner, model: &str) -> Option<VisionSupport> {
    let cache = inner.vision_cache.lock().ok()?;
    let (support, at) = cache.get(model)?;
    if at.elapsed() < VISION_CACHE_VALIDITY {
        Some(*support)
    } else {
        None
    }
}

async fn open_stream(inner: Arc<Inner>, request: Request) -> Result<LlmStream, LlmError> {
    validate_request(&request, inner.config.model_turn_refusal)
        .map_err(|error| inner.record_failure(error))?;
    inner.metrics.llm_calls.increment(1);

    let cancellation = request.cancellation.clone();
    let permit: LlmPermit = tokio::select! {
        biased;
        _ = cancellation.wait() => return Err(LlmError::Cancelled),
        acquired = inner.limits.acquire(request.org) => {
            acquired.map_err(|error| inner.record_failure(error))?
        }
    };

    let body = build_body(&request, &inner.config);
    let model = request
        .model
        .clone()
        .unwrap_or_else(|| inner.config.model.clone());
    let started = Instant::now();
    let response = send(&inner, &body, &cancellation)
        .await
        .map_err(|error| inner.record_failure(error))?;

    tracing::debug!(model = %model, "LLM response started to arrive");
    let state = StreamState {
        inner: Arc::clone(&inner),
        response,
        reader: SseReader::new(),
        partials: BTreeMap::new(),
        pending: VecDeque::new(),
        finish_reason: None,
        usage: None,
        closed: false,
        permit: Some(permit),
        cancellation,
        started,
        model,
        org: request.org,
    };
    Ok(Box::pin(stream::unfold(state, advance)))
}

impl Inner {
    fn record_failure(&self, error: LlmError) -> LlmError {
        if error != LlmError::Cancelled {
            self.metrics.llm_errors.increment(1);
            tracing::warn!(error = %error, "the LLM call failed");
        }
        error
    }
}

async fn send(
    inner: &Inner,
    body: &Value,
    cancellation: &Cancellation,
) -> Result<reqwest::Response, LlmError> {
    let total = inner.config.retries + 1;
    let body_text = body.to_string();
    let mut last_error = String::from("no response");

    for attempt in 1..=total {
        let sending = inner
            .http
            .post(&inner.endpoint)
            .timeout(inner.config.timeout)
            .header(
                AUTHORIZATION,
                format!("Bearer {}", inner.config.key.expose()),
            )
            .header(CONTENT_TYPE, "application/json")
            .body(body_text.clone())
            .send();

        let outcome = tokio::select! {
            biased;
            _ = cancellation.wait() => return Err(LlmError::Cancelled),
            outcome = sending => outcome,
        };

        match outcome {
            Ok(response) if response.status().is_success() => return Ok(response),
            Ok(response) => {
                let status = response.status().as_u16();
                let body = response.text().await.unwrap_or_default();
                if status == 429 || (500..=599).contains(&status) {
                    last_error = format!("HTTP {status}");
                } else {
                    return Err(LlmError::Rejected {
                        status,
                        message: summarize_error(&body, inner.config.key.expose()),
                    });
                }
            }
            Err(error) if error.is_timeout() => {
                return Err(LlmError::TimedOut {
                    seconds: inner.config.timeout.as_secs(),
                });
            }
            Err(error) => {
                if let Some(detail) = tls::tls_failure_detail(&error) {
                    return Err(LlmError::Tls(detail));
                }
                last_error = if error.is_connect() {
                    "connection refused".to_owned()
                } else {
                    "network failure".to_owned()
                };
            }
        }

        if attempt < total {
            let wait = retry_wait(inner.config.base_wait, attempt);
            tracing::info!(attempt, reason = %last_error, "new attempt on the LLM");
            let proceed = tokio::select! {
                biased;
                _ = cancellation.wait() => false,
                _ = tokio::time::sleep(wait) => true,
            };
            if !proceed {
                return Err(LlmError::Cancelled);
            }
        }
    }
    Err(LlmError::Unavailable {
        attempts: total,
        last_error,
    })
}

fn retry_wait(base: Duration, attempt: u32) -> Duration {
    let factor = 1u32 << (attempt - 1).min(10);
    base.saturating_mul(factor).min(MAXIMUM_WAIT)
}

fn summarize_error(body: &str, key: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.to_owned());
    let mut sanitized: String = message.chars().take(300).collect();
    if !key.is_empty() {
        sanitized = sanitized.replace(key, "[hidden]");
    }
    sanitized
}

pub fn build_body(request: &Request, config: &OpenAiCompatibleConfig) -> Value {
    let model = request.model.as_deref().unwrap_or(&config.model);
    let messages: Vec<Value> = request.messages.iter().map(message_json).collect();
    let temperature = request.temperature.unwrap_or(config.temperature);
    let max_tokens = request.max_tokens.unwrap_or(config.max_output_tokens);
    let mut body = json!({
        "model": model,
        "stream": true,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "messages": messages,
    });
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.iter().map(tool_json).collect());
    }
    body
}

fn message_json(message: &Message) -> Value {
    match message {
        Message::System(text) => json!({"role": "system", "content": text}),
        Message::User(parts) => {
            if let [Part::Text(text)] = parts.as_slice() {
                return json!({"role": "user", "content": text});
            }
            let content: Vec<Value> = parts.iter().map(part_json).collect();
            json!({"role": "user", "content": content})
        }
        Message::Assistant { text, calls } => {
            let mut obj = json!({"role": "assistant"});
            obj["content"] = if text.is_empty() && !calls.is_empty() {
                Value::Null
            } else {
                Value::String(text.clone())
            };
            if !calls.is_empty() {
                obj["tool_calls"] = Value::Array(
                    calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {"name": c.name, "arguments": c.arguments.to_string()},
                            })
                        })
                        .collect(),
                );
            }
            obj
        }
        Message::TransitionOutcome { id, content } => {
            json!({"role": "tool", "tool_call_id": id, "content": content})
        }
    }
}

fn part_json(part: &Part) -> Value {
    match part {
        Part::Text(text) => json!({"type": "text", "text": text}),
        Part::Image { mime, bytes } => json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{mime};base64,{}", base64::encode(bytes))},
        }),
    }
}

fn tool_json(tool: &Tool) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        },
    })
}

#[derive(Default)]
struct Partial {
    id: Option<String>,
    name: Option<String>,
    arguments: String,
}

struct StreamState {
    inner: Arc<Inner>,
    response: reqwest::Response,
    reader: SseReader,
    partials: BTreeMap<u64, Partial>,
    pending: VecDeque<Result<LlmEvent, LlmError>>,
    finish_reason: Option<FinishReason>,
    usage: Option<Usage>,
    closed: bool,
    permit: Option<LlmPermit>,
    cancellation: Cancellation,
    started: Instant,
    model: String,
    org: poph_types::OrgId,
}

async fn advance(mut e: StreamState) -> Option<(Result<LlmEvent, LlmError>, StreamState)> {
    loop {
        if let Some(item) = e.pending.pop_front() {
            if item.is_err() {
                e.closed = true;
                e.permit = None;
            }
            return Some((item, e));
        }
        if e.closed {
            return None;
        }

        let chunk = tokio::select! {
            biased;
            _ = e.cancellation.wait() => Err(LlmError::Cancelled),
            chunk = e.response.chunk() => chunk.map_err(|error| {
                if error.is_timeout() {
                    LlmError::TimedOut { seconds: e.inner.config.timeout.as_secs() }
                } else {
                    LlmError::ConnectionInterrupted("the connection dropped in the middle of the response".to_owned())
                }
            }),
        };

        match chunk {
            Err(error) => {
                e.closed = true;
                e.permit = None;
                let error = e.inner.record_failure(error);
                e.pending.push_back(Err(error));
            }
            Ok(Some(bytes)) => {
                for payload in e.reader.push(&bytes) {
                    if e.closed {
                        break;
                    }
                    process_payload(&mut e, &payload);
                }
            }
            Ok(None) => {
                for payload in e.reader.finish() {
                    if e.closed {
                        break;
                    }
                    process_payload(&mut e, &payload);
                }
                if !e.closed {
                    if e.finish_reason.is_none() {
                        let error = e.inner.record_failure(LlmError::InvalidResponse(
                            "the response ended before the end (connection closed without a finish reason)"
                                .to_owned(),
                        ));
                        e.pending.push_back(Err(error));
                        e.closed = true;
                        e.permit = None;
                    } else {
                        finish_response(&mut e);
                    }
                }
            }
        }
    }
}

fn process_payload(e: &mut StreamState, payload: &str) {
    if payload == "[DONE]" {
        finish_response(e);
        return;
    }
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        tracing::debug!("LLM stream event without valid JSON, ignored");
        return;
    };
    if !value["error"].is_null() {
        let message = value["error"]["message"]
            .as_str()
            .map(|m| summarize_error(m, e.inner.config.key.expose()))
            .unwrap_or_else(|| "error without detail".to_owned());
        let error = e.inner.record_failure(LlmError::StreamError(message));
        e.pending.push_back(Err(error));
        e.closed = true;
        e.permit = None;
        return;
    }
    if let Some(usage) = value.get("usage").filter(|u| !u.is_null()) {
        e.usage = Some(Usage {
            input: usage["prompt_tokens"].as_u64().unwrap_or(0),
            output: usage["completion_tokens"].as_u64().unwrap_or(0),
        });
    }
    let choice = &value["choices"][0];
    let delta = &choice["delta"];
    if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
        e.pending.push_back(Ok(LlmEvent::Text(text.to_owned())));
    }
    if let Some(calls) = delta["tool_calls"].as_array() {
        for call in calls {
            let index = call["index"].as_u64().unwrap_or(0);
            let partial = e.partials.entry(index).or_default();
            if let Some(id) = call["id"].as_str().filter(|s| !s.is_empty()) {
                partial.id = Some(id.to_owned());
            }
            if let Some(name) = call["function"]["name"].as_str().filter(|s| !s.is_empty()) {
                partial.name = Some(name.to_owned());
            }
            if let Some(chunk) = call["function"]["arguments"].as_str() {
                partial.arguments.push_str(chunk);
            }
        }
    }
    if let Some(reason) = choice["finish_reason"].as_str() {
        e.finish_reason = Some(match reason {
            "stop" => FinishReason::Completed,
            "tool_calls" | "function_call" => FinishReason::ToolCalls,
            "length" => FinishReason::TokenLimit,
            other => FinishReason::Other(other.to_owned()),
        });
    }
}

fn finish_response(e: &mut StreamState) {
    if e.closed {
        return;
    }
    e.closed = true;
    e.permit = None;

    let partials = std::mem::take(&mut e.partials);
    let mut total_tools = 0usize;
    for (index, partial) in partials {
        let Some(name) = partial.name else {
            let error = e.inner.record_failure(LlmError::InvalidResponse(
                "tool call without a name".to_owned(),
            ));
            e.pending.push_back(Err(error));
            return;
        };
        let arguments = if partial.arguments.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str::<Value>(&partial.arguments) {
                Ok(value) => value,
                Err(_) => {
                    let error = e.inner.record_failure(LlmError::InvalidResponse(format!(
                        "arguments of tool {name} are not valid JSON"
                    )));
                    e.pending.push_back(Err(error));
                    return;
                }
            }
        };
        let id = partial.id.unwrap_or_else(|| format!("chamada_{index}"));
        total_tools += 1;
        e.pending.push_back(Ok(LlmEvent::Tool(ToolCall {
            id,
            name,
            arguments,
        })));
    }

    if let Some(usage) = e.usage {
        e.inner.metrics.tokens_total.increment(usage.total());
        e.pending.push_back(Ok(LlmEvent::Usage(usage)));
    }
    let reason = match e.finish_reason.take() {
        Some(reason) => reason,
        None if total_tools > 0 => FinishReason::ToolCalls,
        None => FinishReason::Completed,
    };
    e.pending.push_back(Ok(LlmEvent::End(reason)));

    tracing::info!(
        org = %e.org,
        model = %e.model,
        tools = total_tools,
        duration_ms = e.started.elapsed().as_millis() as u64,
        "LLM response finished"
    );
}

#[cfg(test)]
mod tests {
    use poph_types::OrgId;

    use super::*;

    fn config(url: &str, key: &str) -> Result<OpenAiCompatibleConfig, LlmError> {
        let llm = LlmConfig {
            provider: OPENAI_COMPATIBLE_PROVIDER.to_owned(),
            url_base: url.to_owned(),
            api_key_env: "LLM_API_KEY".to_owned(),
            refuse_model_turn: true,
            model: "example-model".to_owned(),
            timeout_seconds: 10,
            retries: 2,
            concurrent_calls: 4,
            temperature: 0.0,
            max_output_tokens: 512,
            vision: poph_types::VisionMode::Auto,
        };
        OpenAiCompatibleConfig::from_config(&llm, Secret::new(key.to_owned()))
    }

    #[test]
    fn accepts_https_rejects_invalid_address_and_empty_key() {
        let https = config("https://example.test/v1", "k").expect("https accepted");
        assert_eq!(https.url_base, "https://example.test/v1");
        let missing_scheme = config("example.test/v1", "k").unwrap_err();
        assert!(
            matches!(missing_scheme, LlmError::Configuration(m) if m.contains("http:// or https://"))
        );
        assert!(config("http://127.0.0.1:9000/v1/", "").is_err());
        let llm = LlmConfig {
            provider: "other".to_owned(),
            url_base: "http://127.0.0.1:9000/v1".to_owned(),
            api_key_env: "LLM_API_KEY".to_owned(),
            refuse_model_turn: true,
            model: "example-model".to_owned(),
            timeout_seconds: 10,
            retries: 0,
            concurrent_calls: 1,
            temperature: 0.0,
            max_output_tokens: 1,
            vision: poph_types::VisionMode::Auto,
        };
        let bad_host = config("http://bad host/v1", "k").expect_err("bad host refused");
        assert!(
            matches!(bad_host, LlmError::Configuration(ref m) if m.contains("not a valid URL")),
            "{bad_host}"
        );
        let newline_key = config("https://example.test/v1", "key\nwith-newline")
            .expect_err("newline key refused");
        assert!(
            matches!(newline_key, LlmError::Configuration(ref m) if m.contains("HTTP header value")),
            "{newline_key}"
        );
        assert!(!newline_key.to_string().contains("with-newline"));
        let error = OpenAiCompatibleConfig::from_config(&llm, Secret::new("k".into()))
            .expect_err("unknown provider refused")
            .to_string();
        let compatible = error
            .find(OPENAI_COMPATIBLE_PROVIDER)
            .expect("compatible listed");
        let legacy = error.find(ANTIGRAVITY_PROVIDER).expect("legacy listed");
        assert!(compatible < legacy, "{error}");
        assert!(error.contains("legacy name"), "{error}");
    }

    #[test]
    fn builds_body_with_image_tool_and_requested_model() {
        let cfg = config("http://127.0.0.1:9000/v1", "test-secret").expect("config");
        let mut request = Request::new(
            OrgId::generate(),
            vec![
                Message::System("instructions".into()),
                Message::User(vec![
                    Part::Text("what is in the photo?".into()),
                    Part::Image {
                        mime: "image/png".into(),
                        bytes: b"foo".to_vec(),
                    },
                ]),
            ],
        );
        request.model = Some("other-model".into());
        request.tools = vec![Tool {
            name: "search".into(),
            description: "search".into(),
            parameters: json!({"type": "object"}),
        }];
        let body = build_body(&request, &cfg);
        assert_eq!(body["model"], "other-model");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][0]["role"], "system");
        let parts = &body["messages"][1]["content"];
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,Zm9v");
        assert_eq!(body["tools"][0]["function"]["name"], "search");
        assert!(!body.to_string().contains("test-secret"));
    }

    #[test]
    fn wait_doubles_with_a_cap() {
        let base = Duration::from_secs(1);
        assert_eq!(retry_wait(base, 1), Duration::from_secs(1));
        assert_eq!(retry_wait(base, 2), Duration::from_secs(2));
        assert_eq!(retry_wait(base, 3), Duration::from_secs(4));
        assert_eq!(retry_wait(base, 30), MAXIMUM_WAIT);
    }

    #[test]
    fn provider_error_does_not_echo_key() {
        let body = r#"{"error":{"message":"invalid key: abc-123-secret"}}"#;
        let text = summarize_error(body, "abc-123-secret");
        assert!(!text.contains("abc-123-secret"));
        assert!(text.contains("[hidden]"));
    }
}
