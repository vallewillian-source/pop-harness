use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use poph_types::Secret;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    ErrorData as McpError, GetPromptRequestParams, GetPromptResponse, Implementation,
    ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Map, Value, json};

use crate::catalogue::spec::ToolSpec;
use crate::catalogue::{Catalogue, ResolvedTool};
use crate::executor::{ApiBody, ApiExecutor, ApiRequest, MultipartPart};
use crate::policy::{self, Denial, Effective};
use crate::prompts;
use crate::resources;
use crate::shaping::{self, ResponseFormat, ShapingConfig};
use crate::uploads::{UploadInput, UploadLimits, decode_upload};

const LIST_TTL_MS: u64 = 60_000;

const SUPPORTED_PROTOCOL_VERSIONS: [ProtocolVersion; 2] =
    [ProtocolVersion::V_2026_07_28, ProtocolVersion::V_2025_11_25];

#[derive(Clone, Debug)]
pub struct RequestSettings {
    pub enabled: bool,
    pub effective: Effective,
    pub org_id: Option<String>,
    pub authorization: Option<Secret>,
}

impl RequestSettings {
    pub fn new(effective: Effective) -> Self {
        Self {
            enabled: true,
            effective,
            org_id: None,
            authorization: None,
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
}

pub trait SettingsSource: Send + Sync {
    fn settings(&self) -> RequestSettings;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerLimits {
    pub shaping: ShapingConfig,
    pub max_upload_bytes: usize,
}

impl Default for ServerLimits {
    fn default() -> Self {
        Self {
            shaping: ShapingConfig::default(),
            max_upload_bytes: 10 * 1024 * 1024,
        }
    }
}

#[derive(Clone)]
pub struct McpServer {
    catalogue: Catalogue,
    executor: Arc<dyn ApiExecutor>,
    settings: Arc<dyn SettingsSource>,
    limits: ServerLimits,
}

impl McpServer {
    pub fn new(
        catalogue: Catalogue,
        executor: Arc<dyn ApiExecutor>,
        settings: Arc<dyn SettingsSource>,
    ) -> Self {
        Self {
            catalogue,
            executor,
            settings,
            limits: ServerLimits::default(),
        }
    }

    pub fn with_limits(mut self, limits: ServerLimits) -> Self {
        self.limits = limits;
        self
    }

    pub fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }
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
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let settings = self.settings.settings();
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
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let settings = self.settings.settings();
        let Some(resolved) = self.catalogue.get(&request.name) else {
            return Err(McpError::invalid_params(
                format!("unknown tool: {}", request.name),
                None,
            ));
        };
        if let Err(denial) =
            policy::check_tool(&resolved.spec, &settings.effective, settings.enabled)
        {
            return Ok(denial_result(&denial).into());
        }
        let default_arguments = Map::new();
        let arguments = request.arguments.as_ref().unwrap_or(&default_arguments);
        let format = parse_response_format(arguments)?;
        let api_request = build_api_request(&resolved.spec, arguments, &settings, &self.limits)?;
        let response = match self.executor.call(api_request).await {
            Ok(response) => response,
            Err(error) => {
                return Ok(shaping::tool_error(format!("tool execution failed: {error}")).into());
            }
        };
        let result =
            shaping::shape_response(&resolved.spec, &response, format, &self.limits.shaping);
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let settings = self.settings.settings();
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
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, McpError> {
        let settings = self.settings.settings();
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
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        let settings = self.settings.settings();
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
