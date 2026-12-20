use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_types::Secret;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    ElicitRequest, ElicitRequestParams, ElicitResult, ElicitationAction,
    ElicitationCreateRequestMethod, ElicitationSchema, ErrorData as McpError,
    GetPromptRequestParams, GetPromptResponse, Implementation, InputRequest, InputRequests,
    InputRequiredResult, ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams,
    ReadResourceResponse, RequestStateCodec, SealOptions, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::catalogue::spec::ToolSpec;
use crate::catalogue::{Catalogue, ResolvedTool};
use crate::executor::{ApiBody, ApiExecutor, ApiRequest, MultipartPart};
use crate::limiter::{RateLimitExceeded, RateLimiter, RateLimits};
use crate::policy::{self, ConfirmationDecision, Denial, Effective};
use crate::prompts;
use crate::resources;
use crate::shaping::{self, ResponseFormat, ShapingConfig};
use crate::uploads::{UploadInput, UploadLimits, decode_upload};

const LIST_TTL_MS: u64 = 60_000;
const CONFIRMATION_KEY: &str = "confirm";
const CONFIRMATION_PAYLOAD: &[u8] = b"mcp-external-action-confirm";
const CONFIRMATION_TTL: Duration = Duration::from_secs(300);

const SUPPORTED_PROTOCOL_VERSIONS: [ProtocolVersion; 2] =
    [ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25];

#[derive(Clone, Debug)]
pub struct RequestSettings {
    pub enabled: bool,
    pub effective: Effective,
    pub org_id: Option<String>,
    pub authorization: Option<Secret>,
    pub actor: String,
    pub actor_kind: String,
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
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            shaping: ShapingConfig::default(),
            max_upload_bytes: 10 * 1024 * 1024,
            rate_limits: RateLimits::default(),
        }
    }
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
        Denial::ToolsetDisabled(toolset) => {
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
        let Some(value) = args.get(&upload.argument) else {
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
        return Ok(ApiBody::Multipart(parts));
    }
    if !spec.args.body.is_empty() {
        let mut map = Map::new();
        for name in &spec.args.body {
            if let Some(value) = args.get(name)
                && !value.is_null()
            {
                map.insert(name.clone(), value.clone());
            }
        }
        return Ok(ApiBody::Json(Value::Object(map)));
    }
    Ok(ApiBody::Empty)
}

fn build_api_request(
    spec: &ToolSpec,
    args: &Map<String, Value>,
    settings: &RequestSettings,
    limits: &ServerLimits,
) -> Result<ApiRequest, McpError> {
    let explicit_org = match args.get("org_id") {
        None | Some(Value::Null) => None,
        Some(value) => Some(argument_scalar(value, "org_id")?),
    };
    let fallback_org = settings.org_id.clone();
    let mut path_values = BTreeMap::new();
    for parameter in &spec.args.path {
        if parameter == "org_id" {
            let value = explicit_org
                .clone()
                .or_else(|| fallback_org.clone())
                .ok_or_else(|| {
                    McpError::invalid_params("missing required argument `org_id`", None)
                })?;
            path_values.insert(parameter.clone(), value);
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
            path_values.insert(parameter.clone(), argument_scalar(value, parameter)?);
        }
    }
    if spec.path_template.contains("{org_id}") && !path_values.contains_key("org_id") {
        let value = explicit_org
            .or(fallback_org)
            .ok_or_else(|| McpError::invalid_params("missing required argument `org_id`", None))?;
        path_values.insert("org_id".to_string(), value);
    }
    let path = substitute_path(&spec.path_template, &path_values)?;
    let mut query = Vec::new();
    for name in &spec.args.query {
        if let Some(value) = args.get(name) {
            append_query_value(name, value, &mut query)?;
        }
    }
    let body = build_body(spec, args, limits)?;
    Ok(ApiRequest {
        method: spec.method.clone(),
        path,
        query,
        body,
        authorization: settings.authorization.clone(),
    })
}

fn parse_response_format(args: &Map<String, Value>) -> Result<ResponseFormat, McpError> {
    match args.get("response_format") {
        None | Some(Value::Null) => Ok(ResponseFormat::Detailed),
        Some(Value::String(value)) => ResponseFormat::parse(value).ok_or_else(|| {
            McpError::invalid_params(format!("invalid response_format: `{value}`"), None)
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
        let settings = self
            .settings
            .resolve_org(&base_settings, explicit_org.as_deref());
        let Some(resolved) = self.catalogue.get(&request.name) else {
            self.emit_audit(
                &settings,
                &tool_name,
                &client,
                "unknown_tool",
                None,
                started,
            );
            return Err(McpError::invalid_params(
                format!("unknown tool: {}", request.name),
                None,
            ));
        };
        if let Err(denial) =
            policy::check_tool(&resolved.spec, &settings.effective, settings.enabled)
        {
            let outcome = match &denial {
                Denial::OrgDisabled => "org_disabled",
                Denial::ToolsetDisabled(_) => "toolset_disabled",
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
        let client_can_elicit = context
            .protocol_version()
            .is_some_and(|version| version.as_str() >= ProtocolVersion::V_2026_07_28.as_str())
            && context
                .client_capabilities()
                .and_then(|capabilities| capabilities.elicitation)
                .is_some_and(|capability| capability.supports_form());
        match policy::confirmation(&resolved.spec, &settings.effective, client_can_elicit) {
            ConfirmationDecision::Refuse => {
                self.emit_audit(
                    &settings,
                    &tool_name,
                    &client,
                    "confirmation_required",
                    Some(403),
                    started,
                );
                return Ok(shaping::tool_error(
                    "this external action requires confirmation from a client that supports elicitation",
                )
                .into());
            }
            ConfirmationDecision::Elicit => {
                let binding = confirmation_binding(&settings, &tool_name, &arguments);
                if let Some(sealed) = request.request_state.as_deref() {
                    let Some(codec) = self.request_state.as_ref() else {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_invalid",
                            Some(403),
                            started,
                        );
                        return Ok(
                            shaping::tool_error("confirmation state cannot be verified").into()
                        );
                    };
                    let opened = codec
                        .open_with(sealed, binding.as_bytes())
                        .ok()
                        .filter(|payload| payload.as_slice() == CONFIRMATION_PAYLOAD);
                    if opened.is_none() {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_invalid",
                            Some(403),
                            started,
                        );
                        return Ok(shaping::tool_error(
                            "confirmation state is invalid, tampered or expired",
                        )
                        .into());
                    }
                    let Some(response) = request
                        .input_responses
                        .as_ref()
                        .and_then(|responses| responses.get(CONFIRMATION_KEY))
                        .cloned()
                    else {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_invalid",
                            Some(403),
                            started,
                        );
                        return Ok(shaping::tool_error("confirmation response is missing").into());
                    };
                    let parsed: ElicitResult = match serde_json::from_value(response) {
                        Ok(parsed) => parsed,
                        Err(_) => {
                            self.emit_audit(
                                &settings,
                                &tool_name,
                                &client,
                                "confirmation_invalid",
                                Some(403),
                                started,
                            );
                            return Ok(
                                shaping::tool_error("confirmation response is malformed").into()
                            );
                        }
                    };
                    if !matches!(parsed.action, ElicitationAction::Accept) {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_declined",
                            Some(200),
                            started,
                        );
                        return Ok(
                            shaping::tool_error("external action declined by the user").into()
                        );
                    }
                } else {
                    if request.input_responses.is_some() {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_invalid",
                            Some(403),
                            started,
                        );
                        return Ok(shaping::tool_error(
                            "confirmation response arrived without a confirmation state",
                        )
                        .into());
                    }
                    let Some(codec) = self.request_state.as_ref() else {
                        self.emit_audit(
                            &settings,
                            &tool_name,
                            &client,
                            "confirmation_required",
                            Some(403),
                            started,
                        );
                        return Ok(shaping::tool_error(
                            "confirmation is unavailable on this server",
                        )
                        .into());
                    };
                    let options = SealOptions::new()
                        .associated_data(binding.as_bytes())
                        .ttl(CONFIRMATION_TTL);
                    let sealed = codec.seal_with(CONFIRMATION_PAYLOAD, &options);
                    let message = format!(
                        "Confirm external action `{}`: {}",
                        resolved.spec.title, resolved.spec.description
                    );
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
            }
            ConfirmationDecision::NotRequired => {}
        }
        let response = match self.executor.call(api_request).await {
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
                return Ok(shaping::tool_error(format!("tool execution failed: {error}")).into());
            }
        };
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
        _request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        Err(McpError::resource_not_found("resource not found", None))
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
        _request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, McpError> {
        Err(McpError::invalid_params("unknown prompt", None))
    }
}
