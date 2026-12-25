use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::extract::rejection::{BytesRejection, JsonRejection};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use poph_types::Secret;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::ApiError;
use crate::instance_settings::{
    EffectiveModel, InstanceModelView, InstanceSettings, ModelSettingsInput, ModelSource,
    SavedModel, SettingsError,
};
use crate::state::ServerState;

pub const BODY_LIMIT: usize = 16 * 1024;

const TEST_TIMEOUT: Duration = Duration::from_secs(10);
const TEST_RESPONSE_LIMIT: usize = 1024 * 1024;
const TEST_MAX_TOKENS: u32 = 256;
const TOOL_NAME: &str = "ping";

const MSG_OK_WITH_TOOL: &str = "The model answered and can use tools.";
const MSG_OK_WITHOUT_TOOL: &str = "The model answered but did not call the tool. Lookups in the knowledge base may fail. Try another model.";
const MSG_NO_CONNECTION: &str =
    "No answer from this address. From a container, 127.0.0.1 is the container itself.";
const MSG_KEY_REFUSED: &str = "The provider refused the API key. Check the key and try again.";
const MSG_MODEL_NOT_FOUND: &str =
    "The provider did not find this model. Check the model name and try again.";
const MSG_INVALID_CONFIGURATION: &str =
    "The model settings are not valid. Check the address, the model and the key.";
const MSG_PROVIDER_ERROR: &str =
    "The provider answered with an unexpected status. Check the provider and try again.";
const MSG_INVALID_RESPONSE: &str = "The provider answered with something this test could not read.";

#[doc = " Where a field of the effective instance model settings comes from."]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModelSourceJson {
    Default,
    Saved,
    File,
    Environment,
}

impl From<ModelSource> for ModelSourceJson {
    fn from(source: ModelSource) -> Self {
        match source {
            ModelSource::Default => Self::Default,
            ModelSource::Saved => Self::Saved,
            ModelSource::File => Self::File,
            ModelSource::Environment => Self::Environment,
        }
    }
}

#[doc = " Effective model settings of the instance, with the origin and read-only flag of each field."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct EffectiveModelJson {
    #[doc = " Provider base address in effect."]
    pub url_base: String,
    #[doc = " Model name in effect."]
    pub model: String,
    #[doc = " True when an environment key or a saved key exists; never the value, a prefix or a mask."]
    pub has_key: bool,
    #[doc = " Origin of `url_base`: default, saved, file or environment."]
    pub url_base_source: ModelSourceJson,
    #[doc = " Origin of `model`: default, saved, file or environment."]
    pub model_source: ModelSourceJson,
    #[doc = " Origin of the key: default, saved, file or environment."]
    pub key_source: ModelSourceJson,
    #[doc = " True when `url_base` comes from poph.toml or an environment variable."]
    pub url_base_read_only: bool,
    #[doc = " True when `model` comes from poph.toml or an environment variable."]
    pub model_read_only: bool,
    #[doc = " True when the key comes from the environment variable named by `llm.key_env`."]
    pub key_read_only: bool,
}

#[doc = " Saved model settings of `managed.json`, including the pending candidate while a reload is applying."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SavedModelJson {
    #[doc = " Saved provider base address; empty when nothing is saved."]
    pub url_base: String,
    #[doc = " Saved model name; empty when nothing is saved."]
    pub model: String,
    #[doc = " True when a saved key exists; never the value."]
    pub has_key: bool,
}

#[doc = " State of the in-process reload of the managed settings."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InstanceReloadJson {
    #[doc = " `idle`, `applying`, `applied` or `reverted`."]
    pub state: String,
    #[doc = " Generation of the last save, pending reload or finished reload; `0` when idle."]
    pub generation: u64,
    #[doc = " Sanitized reason when the reload was reverted; never a key or provider body."]
    pub reason: Option<String>,
}

#[doc = " Effective instance model settings and reload state. The key value is never part of this response."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct InstanceModelJson {
    #[doc = " Effective values, origins and read-only flags."]
    pub effective: EffectiveModelJson,
    #[doc = " Saved settings (or the pending candidate while applying)."]
    pub saved: SavedModelJson,
    #[doc = " State of the in-process reload."]
    pub reload: InstanceReloadJson,
}

#[doc = " Body of `PUT /admin/v1/instance/model`."]
#[derive(Clone, Deserialize, ToSchema)]
pub struct ModelSettingsBody {
    #[doc = " Provider base address (`http://` or `https://`). Required; when read-only it must equal the effective value."]
    pub url_base: String,
    #[doc = " Model name. Required; when read-only it must equal the effective value."]
    pub model: String,
    #[doc = " Provider API key. Omitted or `null` keeps the saved key; an empty or blank string clears the saved key; any other value replaces it. Never returned, logged or audited."]
    #[serde(default)]
    pub api_key: Option<String>,
}

#[doc = " Body of `POST /admin/v1/instance/model/test`. Every field is optional; an absent field uses the effective setting."]
#[derive(Clone, Default, Deserialize, ToSchema)]
pub struct ModelTestBody {
    #[doc = " Candidate provider base address; absent uses the effective value."]
    #[serde(default)]
    pub url_base: Option<String>,
    #[doc = " Candidate model name; absent uses the effective value."]
    #[serde(default)]
    pub model: Option<String>,
    #[doc = " Candidate API key: absent uses the effective key, an empty or blank string sends no key, any other value is sent as the candidate key. Never returned or logged."]
    #[serde(default)]
    pub api_key: Option<String>,
}

#[doc = " Result of the provider test, with a stable state code and safe detail; the provider body is never returned."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ModelTestJson {
    #[doc = " Stable state code: `ok_with_tool`, `ok_without_tool`, `no_connection`, `key_refused`, `model_not_found`, `invalid_configuration`, `provider_error` or `invalid_response`."]
    pub state: String,
    #[doc = " Message in English for the state."]
    pub message: String,
    #[doc = " True when the model answered with a tool call."]
    pub tool_called: bool,
    #[doc = " HTTP status answered by the provider when one was received; never the provider body."]
    pub http_status: Option<u16>,
    #[doc = " Safe detail about the outcome; never the provider body, the URL or the key."]
    pub detail: Option<String>,
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/instance/model", get(show).put(update))
        .route("/admin/v1/instance/model/test", post(test_connection))
        .layer(axum::extract::DefaultBodyLimit::max(BODY_LIMIT))
}

#[doc = " `GET /admin/v1/instance/model` — effective model settings of the instance, origin and read-only flags per field, whether a key exists (never its value) and the reload state. Requires a platform identity and managed mode."]
#[utoipa::path(
    get,
    path = "/admin/v1/instance/model",
    tag = "instance",
    operation_id = "instance_model_show",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Effective instance model settings, sources, read-only flags and reload state", body = InstanceModelJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token or insufficient level (requires a platform identity)", body = crate::error::ErrorResponse),
        (status = 409, description = "Server not running in managed mode (`managed_mode_required`)", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
) -> Result<Json<InstanceModelJson>, ApiError> {
    identity.require_global()?;
    let settings = require_settings(&state)?;
    Ok(Json(instance_view(settings)))
}

#[doc = " `PUT /admin/v1/instance/model` — saves the model settings through the managed settings layer (encrypted key in `managed.json`) and requests the in-process reload. Read-only fields cannot be changed; the key is never returned, logged or audited."]
#[utoipa::path(
    put,
    path = "/admin/v1/instance/model",
    tag = "instance",
    operation_id = "instance_model_update",
    security(("bearer" = [])),
    request_body = ModelSettingsBody,
    responses(
        (status = 200, description = "Settings accepted; the response carries the effective view and the reload state (applying until the server finishes reloading)", body = InstanceModelJson),
        (status = 400, description = "Invalid value (validation_error: URL, model, key header)", body = crate::error::ErrorResponse),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token or insufficient level (requires a platform identity)", body = crate::error::ErrorResponse),
        (status = 409, description = "Read-only field (`read_only_field`), reload in progress (`reload_in_progress`) or server not in managed mode (`managed_mode_required`)", body = crate::error::ErrorResponse),
        (status = 413, description = "Body above 16 KiB", body = crate::error::ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    body: Result<Json<ModelSettingsBody>, JsonRejection>,
) -> Result<Json<InstanceModelJson>, ApiError> {
    identity.require_global()?;
    let settings = require_settings(&state)?;
    let body = json_body(body)?;
    let view = settings.view();
    reject_read_only(&view.effective, &body)?;
    let url_base = body.url_base.trim();
    let model = body.model.trim();
    if url_base.is_empty() {
        return Err(ApiError::validation("url_base", "must not be empty"));
    }
    if model.is_empty() {
        return Err(ApiError::validation("model", "must not be empty"));
    }
    let new_key = body
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(key) = new_key {
        reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| ApiError::validation("api_key", "not a valid HTTP header value"))?;
    }
    let candidate = SavedModel {
        url_base: url_base.to_owned(),
        model: model.to_owned(),
        encrypted_key: None,
    };
    settings
        .resolve(Some(&candidate))
        .map_err(resolve_validation_error)?;
    let generation = settings
        .save_model(ModelSettingsInput {
            url_base: body.url_base,
            model: body.model,
            api_key: body.api_key.map(Secret::new),
        })
        .map_err(settings_error)?;
    tracing::info!(
        target: "poph_server::instance_model",
        generation,
        "instance model settings saved; reload requested"
    );
    super::audit::register(
        &state,
        &identity,
        None,
        "update",
        "instance_model",
        generation.to_string(),
    )?;
    Ok(Json(instance_view(settings)))
}

#[doc = " `POST /admin/v1/instance/model/test` — sends one short OpenAI-compatible request with a tool definition to the candidate settings (or the effective settings when the body is empty) and returns a stable state. Internal addresses are allowed; redirects are never followed; the request has a 10 s timeout; the provider error body is never returned."]
#[utoipa::path(
    post,
    path = "/admin/v1/instance/model/test",
    tag = "instance",
    operation_id = "instance_model_test",
    security(("bearer" = [])),
    request_body = ModelTestBody,
    responses(
        (status = 200, description = "Provider test state and safe detail (`ok_with_tool`, `ok_without_tool`, `no_connection`, `key_refused`, `model_not_found`, `invalid_configuration`, `provider_error`, `invalid_response`)", body = ModelTestJson),
        (status = 400, description = "Invalid JSON body (`invalid_request`)", body = crate::error::ErrorResponse),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token or insufficient level (requires a platform identity)", body = crate::error::ErrorResponse),
        (status = 409, description = "Server not running in managed mode (`managed_mode_required`)", body = crate::error::ErrorResponse),
        (status = 413, description = "Body above 16 KiB", body = crate::error::ErrorResponse)
    )
)]
pub async fn test_connection(
    State(state): State<ServerState>,
    identity: Identity,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<ModelTestJson>, ApiError> {
    identity.require_global()?;
    let settings = require_settings(&state)?;
    let raw = match body {
        Ok(bytes) => bytes,
        Err(rejection) => {
            let status = rejection.into_response().status();
            let status = if status == StatusCode::PAYLOAD_TOO_LARGE {
                StatusCode::PAYLOAD_TOO_LARGE
            } else {
                StatusCode::BAD_REQUEST
            };
            return Err(ApiError::new(
                status,
                "invalid_request",
                "could not read the request body",
            ));
        }
    };
    let candidate = if raw.iter().all(|byte| byte.is_ascii_whitespace()) {
        ModelTestBody::default()
    } else {
        serde_json::from_slice::<ModelTestBody>(&raw)
            .map_err(|_| ApiError::invalid("the request body is not valid JSON for this route"))?
    };
    let result = run_probe_test(settings, candidate).await;
    super::audit::register(
        &state,
        &identity,
        None,
        "test",
        "instance_model",
        result.state.clone(),
    )?;
    Ok(Json(result))
}

fn require_settings(state: &ServerState) -> Result<&InstanceSettings, ApiError> {
    state.instance_settings().ok_or_else(|| {
        ApiError::new(
            StatusCode::CONFLICT,
            "managed_mode_required",
            "the instance model settings are available only in managed mode",
        )
    })
}

fn instance_view(settings: &InstanceSettings) -> InstanceModelJson {
    let pending = settings.pending_reload();
    let InstanceModelView {
        effective,
        saved,
        last_reload,
    } = settings.view();
    let reload = match pending {
        Some(pending) => InstanceReloadJson {
            state: "applying".to_owned(),
            generation: pending.generation,
            reason: None,
        },
        None => match last_reload {
            Some(status) => InstanceReloadJson {
                state: if status.applied {
                    "applied"
                } else {
                    "reverted"
                }
                .to_owned(),
                generation: status.generation,
                reason: if status.applied { None } else { status.reason },
            },
            None => InstanceReloadJson {
                state: "idle".to_owned(),
                generation: 0,
                reason: None,
            },
        },
    };
    InstanceModelJson {
        effective: EffectiveModelJson {
            url_base: effective.url_base,
            model: effective.model,
            has_key: effective.has_key,
            url_base_source: effective.url_base_source.into(),
            model_source: effective.model_source.into(),
            key_source: effective.key_source.into(),
            url_base_read_only: effective.url_base_read_only,
            model_read_only: effective.model_read_only,
            key_read_only: effective.key_read_only,
        },
        saved: SavedModelJson {
            url_base: saved.url_base,
            model: saved.model,
            has_key: saved.has_key,
        },
        reload,
    }
}

fn reject_read_only(effective: &EffectiveModel, body: &ModelSettingsBody) -> Result<(), ApiError> {
    if effective.url_base_read_only && body.url_base.trim() != effective.url_base.trim() {
        return Err(read_only_field("url_base", effective.url_base_source));
    }
    if effective.model_read_only && body.model.trim() != effective.model.trim() {
        return Err(read_only_field("model", effective.model_source));
    }
    if effective.key_read_only
        && body
            .api_key
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty())
    {
        return Err(read_only_field("api_key", effective.key_source));
    }
    Ok(())
}

fn read_only_field(field: &'static str, source: ModelSource) -> ApiError {
    let origin = match source {
        ModelSource::File => "poph.toml",
        ModelSource::Environment => "an environment variable",
        _ => "a higher-precedence source",
    };
    ApiError::new(
        StatusCode::CONFLICT,
        "read_only_field",
        format!(
            "field `{field}` is read-only: it comes from {origin} and cannot be changed through this route"
        ),
    )
    .with_details(json!({ "field": field, "source": source }))
}

fn json_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    body.map(|Json(value)| value).map_err(|rejection| {
        let status = if rejection.into_response().status() == StatusCode::PAYLOAD_TOO_LARGE {
            StatusCode::PAYLOAD_TOO_LARGE
        } else {
            StatusCode::BAD_REQUEST
        };
        ApiError::new(
            status,
            "invalid_request",
            "the request body is not valid JSON for this route",
        )
    })
}

fn resolve_validation_error(reason: String) -> ApiError {
    let field = if reason.contains("url_base") || reason.contains("provider address") {
        "url_base"
    } else if reason.contains("model") {
        "model"
    } else {
        "llm"
    };
    let detail = reason
        .split_once("invalid: ")
        .map(|(_, rest)| rest.to_owned())
        .unwrap_or(reason);
    ApiError::validation(field, detail)
}

fn settings_error(error: SettingsError) -> ApiError {
    match error {
        SettingsError::ReloadInProgress => ApiError::new(
            StatusCode::CONFLICT,
            "reload_in_progress",
            "another instance settings reload is still in progress",
        ),
        SettingsError::Storage(message) => {
            tracing::error!(
                target: "poph_server::instance_model",
                error = %message,
                "could not save the instance model settings"
            );
            ApiError::internal()
        }
    }
}

async fn run_probe_test(settings: &InstanceSettings, body: ModelTestBody) -> ModelTestJson {
    let view = settings.view();
    let saved = settings
        .pending_reload()
        .map(|pending| pending.candidate)
        .or_else(|| settings.saved_model());
    let resolved = settings.resolve(saved.as_ref());
    if body.url_base.is_none() && body.model.is_none() && resolved.is_err() {
        return failed(
            "invalid_configuration",
            MSG_INVALID_CONFIGURATION,
            None,
            Some("the current model settings are not valid"),
        );
    }
    let effective_key = resolved.as_ref().ok().and_then(|resolved| {
        resolved
            .environment
            .get(&resolved.config.llm.api_key_env)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
    });
    let url_base = body
        .url_base
        .as_deref()
        .map(str::trim)
        .map(str::to_owned)
        .unwrap_or_else(|| view.effective.url_base.trim().to_owned());
    let model = body
        .model
        .as_deref()
        .map(str::trim)
        .map(str::to_owned)
        .unwrap_or_else(|| view.effective.model.trim().to_owned());
    let api_key = match body.api_key {
        Some(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| Secret::new(trimmed.to_owned()))
        }
        None => effective_key.map(Secret::new),
    };
    if url_base.is_empty() {
        return failed(
            "invalid_configuration",
            MSG_INVALID_CONFIGURATION,
            None,
            Some("the provider address is empty"),
        );
    }
    if model.is_empty() {
        return failed(
            "invalid_configuration",
            MSG_INVALID_CONFIGURATION,
            None,
            Some("the model name is empty"),
        );
    }
    let parsed = match reqwest::Url::parse(&url_base) {
        Ok(parsed) => parsed,
        Err(_) => {
            return failed(
                "invalid_configuration",
                MSG_INVALID_CONFIGURATION,
                None,
                Some("the provider address is not a valid URL"),
            );
        }
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return failed(
            "invalid_configuration",
            MSG_INVALID_CONFIGURATION,
            None,
            Some("the provider address must be an http:// or https:// URL with a host"),
        );
    }
    if let Some(key) = &api_key
        && reqwest::header::HeaderValue::from_str(&format!("Bearer {}", key.expose())).is_err()
    {
        return failed(
            "invalid_configuration",
            MSG_INVALID_CONFIGURATION,
            None,
            Some("the provider API key is not a valid HTTP header value"),
        );
    }
    let answer = match probe_provider(&url_base, &model, api_key.as_ref()).await {
        Ok(answer) => answer,
        Err(ProbeFailure::Timeout) => {
            return failed(
                "no_connection",
                MSG_NO_CONNECTION,
                None,
                Some("the provider did not answer within 10 seconds"),
            );
        }
        Err(ProbeFailure::Transport) => {
            return failed(
                "no_connection",
                MSG_NO_CONNECTION,
                None,
                Some("the connection to the provider failed"),
            );
        }
        Err(ProbeFailure::BodyTooLarge) => {
            return failed(
                "invalid_response",
                MSG_INVALID_RESPONSE,
                None,
                Some("the provider response was too large"),
            );
        }
    };
    let status = answer.status;
    if status == 401 || status == 403 {
        return failed("key_refused", MSG_KEY_REFUSED, Some(status), None);
    }
    if status == 400 || status == 404 {
        return failed("model_not_found", MSG_MODEL_NOT_FOUND, Some(status), None);
    }
    if !(200..300).contains(&status) {
        return failed("provider_error", MSG_PROVIDER_ERROR, Some(status), None);
    }
    if answer.too_large {
        return failed(
            "invalid_response",
            MSG_INVALID_RESPONSE,
            Some(status),
            Some("the provider response was too large"),
        );
    }
    let parsed_body: Value = match answer.body {
        Some(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(value) => value,
            Err(_) => {
                return failed(
                    "invalid_response",
                    MSG_INVALID_RESPONSE,
                    Some(status),
                    Some("the provider response is not valid JSON"),
                );
            }
        },
        None => {
            return failed(
                "invalid_response",
                MSG_INVALID_RESPONSE,
                Some(status),
                Some("the provider response had no body"),
            );
        }
    };
    match detect_tool_call(&parsed_body) {
        Some(true) => ModelTestJson {
            state: "ok_with_tool".to_owned(),
            message: MSG_OK_WITH_TOOL.to_owned(),
            tool_called: true,
            http_status: Some(status),
            detail: None,
        },
        Some(false) => ModelTestJson {
            state: "ok_without_tool".to_owned(),
            message: MSG_OK_WITHOUT_TOOL.to_owned(),
            tool_called: false,
            http_status: Some(status),
            detail: None,
        },
        None => failed(
            "invalid_response",
            MSG_INVALID_RESPONSE,
            Some(status),
            Some("the provider response has no choices"),
        ),
    }
}

fn failed(
    state: &'static str,
    message: &'static str,
    http_status: Option<u16>,
    detail: Option<&str>,
) -> ModelTestJson {
    ModelTestJson {
        state: state.to_owned(),
        message: message.to_owned(),
        tool_called: false,
        http_status,
        detail: detail.map(str::to_owned),
    }
}

struct ProbeAnswer {
    status: u16,
    body: Option<Vec<u8>>,
    too_large: bool,
}

enum ProbeFailure {
    Timeout,
    Transport,
    BodyTooLarge,
}

async fn probe_provider(
    url_base: &str,
    model: &str,
    api_key: Option<&Secret>,
) -> Result<ProbeAnswer, ProbeFailure> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TEST_TIMEOUT)
        .build()
        .map_err(|_| ProbeFailure::Transport)?;
    let endpoint = format!("{}/chat/completions", url_base.trim_end_matches('/'));
    let mut request = client
        .post(endpoint)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&probe_body(model));
    if let Some(key) = api_key {
        request = request.header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {}", key.expose()),
        );
    }
    let work = async {
        let response = request.send().await.map_err(map_transport)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Ok(ProbeAnswer {
                status,
                body: None,
                too_large: false,
            });
        }
        match read_limited(response, TEST_RESPONSE_LIMIT).await {
            Ok(body) => Ok(ProbeAnswer {
                status,
                body: Some(body),
                too_large: false,
            }),
            Err(ProbeFailure::BodyTooLarge) => Ok(ProbeAnswer {
                status,
                body: None,
                too_large: true,
            }),
            Err(error) => Err(error),
        }
    };
    match tokio::time::timeout(TEST_TIMEOUT, work).await {
        Ok(result) => result,
        Err(_) => Err(ProbeFailure::Timeout),
    }
}

fn map_transport(error: reqwest::Error) -> ProbeFailure {
    if error.is_timeout() {
        ProbeFailure::Timeout
    } else {
        ProbeFailure::Transport
    }
}

async fn read_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ProbeFailure> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(map_transport)? {
        if body.len().saturating_add(chunk.len()) > limit {
            return Err(ProbeFailure::BodyTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

fn probe_body(model: &str) -> Value {
    json!({
        "model": model,
        "stream": false,
        "temperature": 0,
        "max_tokens": TEST_MAX_TOKENS,
        "messages": [{
            "role": "user",
            "content": format!("Call the {TOOL_NAME} tool with the text ok.")
        }],
        "tools": [{
            "type": "function",
            "function": {
                "name": TOOL_NAME,
                "description": "Returns the text it receives.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": {
                            "type": "string",
                            "description": "Text to return."
                        }
                    },
                    "required": ["text"]
                }
            }
        }]
    })
}

fn detect_tool_call(body: &Value) -> Option<bool> {
    let choices = body.get("choices")?.as_array()?;
    if choices.is_empty() {
        return None;
    }
    let mut answered = false;
    for choice in choices {
        let Some(message) = choice.get("message") else {
            continue;
        };
        if !message.is_object() {
            continue;
        }
        answered = true;
        if message
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|calls| !calls.is_empty())
        {
            return Some(true);
        }
        if message.get("function_call").is_some_and(Value::is_object) {
            return Some(true);
        }
    }
    answered.then_some(false)
}
