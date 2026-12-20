use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poph_types::Secret;
use rand_core::{OsRng, RngCore};
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction,
    ElicitationCreateRequestMethod, ElicitationSchema, ErrorData as McpError,
    GetPromptRequestParams, GetPromptResponse, Implementation, InputRequest, InputRequests,
    InputRequiredResult, InputResponses, ListPromptsResult, ListResourceTemplatesResult,
    ListResourcesResult, ListToolsResult, PaginatedRequestParams, ProtocolVersion,
    ReadResourceRequestParams, ReadResourceResponse, RequestStateCodec, SealOptions,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::catalogue::spec::{FoldedOperation, ToolSpec};
use crate::catalogue::{Catalogue, ResolvedTool};
use crate::executor::{ApiBody, ApiExecutor, ApiRequest, ApiResponse, MultipartPart};
use crate::limiter::{RateLimitExceeded, RateLimiter, RateLimits};
use crate::policy::{self, ConfirmationDecision, Denial, Effective};
use crate::prompts;
use crate::resources;
use crate::shaping::{self, ResponseFormat, ShapingConfig};
use crate::uploads::{UploadInput, UploadLimits, decode_upload};

const LIST_TTL_MS: u64 = 60_000;
const CONFIRMATION_KEY: &str = "confirm";
const CONFIRMATION_TTL: Duration = Duration::from_secs(300);
const DEFAULT_CONFIRMATION_CAPACITY: usize = 10_000;

#[derive(Serialize, Deserialize)]
struct ConfirmationState {
    nonce: String,
}

#[derive(Default)]
struct IssuedChallenges {
    entries: Mutex<HashMap<String, Instant>>,
}

impl IssuedChallenges {
    fn prune(entries: &mut HashMap<String, Instant>, now: Instant, ttl: Duration) {
        entries.retain(|_, issued| now.saturating_duration_since(*issued) < ttl);
    }

    fn issue(&self, nonce: &str, ttl: Duration, capacity: usize) -> bool {
        if nonce.is_empty() {
            return false;
        }
        let now = Instant::now();
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self::prune(&mut entries, now, ttl);
        if entries.len() >= capacity || entries.contains_key(nonce) {
            return false;
        }
        entries.insert(nonce.to_owned(), now);
        true
    }

    fn consume(&self, nonce: &str, ttl: Duration) -> bool {
        if nonce.is_empty() {
            return false;
        }
        let now = Instant::now();
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self::prune(&mut entries, now, ttl);
        entries.remove(nonce).is_some()
    }
}

fn new_confirmation_nonce() -> String {
    let mut bytes = [0_u8; 16];
    OsRng.fill_bytes(&mut bytes);
    let mut nonce = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        nonce.push_str(&format!("{byte:02x}"));
    }
    nonce
}

fn bounded_contact(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    let base = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    let bounded: String = base.chars().take(120).collect();
    format!("{bounded:?}")
}

const SUPPORTED_PROTOCOL_VERSIONS: [ProtocolVersion; 2] =
    [ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25];

pub fn supported_protocol_versions() -> Vec<String> {
    SUPPORTED_PROTOCOL_VERSIONS
        .iter()
        .map(|version| version.as_str().to_owned())
        .collect()
}

#[derive(Clone, Debug)]
pub struct RequestSettings {
    pub enabled: bool,
    pub effective: Effective,
    pub org_id: Option<String>,
    pub authorization: Option<Secret>,
    pub actor: String,
    pub actor_kind: String,
    pub platform_authority: bool,
    pub url_toolsets: Option<std::collections::BTreeSet<crate::catalogue::spec::Toolset>>,
}

impl RequestSettings {
    pub fn new(effective: Effective) -> Self {
        Self {
            enabled: true,
            effective,
            org_id: None,
            authorization: None,
            actor: String::new(),
            actor_kind: "admin_token".to_owned(),
            platform_authority: false,
            url_toolsets: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_org_id(mut self, org_id: impl Into<String>) -> Self {
        self.org_id = Some(org_id.into());
        self
    }

    pub fn with_authorization(mut self, authorization: impl Into<String>) -> Self {
        self.authorization = Some(Secret::new(authorization.into()));
        self
    }

    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = actor.into();
        self
    }

    pub fn with_actor_kind(mut self, kind: impl Into<String>) -> Self {
        self.actor_kind = kind.into();
        self
    }

    pub fn with_platform_authority(mut self, platform_authority: bool) -> Self {
        self.platform_authority = platform_authority;
        self
    }
}

pub trait SettingsSource: Send + Sync {
    fn settings(&self) -> RequestSettings;

    fn settings_for(&self, _context: &RequestContext<RoleServer>) -> RequestSettings {
        self.settings()
    }

    fn resolve_org(&self, settings: &RequestSettings, _org_id: Option<&str>) -> RequestSettings {
        settings.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolCallEvent {
    pub tool: String,
    pub actor_id: String,
    pub actor_kind: String,
    pub org_id: Option<String>,
    pub client_name: Option<String>,
    pub client_version: Option<String>,
    pub outcome: &'static str,
    pub http_status: Option<u16>,
    pub duration_ms: u64,
}

pub trait ToolAudit: Send + Sync {
    fn record(&self, event: &ToolCallEvent);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerLimits {
    pub shaping: ShapingConfig,
    pub max_upload_bytes: usize,
    pub rate_limits: RateLimits,
    pub confirmation_ttl: Duration,
    pub confirmation_capacity: usize,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            shaping: ShapingConfig::default(),
            max_upload_bytes: 10 * 1024 * 1024,
            rate_limits: RateLimits::default(),
            confirmation_ttl: CONFIRMATION_TTL,
            confirmation_capacity: DEFAULT_CONFIRMATION_CAPACITY,
        }
    }
}

struct ConfirmationAudit<'a> {
    settings: &'a RequestSettings,
    tool: &'a str,
    client: &'a Option<Implementation>,
    started: Instant,
}

#[derive(Clone)]
pub struct McpServer {
    catalogue: Catalogue,
    executor: Arc<dyn ApiExecutor>,
    settings: Arc<dyn SettingsSource>,
    limits: ServerLimits,
    limiter: Arc<RateLimiter>,
    audit: Option<Arc<dyn ToolAudit>>,
    request_state: Option<Arc<RequestStateCodec>>,
    challenges: Arc<IssuedChallenges>,
}

impl McpServer {
    pub fn new(
        catalogue: Catalogue,
        executor: Arc<dyn ApiExecutor>,
        settings: Arc<dyn SettingsSource>,
    ) -> Self {
        let limits = ServerLimits::default();
        let limiter = Arc::new(RateLimiter::new(limits.rate_limits));
        Self {
            catalogue,
            executor,
            settings,
            limits,
            limiter,
            audit: None,
            request_state: None,
            challenges: Arc::new(IssuedChallenges::default()),
        }
    }

    pub fn with_limits(mut self, limits: ServerLimits) -> Self {
        self.limiter = Arc::new(RateLimiter::new(limits.rate_limits));
        self.limits = limits;
        self
    }

    pub fn with_audit(mut self, audit: Arc<dyn ToolAudit>) -> Self {
        self.audit = Some(audit);
        self
    }

    pub fn with_request_state_codec(mut self, codec: Arc<RequestStateCodec>) -> Self {
        self.request_state = Some(codec);
        self
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    fn confirmation_failure(
        &self,
        audit: &ConfirmationAudit<'_>,
        outcome: &'static str,
        http_status: u16,
        message: &'static str,
    ) -> CallToolResult {
        self.emit_audit(
            audit.settings,
            audit.tool,
            audit.client,
            outcome,
            Some(http_status),
            audit.started,
        );
        shaping::tool_error(message)
    }

    fn validate_confirmation_continuation(
        &self,
        audit: &ConfirmationAudit<'_>,
        arguments: &Map<String, Value>,
        sealed: &str,
        input_responses: Option<&InputResponses>,
    ) -> Option<CallToolResult> {
        let Some(codec) = self.request_state.as_ref() else {
            return Some(self.confirmation_failure(
                audit,
                "confirmation_invalid",
                403,
                "confirmation state cannot be verified",
            ));
        };
        let binding = confirmation_binding(audit.settings, audit.tool, arguments);
        let nonce = codec
            .open_with(sealed, binding.as_bytes())
            .ok()
            .and_then(|payload| serde_json::from_slice::<ConfirmationState>(&payload).ok())
            .map(|state| state.nonce)
            .filter(|nonce| !nonce.is_empty());
        let Some(nonce) = nonce else {
            return Some(self.confirmation_failure(
                audit,
                "confirmation_invalid",
                403,
                "confirmation state is invalid, tampered or expired",
            ));
        };
        if !self
            .challenges
            .consume(&nonce, self.limits.confirmation_ttl)
        {
            return Some(self.confirmation_failure(
                audit,
                "confirmation_invalid",
                403,
                "confirmation state has already been used or is unavailable",
            ));
        }
        let Some(response) = input_responses
            .and_then(|responses| responses.get(CONFIRMATION_KEY))
            .cloned()
        else {
            return Some(self.confirmation_failure(
                audit,
                "confirmation_invalid",
                403,
                "confirmation response is missing",
            ));
        };
        let parsed: ElicitResult = match serde_json::from_value(response) {
            Ok(parsed) => parsed,
            Err(_) => {
                return Some(self.confirmation_failure(
                    audit,
                    "confirmation_invalid",
                    403,
                    "confirmation response is malformed",
                ));
            }
        };
        match parsed.action {
            ElicitationAction::Accept => {
                let confirmed = matches!(
                    parsed.content.as_ref(),
                    Some(Value::Object(map))
                        if map.get(CONFIRMATION_KEY) == Some(&Value::Bool(true))
                );
                if !confirmed {
                    return Some(self.confirmation_failure(
                        audit,
                        "confirmation_invalid",
                        403,
                        "confirmation requires `confirm: true` in the form content",
                    ));
                }
                None
            }
            _ => Some(self.confirmation_failure(
                audit,
                "confirmation_declined",
                200,
                "external action declined by the user",
            )),
        }
    }

    async fn confirmation_message(
        &self,
        spec: &ToolSpec,
        arguments: &Map<String, Value>,
        settings: &RequestSettings,
    ) -> Result<String, ()> {
        let Some(confirmation) = spec.confirmation.as_ref() else {
            return Ok(format!(
                "Confirm external action `{}`: {}",
                spec.title, spec.description
            ));
        };
        let conversation = arguments
            .get("conversation_id")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or(())?;
        let org = arguments
            .get("org_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| settings.org_id.clone())
            .ok_or(())?;
        let path = format!(
            "/admin/v1/orgs/{}/conversations/{}",
            percent_encode_segment(&org),
            percent_encode_segment(conversation)
        );
        let request = ApiRequest::new(http::Method::GET, path)
            .with_authorization(settings.authorization.clone());
        let response = self.executor.call(request).await.map_err(|_| ())?;
        if !response.is_success() {
            return Err(());
        }
        let Value::Object(map) = serde_json::from_slice::<Value>(&response.body).map_err(|_| ())?
        else {
            return Err(());
        };
        let text_field = |name: &str| {
            map.get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let raw_contact = text_field("client_name").or_else(|| text_field("external_peer"));
        let contact = bounded_contact(raw_contact.as_deref().unwrap_or(conversation), conversation);
        let channel = text_field("channel").unwrap_or_else(|| "unknown".to_owned());
        let mut message = format!(
            "Confirm external action `{}`: {} {} on {channel} (conversation {conversation})",
            spec.title, confirmation.lead, contact
        );
        if let Some(preview) = confirmation.preview_arguments.iter().find_map(|argument| {
            arguments
                .get(argument)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| value.chars().take(200).collect::<String>())
        }) {
            match &confirmation.preview_label {
                Some(label) => message.push_str(&format!(" — {label}: \"{preview}\"")),
                None => message.push_str(&format!(": \"{preview}\"")),
            }
        }
        Ok(message)
    }

    fn emit_audit(
        &self,
        settings: &RequestSettings,
        tool: &str,
        client: &Option<Implementation>,
        outcome: &'static str,
        http_status: Option<u16>,
        started: Instant,
    ) {
        let Some(audit) = self.audit.as_ref() else {
            return;
        };
        let event = ToolCallEvent {
            tool: tool.to_owned(),
            actor_id: settings.actor.clone(),
            actor_kind: settings.actor_kind.clone(),
            org_id: settings.org_id.clone(),
            client_name: client.as_ref().map(|info| info.name.to_string()),
            client_version: client.as_ref().map(|info| info.version.to_string()),
            outcome,
            http_status,
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        };
        audit.record(&event);
    }

    async fn merge_folded_reads(
        &self,
        spec: &ToolSpec,
        primary: ApiResponse,
        arguments: &Map<String, Value>,
        settings: &RequestSettings,
    ) -> Result<ApiResponse, FoldFailure> {
        let mut merged = match serde_json::from_slice::<Value>(&primary.body) {
            Ok(Value::Object(map)) => map,
            _ => return Ok(primary),
        };
        let mut applied = false;
        for folded in &spec.folded_operations {
            let Some(field) = folded.merge_field.as_deref() else {
                continue;
            };
            applied = true;
            let request =
                folded_read_request(folded, arguments, settings).map_err(FoldFailure::Protocol)?;
            let response =
                self.executor
                    .call(request)
                    .await
                    .map_err(|error| FoldFailure::Tool {
                        status: None,
                        result: Box::new(shaping::tool_error(format!(
                            "tool execution failed: {error}"
                        ))),
                    })?;
            if !response.is_success() {
                return Err(FoldFailure::Tool {
                    status: Some(response.status),
                    result: Box::new(shaping::shape_http_error(response.status, &response.body)),
                });
            }
            let value = match serde_json::from_slice::<Value>(&response.body) {
                Ok(value) => value,
                Err(_) => {
                    return Err(FoldFailure::Tool {
                        status: Some(response.status),
                        result: Box::new(shaping::tool_error(
                            "the API returned an invalid JSON body",
                        )),
                    });
                }
            };
            merged.insert(field.to_owned(), value);
        }
        if !applied {
            return Ok(primary);
        }
        let body = serde_json::to_vec(&Value::Object(merged)).unwrap_or_else(|_| b"null".to_vec());
        Ok(ApiResponse {
            status: primary.status,
            content_type: primary.content_type,
            body,
        })
    }
}

fn arguments_fingerprint(arguments: &Map<String, Value>) -> String {
    let ordered: BTreeMap<&str, &Value> = arguments
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    let canonical = serde_json::to_vec(&ordered).unwrap_or_default();
    let digest = Sha256::digest(&canonical);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn confirmation_binding(
    settings: &RequestSettings,
    tool: &str,
    arguments: &Map<String, Value>,
) -> String {
    format!(
        "mcp|actor={}|org={}|tool={}|args={}",
        settings.actor,
        settings.org_id.as_deref().unwrap_or_default(),
        tool,
        arguments_fingerprint(arguments)
    )
}

fn rate_limited_result(exceeded: &RateLimitExceeded) -> CallToolResult {
    let mut result = shaping::tool_error(exceeded.to_string());
    result.structured_content = Some(json!({
        "error": "rate_limit_exceeded",
        "retry_after_seconds": exceeded.retry_after_seconds
    }));
    result
}

fn confirmation_request(message: String) -> InputRequest {
    let requested_schema = ElicitationSchema::builder()
        .required_bool_property("confirm", |schema| {
            schema
                .title("Confirm")
                .description("Set to true to confirm the external action.")
        })
        .build()
        .expect("elicitation schema with a required property");
    let params = ElicitRequestParams::FormElicitationParams {
        meta: None,
        message,
        requested_schema,
    };
    let mut request = ElicitRequest::new(params);
    request.method = ElicitationCreateRequestMethod;
    InputRequest::Elicitation(request)
}

fn build_tool(resolved: &ResolvedTool) -> Tool {
    let spec = &resolved.spec;
    let mut tool = Tool::new(
        spec.name.clone(),
        spec.description.clone(),
        resolved.input_schema.clone(),
    );
    tool.title = Some(spec.title.clone());
    tool.output_schema = resolved.output_schema.clone();
    tool.annotations = Some(spec.annotations());
    tool
}

fn denial_result(denial: &Denial) -> CallToolResult {
    let mut result = CallToolResult::error(vec![ContentBlock::text(denial.to_string())]);
    result.structured_content = Some(match denial {
        Denial::OrgDisabled => json!({ "error": denial.code() }),
        Denial::ToolsetDisabled(toolset) | Denial::ToolsetWritesDisabled(toolset) => {
            json!({ "error": denial.code(), "toolset": toolset.id() })
        }
        Denial::InsufficientScope(scope) => {
            json!({ "error": denial.code(), "required_scope": scope.as_str() })
        }
    });
    result
}

fn percent_encode_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b'.' | b'~');
        if safe {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn substitute_path(template: &str, values: &BTreeMap<String, String>) -> Result<String, McpError> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(McpError::internal_error("invalid path template", None));
        };
        let name = &after[..end];
        let Some(value) = values.get(name) else {
            return Err(McpError::invalid_params(
                format!("missing required argument `{name}`"),
                None,
            ));
        };
        out.push_str(&percent_encode_segment(value));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn argument_scalar(value: &Value, name: &str) -> Result<String, McpError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Bool(flag) => Ok(flag.to_string()),
        _ => Err(McpError::invalid_params(
            format!("argument `{name}` must be a string, number or boolean"),
            None,
        )),
    }
}

fn append_query_value(
    name: &str,
    value: &Value,
    query: &mut Vec<(String, String)>,
) -> Result<(), McpError> {
    match value {
        Value::Null => Ok(()),
        Value::Array(items) => {
            for item in items {
                if item.is_null() {
                    continue;
                }
                query.push((name.to_string(), argument_scalar(item, name)?));
            }
            Ok(())
        }
        Value::Object(_) => Err(McpError::invalid_params(
            format!("argument `{name}` must be a scalar or an array of scalars"),
            None,
        )),
        _ => {
            query.push((name.to_string(), argument_scalar(value, name)?));
            Ok(())
        }
    }
}

fn resolve_optional_string(
    args: &Map<String, Value>,
    argument: Option<&str>,
    default: &Option<String>,
) -> Result<Option<String>, McpError> {
    if let Some(name) = argument
        && let Some(value) = args.get(name)
        && !value.is_null()
    {
        return Ok(Some(argument_scalar(value, name)?));
    }
    Ok(default.clone())
}

fn build_upload_parts(
    spec: &ToolSpec,
    args: &Map<String, Value>,
    limits: &ServerLimits,
) -> Result<Vec<MultipartPart>, McpError> {
    let mut parts = Vec::new();
    let upload_limits = UploadLimits {
        max_bytes: limits.max_upload_bytes,
    };
    for upload in &spec.args.upload {
        let Some(value) = args.get(&upload.argument).filter(|value| !value.is_null()) else {
            if upload.optional {
                continue;
            }
            return Err(McpError::invalid_params(
                format!("missing required argument `{}`", upload.argument),
                None,
            ));
        };
        let base64 = match value {
            Value::String(text) => text.clone(),
            _ => {
                return Err(McpError::invalid_params(
                    format!("argument `{}` must be a base64 string", upload.argument),
                    None,
                ));
            }
        };
        let filename = resolve_optional_string(
            args,
            upload.filename_argument.as_deref(),
            &upload.default_filename,
        )?;
        let content_type = resolve_optional_string(
            args,
            upload.content_type_argument.as_deref(),
            &upload.default_content_type,
        )?;
        let part = decode_upload(
            &upload.part_name,
            &UploadInput {
                base64,
                filename,
                content_type,
            },
            &upload_limits,
        )
        .map_err(|error| {
            McpError::invalid_params(format!("argument `{}`: {error}", upload.argument), None)
        })?;
        parts.push(part);
    }
    for name in &spec.args.body {
        if let Some(value) = args.get(name)
            && !value.is_null()
        {
            let data = argument_scalar(value, name)?.into_bytes();
            parts.push(MultipartPart {
                name: name.clone(),
                filename: None,
                content_type: None,
                data,
            });
        }
    }
    Ok(parts)
}

fn build_body(
    spec: &ToolSpec,
    args: &Map<String, Value>,
    limits: &ServerLimits,
) -> Result<ApiBody, McpError> {
    if !spec.args.upload.is_empty() {
        let parts = build_upload_parts(spec, args, limits)?;
        if spec.raw_upload_body {
            let part = parts.into_iter().next().ok_or_else(|| {
                McpError::invalid_params("missing required upload content".to_string(), None)
            })?;
            let content_type = part
                .content_type
                .unwrap_or_else(|| "application/octet-stream".to_string());
            return Ok(ApiBody::Raw(part.data, content_type));
        }
        return Ok(ApiBody::Multipart(parts));
    }
    if !spec.args.body.is_empty() || !spec.args.body_args.is_empty() {
        let mut map = Map::new();
        for name in &spec.args.body {
            if let Some(value) = args.get(name)
                && !value.is_null()
            {
                map.insert(name.clone(), value.clone());
            }
        }
        for body_arg in &spec.args.body_args {
            if let Some(value) = args.get(&body_arg.argument) {
                if value.is_null() && !body_arg.preserve_null {
                    continue;
                }
                map.insert(body_arg.field.clone(), value.clone());
            }
        }
        return Ok(ApiBody::Json(Value::Object(map)));
    }
    Ok(ApiBody::Empty)
}

fn build_headers(
    spec: &ToolSpec,
    args: &Map<String, Value>,
) -> Result<Vec<(String, String)>, McpError> {
    let mut headers = Vec::new();
    if let Some(argument) = spec.args.if_match.as_deref() {
        let Some(value) = args.get(argument).filter(|value| !value.is_null()) else {
            return Err(McpError::invalid_params(
                format!("missing required argument `{argument}`"),
                None,
            ));
        };
        let text = argument_scalar(value, argument)?;
        if text.is_empty() || text.len() > 32 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(McpError::invalid_params(
                format!("argument `{argument}` must be the numeric version read before"),
                None,
            ));
        }
        headers.push(("If-Match".to_owned(), text));
    }
    for mapping in &spec.args.headers {
        if let Some(value) = args.get(&mapping.argument).filter(|value| !value.is_null()) {
            let text = argument_scalar(value, &mapping.argument)?;
            if text.contains(['\r', '\n']) {
                return Err(McpError::invalid_params(
                    format!(
                        "argument `{}` contains illegal characters",
                        mapping.argument
                    ),
                    None,
                ));
            }
            http::header::HeaderName::from_bytes(mapping.header.as_bytes()).map_err(|_| {
                McpError::internal_error("invalid header name in the tool catalogue", None)
            })?;
            http::header::HeaderValue::from_str(&text).map_err(|_| {
                McpError::invalid_params(
                    format!(
                        "argument `{}` is not a valid header value",
                        mapping.argument
                    ),
                    None,
                )
            })?;
            headers.push((mapping.header.clone(), text));
        }
    }
    Ok(headers)
}

fn path_placeholders(template: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        names.push(&after[..end]);
        rest = &after[end + 1..];
    }
    names
}

fn build_api_request_for(
    spec: &ToolSpec,
    method: &http::Method,
    path_template: &str,
    args: &Map<String, Value>,
    settings: &RequestSettings,
    limits: &ServerLimits,
) -> Result<ApiRequest, McpError> {
    let explicit_org = match args.get("org_id") {
        None | Some(Value::Null) => None,
        Some(value) => Some(argument_scalar(value, "org_id")?),
    };
    let fallback_org = settings.org_id.clone();
    let selected_variant = if path_template == spec.path_template {
        spec.path_variants.iter().find(|variant| {
            args.get(&variant.argument)
                .is_some_and(|value| !value.is_null())
        })
    } else {
        None
    };
    let template = selected_variant
        .map(|variant| variant.path_template.as_str())
        .unwrap_or(path_template);
    let mut path_values = BTreeMap::new();
    for parameter in path_placeholders(template) {
        let value = if parameter == "org_id" {
            explicit_org
                .clone()
                .or_else(|| fallback_org.clone())
                .ok_or_else(|| {
                    McpError::invalid_params("missing required argument `org_id`", None)
                })?
        } else {
            let Some(value) = args.get(parameter) else {
                return Err(McpError::invalid_params(
                    format!("missing required argument `{parameter}`"),
                    None,
                ));
            };
            if value.is_null() {
                return Err(McpError::invalid_params(
                    format!("missing required argument `{parameter}`"),
                    None,
                ));
            }
            argument_scalar(value, parameter)?
        };
        path_values.insert(parameter.to_string(), value);
    }
    let path = substitute_path(template, &path_values)?;
    let mut query = Vec::new();
    for name in &spec.args.query {
        if let Some(value) = args.get(name) {
            append_query_value(name, value, &mut query)?;
        }
    }
    let headers = build_headers(spec, args)?;
    let body = build_body(spec, args, limits)?;
    Ok(ApiRequest {
        method: method.clone(),
        path,
        query,
        headers,
        body,
        authorization: settings.authorization.clone(),
    })
}

fn build_api_request(
    spec: &ToolSpec,
    args: &Map<String, Value>,
    settings: &RequestSettings,
    limits: &ServerLimits,
) -> Result<ApiRequest, McpError> {
    build_api_request_for(
        spec,
        &spec.method,
        &spec.path_template,
        args,
        settings,
        limits,
    )
}

fn folded_path_values(
    template: &str,
    args: &Map<String, Value>,
    settings: &RequestSettings,
) -> Result<BTreeMap<String, String>, McpError> {
    let mut values = BTreeMap::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err(McpError::internal_error("invalid path template", None));
        };
        let name = &after[..end];
        if !values.contains_key(name) {
            let value = if name == "org_id" {
                match args.get("org_id") {
                    Some(Value::Null) | None => settings.org_id.clone(),
                    Some(value) => Some(argument_scalar(value, "org_id")?),
                }
            } else {
                match args.get(name) {
                    Some(Value::Null) | None => None,
                    Some(value) => Some(argument_scalar(value, name)?),
                }
            };
            let Some(value) = value else {
                return Err(McpError::invalid_params(
                    format!("missing required argument `{name}`"),
                    None,
                ));
            };
            values.insert(name.to_owned(), value);
        }
        rest = &after[end + 1..];
    }
    Ok(values)
}

fn folded_read_request(
    folded: &FoldedOperation,
    args: &Map<String, Value>,
    settings: &RequestSettings,
) -> Result<ApiRequest, McpError> {
    let values = folded_path_values(&folded.path_template, args, settings)?;
    let path = substitute_path(&folded.path_template, &values)?;
    Ok(ApiRequest {
        method: folded.method.clone(),
        path,
        query: Vec::new(),
        headers: Vec::new(),
        body: ApiBody::Empty,
        authorization: settings.authorization.clone(),
    })
}

enum FoldFailure {
    Protocol(McpError),
    Tool {
        status: Option<u16>,
        result: Box<CallToolResult>,
    },
}

fn parse_response_format(args: &Map<String, Value>) -> Result<ResponseFormat, McpError> {
    match args.get("response_format") {
        None | Some(Value::Null) => Ok(ResponseFormat::Detailed),
        Some(Value::String(value)) => ResponseFormat::parse(value).ok_or_else(|| {
            McpError::invalid_params(
                "argument `response_format` must be `concise` or `detailed`",
                None,
            )
        }),
        Some(_) => Err(McpError::invalid_params(
            "argument `response_format` must be a string",
            None,
        )),
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new(
            "pop-harness",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_protocol_version(ProtocolVersion::V_2026_07_28)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&SUPPORTED_PROTOCOL_VERSIONS)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        let settings = self.settings.settings();
        let resolved = self.catalogue.get(name)?;
        if policy::check_tool(&resolved.spec, &settings.effective, settings.enabled).is_err() {
            return None;
        }
        Some(build_tool(resolved))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let settings = self.settings.settings_for(&context);
        let tools: Vec<Tool> =
            policy::allowed(&self.catalogue, &settings.effective, settings.enabled)
                .into_iter()
                .map(build_tool)
                .collect();
        Ok(ListToolsResult::with_all_items(tools)
            .with_ttl_ms(LIST_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let started = Instant::now();
        let tool_name = request.name.to_string();
        let client = context.client_info();
        let base_settings = self.settings.settings_for(&context);
        let arguments = request.arguments.clone().unwrap_or_default();
        let explicit_org = match arguments.get("org_id") {
            Some(Value::String(value)) => Some(value.clone()),
            _ => None,
        };
        let mut settings = if base_settings.platform_authority {
            self.settings
                .resolve_org(&base_settings, explicit_org.as_deref())
        } else {
            base_settings
        };
        let Some(resolved) = self.catalogue.get(&request.name) else {
            self.emit_audit(
                &settings,
                &tool_name,
                &client,
                "unknown_tool",
                None,
                started,
            );
            return Err(McpError::invalid_params("unknown tool", None));
        };
        let platform_toolset = crate::catalogue::spec::Toolset::Platform;
        let url_allows_platform = settings
            .url_toolsets
            .as_ref()
            .is_none_or(|selected| selected.contains(&platform_toolset));
        if settings.platform_authority
            && resolved.spec.toolset == platform_toolset
            && url_allows_platform
        {
            settings.enabled = true;
            settings.effective.toolsets.insert(platform_toolset);
        }
        if let Err(denial) =
            policy::check_tool(&resolved.spec, &settings.effective, settings.enabled)
        {
            let outcome = match &denial {
                Denial::OrgDisabled => "org_disabled",
                Denial::ToolsetDisabled(_) => "toolset_disabled",
                Denial::ToolsetWritesDisabled(_) => "toolset_writes_disabled",
                Denial::InsufficientScope(_) => "insufficient_scope",
            };
            self.emit_audit(&settings, &tool_name, &client, outcome, Some(403), started);
            return Ok(denial_result(&denial).into());
        }
        let write = resolved.spec.effect.is_write();
        let actor_key = if settings.actor.is_empty() {
            settings.org_id.clone().unwrap_or_default()
        } else {
            settings.actor.clone()
        };
        let org_key = settings.org_id.clone().unwrap_or_default();
        if let Err(exceeded) = self.limiter.check(&actor_key, &org_key, write) {
            self.emit_audit(
                &settings,
                &tool_name,
                &client,
                "rate_limited",
                Some(429),
                started,
            );
            return Ok(rate_limited_result(&exceeded).into());
        }
        let format = match parse_response_format(&arguments) {
            Ok(format) => format,
            Err(error) => {
                self.emit_audit(
                    &settings,
                    &tool_name,
                    &client,
                    "invalid_params",
                    None,
                    started,
                );
                return Err(error);
            }
        };
        let api_request =
            match build_api_request(&resolved.spec, &arguments, &settings, &self.limits) {
                Ok(request) => request,
                Err(error) => {
                    self.emit_audit(
                        &settings,
                        &tool_name,
                        &client,
                        "invalid_params",
                        None,
                        started,
                    );
                    return Err(error);
                }
            };
        let is_external = resolved.spec.effect == crate::catalogue::spec::Effect::External;
        let confirmation_audit = ConfirmationAudit {
            settings: &settings,
            tool: &tool_name,
            client: &client,
            started,
        };
        let client_can_elicit = context
            .protocol_version()
            .is_some_and(|version| version.as_str() >= ProtocolVersion::V_2026_07_28.as_str())
            && context
                .client_capabilities()
                .and_then(|capabilities| capabilities.elicitation)
                .is_some_and(|capability| capability.supports_form());
        if !is_external {
            if request.request_state.is_some() || request.input_responses.is_some() {
                let result = self.confirmation_failure(
                    &confirmation_audit,
                    "confirmation_invalid",
                    403,
                    "confirmation fields are not expected for this tool",
                );
                return Ok(result.into());
            }
        } else if let Some(sealed) = request.request_state.as_deref() {
            if let Some(result) = self.validate_confirmation_continuation(
                &confirmation_audit,
                &arguments,
                sealed,
                request.input_responses.as_ref(),
            ) {
                return Ok(result.into());
            }
        } else {
            if request.input_responses.is_some() {
                let result = self.confirmation_failure(
                    &confirmation_audit,
                    "confirmation_invalid",
                    403,
                    "confirmation response arrived without a confirmation state",
                );
                return Ok(result.into());
            }
            match policy::confirmation(&resolved.spec, &settings.effective, client_can_elicit) {
                ConfirmationDecision::Refuse => {
                    let result = self.confirmation_failure(
                        &confirmation_audit,
                        "confirmation_required",
                        403,
                        "this external action requires confirmation from a client that supports elicitation",
                    );
                    return Ok(result.into());
                }
                ConfirmationDecision::Elicit => {
                    let Some(codec) = self.request_state.as_ref() else {
                        let result = self.confirmation_failure(
                            &confirmation_audit,
                            "confirmation_required",
                            403,
                            "confirmation is unavailable on this server",
                        );
                        return Ok(result.into());
                    };
                    let binding = confirmation_binding(&settings, &tool_name, &arguments);
                    let nonce = new_confirmation_nonce();
                    if !self.challenges.issue(
                        &nonce,
                        self.limits.confirmation_ttl,
                        self.limits.confirmation_capacity,
                    ) {
                        let result = self.confirmation_failure(
                            &confirmation_audit,
                            "confirmation_unavailable",
                            503,
                            "confirmation capacity reached; try again later",
                        );
                        return Ok(result.into());
                    }
                    let state = ConfirmationState { nonce };
                    let payload =
                        serde_json::to_vec(&state).expect("confirmation state serializes to JSON");
                    let options = SealOptions::new()
                        .associated_data(binding.as_bytes())
                        .ttl(self.limits.confirmation_ttl);
                    let sealed = codec.seal_with(&payload, &options);
                    let message = match self
                        .confirmation_message(&resolved.spec, &arguments, &settings)
                        .await
                    {
                        Ok(message) => message,
                        Err(()) => {
                            let result = self.confirmation_failure(
                                &confirmation_audit,
                                "confirmation_target_unresolved",
                                403,
                                "the target conversation could not be resolved for confirmation; the external action was not executed",
                            );
                            return Ok(result.into());
                        }
                    };
                    let mut requests = InputRequests::new();
                    requests.insert(CONFIRMATION_KEY.to_string(), confirmation_request(message));
                    self.emit_audit(
                        &settings,
                        &tool_name,
                        &client,
                        "confirmation_required",
                        Some(200),
                        started,
                    );
                    return Ok(InputRequiredResult::new(Some(requests), Some(sealed)).into());
                }
                ConfirmationDecision::NotRequired => {}
            }
        }
        let mut requests = vec![api_request];
        for extra in &resolved.spec.extra_operations {
            match build_api_request_for(
                &resolved.spec,
                &extra.method,
                &extra.path_template,
                &arguments,
                &settings,
                &self.limits,
            ) {
                Ok(request) => requests.push(request),
                Err(error) => {
                    self.emit_audit(
                        &settings,
                        &tool_name,
                        &client,
                        "invalid_params",
                        None,
                        started,
                    );
                    return Err(error);
                }
            }
        }
        let mut responses = Vec::with_capacity(requests.len());
        for request in requests {
            let response = match self.executor.call(request).await {
                Ok(response) => response,
                Err(error) => {
                    self.emit_audit(
                        &settings,
                        &tool_name,
                        &client,
                        "transport_error",
                        None,
                        started,
                    );
                    return Ok(
                        shaping::tool_error(format!("tool execution failed: {error}")).into(),
                    );
                }
            };
            if !response.is_success() {
                let status = response.status;
                self.emit_audit(
                    &settings,
                    &tool_name,
                    &client,
                    "error",
                    Some(status),
                    started,
                );
                let result = shaping::shape_response(
                    &resolved.spec,
                    &response,
                    format,
                    &self.limits.shaping,
                );
                return Ok(result.into());
            }
            responses.push(response);
        }
        let mut response = if responses.len() == 1 {
            responses.remove(0)
        } else {
            let mut merged = Map::new();
            let mut combined = true;
            for response in &responses {
                match serde_json::from_slice::<Value>(&response.body) {
                    Ok(Value::Object(map)) => merged.extend(map),
                    _ => {
                        combined = false;
                        break;
                    }
                }
            }
            if !combined {
                let status = responses
                    .first()
                    .map(|response| response.status)
                    .unwrap_or(200);
                self.emit_audit(
                    &settings,
                    &tool_name,
                    &client,
                    "error",
                    Some(status),
                    started,
                );
                return Ok(shaping::tool_error(
                    "the API returned responses that could not be combined",
                )
                .into());
            }
            let status = responses
                .first()
                .map(|response| response.status)
                .unwrap_or(200);
            let content_type = responses
                .first()
                .and_then(|response| response.content_type.clone());
            ApiResponse {
                status,
                content_type,
                body: serde_json::to_vec(&Value::Object(merged))
                    .unwrap_or_else(|_| b"null".to_vec()),
            }
        };
        if response.is_success() {
            match self
                .merge_folded_reads(&resolved.spec, response, &arguments, &settings)
                .await
            {
                Ok(merged) => response = merged,
                Err(FoldFailure::Protocol(error)) => {
                    self.emit_audit(
                        &settings,
                        &tool_name,
                        &client,
                        "invalid_params",
                        None,
                        started,
                    );
                    return Err(error);
                }
                Err(FoldFailure::Tool { status, result }) => {
                    let outcome = if status.is_some() {
                        "error"
                    } else {
                        "transport_error"
                    };
                    self.emit_audit(&settings, &tool_name, &client, outcome, status, started);
                    return Ok((*result).into());
                }
            }
        }
        let status = response.status;
        let outcome = if response.is_success() {
            "success"
        } else {
            "error"
        };
        let result =
            shaping::shape_response(&resolved.spec, &response, format, &self.limits.shaping);
        self.emit_audit(
            &settings,
            &tool_name,
            &client,
            outcome,
            Some(status),
            started,
        );
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let settings = self.settings.settings_for(&context);
        let items = if settings.enabled {
            resources::list()
        } else {
            Vec::new()
        };
        Ok(ListResourcesResult::with_all_items(items)
            .with_ttl_ms(LIST_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let settings = self.settings.settings_for(&context);
        let items = if settings.enabled {
            resources::templates()
        } else {
            Vec::new()
        };
        Ok(ListResourceTemplatesResult::with_all_items(items)
            .with_ttl_ms(LIST_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let base_settings = self.settings.settings_for(&context);
        let org_id = resources::org_id_of(&request.uri);
        let settings = self.settings.resolve_org(&base_settings, org_id.as_deref());
        if !settings.enabled {
            return Err(McpError::resource_not_found("resource not found", None));
        }
        let result = resources::read(
            &self.executor,
            &settings,
            &request.uri,
            &self.limits.shaping,
        )
        .await?;
        Ok(ReadResourceResponse::Complete(result))
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        let settings = self.settings.settings_for(&context);
        let items = if settings.enabled {
            prompts::list()
        } else {
            Vec::new()
        };
        Ok(ListPromptsResult::with_all_items(items)
            .with_ttl_ms(LIST_TTL_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        let settings = self.settings.settings_for(&context);
        if !settings.enabled {
            return Err(McpError::invalid_params("unknown prompt", None));
        }
        let result = prompts::get(&request.name, request.arguments.as_ref())?;
        Ok(GetPromptResponse::Complete(result))
    }
}
