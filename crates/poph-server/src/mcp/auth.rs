use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Instant;

use axum::Json;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use poph_mcp::catalogue::Catalogue;
use poph_mcp::catalogue::spec::Toolset;
use poph_mcp::policy::{self, Level, Scope};
use poph_types::McpConfig;
use poph_types::Secret;
use poph_types::config::AuthLevel;
use serde_json::{Value, json};

use crate::auth::Identity;
use crate::error::ApiError;
use crate::state::ServerState;

#[derive(Clone, Debug, Default)]
pub struct UrlFilters {
    pub toolsets: Option<BTreeSet<Toolset>>,
    pub read_only: bool,
}

#[derive(Clone)]
pub struct McpRequestContext {
    pub identity: Identity,
    pub level: Level,
    pub actor_id: String,
    pub actor_kind: &'static str,
    pub platform_authority: bool,
    pub authorization: Secret,
    pub filters: UrlFilters,
}

#[derive(Clone)]
pub struct GateState {
    pub state: ServerState,
    pub catalogue: Arc<Catalogue>,
}

pub fn policy_level(level: AuthLevel) -> Level {
    match level {
        AuthLevel::Read => Level::Read,
        AuthLevel::Write => Level::Write,
        AuthLevel::Admin => Level::Admin,
        AuthLevel::Platform => Level::Platform,
    }
}

pub fn max_body_bytes(config: &McpConfig) -> usize {
    config
        .max_upload_bytes
        .saturating_mul(2)
        .saturating_add(1_048_576)
        .clamp(4 * 1024 * 1024, 256 * 1024 * 1024)
}

fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let port = text.parse::<u16>().ok()?;
    (port != 0).then_some(port)
}

fn valid_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.')
}

fn parse_authority(authority: &str) -> Option<(String, Option<u16>)> {
    if authority.is_empty() || authority.len() > 255 {
        return None;
    }
    if authority.chars().any(|character| {
        character.is_whitespace()
            || character.is_control()
            || matches!(
                character,
                '"' | '\'' | '/' | '\\' | '?' | '#' | '@' | ',' | ';'
            )
    }) {
        return None;
    }
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, rest) = inner.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        let port = if rest.is_empty() {
            None
        } else {
            Some(parse_port(rest.strip_prefix(':')?)?)
        };
        return Some((format!("[{}]", host.to_ascii_lowercase()), port));
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (authority, None),
    };
    if !valid_hostname(host) {
        return None;
    }
    Some((host.to_ascii_lowercase(), port))
}

fn authority_text(host: &str, port: Option<u16>) -> String {
    match port {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

fn normalize_origin(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let (host, port) = parse_authority(rest)?;
    let default_port = if scheme == "https" { 443 } else { 80 };
    let port = port.filter(|port| *port != default_port);
    Some(format!("{scheme}://{}", authority_text(&host, port)))
}

fn configured_base(config: &McpConfig) -> Option<String> {
    let base = config.public_base_url.trim().trim_end_matches('/');
    (!base.is_empty()).then(|| base.to_owned())
}

fn base_origin(base: &str) -> Option<String> {
    let trimmed = base.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let authority = rest.split('/').next()?;
    normalize_origin(&format!("{scheme}://{authority}"))
}

fn base_host(base: &str) -> Option<String> {
    let trimmed = base.trim();
    let (_, rest) = trimmed.split_once("://")?;
    let authority = rest.split('/').next()?;
    let (host, _) = parse_authority(authority)?;
    Some(host)
}

fn origin_host(origin: &str) -> Option<String> {
    let trimmed = origin.trim();
    let (_, rest) = trimmed.split_once("://")?;
    let (host, _) = parse_authority(rest)?;
    Some(host)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostError {
    Invalid,
    Untrusted,
}

fn request_host(headers: &HeaderMap) -> Result<Option<(String, String)>, HostError> {
    let values: Vec<_> = headers.get_all(header::HOST).iter().collect();
    if values.len() > 1 {
        return Err(HostError::Invalid);
    }
    let Some(value) = values.first() else {
        return Ok(None);
    };
    let text = value.to_str().map_err(|_| HostError::Invalid)?;
    let (host, port) = parse_authority(text.trim()).ok_or(HostError::Invalid)?;
    Ok(Some((host.clone(), authority_text(&host, port))))
}

fn trusted_host(config: &McpConfig, host: &str) -> bool {
    if matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        return true;
    }
    if let Some(base) = configured_base(config)
        && base_host(&base).as_deref() == Some(host)
    {
        return true;
    }
    config
        .allowed_origins
        .iter()
        .filter_map(|origin| origin_host(origin))
        .any(|allowed| allowed == host)
}

fn check_request_host(config: &McpConfig, headers: &HeaderMap) -> Result<(), HostError> {
    match request_host(headers)? {
        None => {
            if configured_base(config).is_some() {
                Ok(())
            } else {
                Err(HostError::Invalid)
            }
        }
        Some((host, _)) => {
            if trusted_host(config, &host) {
                Ok(())
            } else {
                Err(HostError::Untrusted)
            }
        }
    }
}

pub async fn host_gate(State(state): State<ServerState>, request: Request, next: Next) -> Response {
    match check_request_host(&state.config.mcp, request.headers()) {
        Ok(()) => next.run(request).await,
        Err(HostError::Invalid) => ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid Host header",
        )
        .into_response(),
        Err(HostError::Untrusted) => ApiError::forbidden("host not allowed").into_response(),
    }
}

pub fn request_base(config: &McpConfig, headers: &HeaderMap) -> String {
    if let Some(base) = configured_base(config) {
        return base;
    }
    match request_host(headers) {
        Ok(Some((host, authority))) if trusted_host(config, &host) => {
            format!("http://{authority}")
        }
        _ => "http://localhost".to_owned(),
    }
}

fn request_own_origin(config: &McpConfig, headers: &HeaderMap) -> Option<String> {
    if configured_base(config).is_some() {
        return base_origin(&config.public_base_url);
    }
    match request_host(headers) {
        Ok(Some((host, authority))) if trusted_host(config, &host) => {
            normalize_origin(&format!("http://{authority}"))
        }
        _ => None,
    }
}

pub fn origin_allowed(config: &McpConfig, headers: &HeaderMap) -> bool {
    let Some(origin_header) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin_text) = origin_header.to_str() else {
        return false;
    };
    let Some(origin) = normalize_origin(origin_text) else {
        return false;
    };
    if request_own_origin(config, headers).as_deref() == Some(origin.as_str()) {
        return true;
    }
    config
        .allowed_origins
        .iter()
        .filter_map(|allowed| normalize_origin(allowed))
        .any(|allowed| allowed == origin)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_component(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                match (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2])) {
                    (Some(high), Some(low)) => {
                        out.push(high * 16 + low);
                        index += 3;
                    }
                    _ => {
                        out.push(b'%');
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_filters(uri: &Uri) -> UrlFilters {
    let mut filters = UrlFilters::default();
    let Some(query) = uri.query() else {
        return filters;
    };
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = decode_component(raw_key);
        let value = decode_component(raw_value);
        match key.as_str() {
            "toolsets" => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    filters.toolsets = None;
                } else {
                    let selected: BTreeSet<Toolset> = trimmed
                        .split(',')
                        .map(str::trim)
                        .filter(|name| !name.is_empty())
                        .filter_map(Toolset::from_id)
                        .collect();
                    filters.toolsets = Some(selected);
                }
            }
            "read_only" => {
                filters.read_only = matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes"
                );
            }
            _ => {}
        }
    }
    filters
}

fn bearer_header(headers: &HeaderMap) -> Option<(String, String)> {
    let header = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, value) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some((header.to_owned(), value.to_owned()))
}

pub fn challenge_header(base: &str) -> String {
    format!(
        "Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource/mcp\", scope=\"mcp:read\""
    )
}

fn unauthorized_response(base: &str) -> Response {
    let mut response = (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "code": "unauthorized",
            "message": "provide a valid bearer token for the MCP endpoint",
        })),
    )
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&challenge_header(base)) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

fn insufficient_scope_header(scope: Scope) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "Bearer error=\"insufficient_scope\", scope=\"{}\"",
        scope.as_str()
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("Bearer error=\"insufficient_scope\""))
}

fn insufficient_scope_response(scope: Scope, id: Value, message: &str) -> Response {
    let mut response = (
        StatusCode::FORBIDDEN,
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32001,
                "message": message,
                "data": {
                    "error": "insufficient_scope",
                    "required_scope": scope.as_str(),
                },
            },
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, insufficient_scope_header(scope));
    response
}

fn forbidden_no_scope() -> Response {
    let mut response = (
        StatusCode::FORBIDDEN,
        Json(json!({
            "code": "forbidden",
            "message": "this identity has no access level for the MCP endpoint",
        })),
    )
        .into_response();
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        insufficient_scope_header(Scope::Read),
    );
    response
}

fn method_not_allowed_response() -> Response {
    let mut response = (
        StatusCode::METHOD_NOT_ALLOWED,
        Json(json!({
            "code": "method_not_allowed",
            "message": "only POST is supported on /mcp",
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    response
}

pub fn apply_sse_headers(response: &mut Response) {
    let is_sse = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().starts_with("text/event-stream"));
    if is_sse {
        response.headers_mut().insert(
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
    }
}

fn client_info_from_body(value: &Value) -> (Option<String>, Option<String>) {
    let info = value
        .get("params")
        .and_then(|params| params.get("_meta"))
        .and_then(|meta| meta.get("io.modelcontextprotocol/clientInfo"));
    (
        info.and_then(|info| info.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        info.and_then(|info| info.get("version"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    )
}

fn preflight_tool_call(
    gate: &GateState,
    context: &McpRequestContext,
    value: &Value,
    started: Instant,
) -> Option<Response> {
    if value.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = value.get("params")?;
    let name = params.get("name").and_then(Value::as_str)?;
    let resolved = gate.catalogue.get(name)?;
    let required = policy::required_level(&resolved.spec);
    let denied = context.level < required || (context.filters.read_only && required > Level::Read);
    if !denied {
        return None;
    }
    let scope = required.scope();
    let (client_name, client_version) = client_info_from_body(value);
    let org_text = match context.identity.org() {
        Some(org) => Some(org.to_string()),
        None if context.platform_authority => params
            .get("arguments")
            .and_then(|arguments| arguments.get("org_id"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        None => None,
    };
    super::audit::record_tool_call(
        &gate.state,
        &super::audit::AuditEvent {
            tool: name,
            actor_id: &context.actor_id,
            actor_kind: context.actor_kind,
            org_id: org_text.as_deref(),
            client_name: client_name.as_deref(),
            client_version: client_version.as_deref(),
            outcome: "insufficient_scope",
            http_status: Some(403),
            duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        },
    );
    Some(insufficient_scope_response(
        scope,
        value.get("id").cloned().unwrap_or(Value::Null),
        &format!("insufficient scope: requires {}", scope.as_str()),
    ))
}

pub async fn gate(State(gate): State<GateState>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    if method != Method::POST {
        return method_not_allowed_response();
    }
    if !gate.state.config.mcp.enabled {
        return ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "the MCP endpoint is disabled on this instance",
        )
        .into_response();
    }
    if !origin_allowed(&gate.state.config.mcp, request.headers()) {
        return ApiError::forbidden("origin not allowed").into_response();
    }
    let base = request_base(&gate.state.config.mcp, request.headers());
    let Some((authorization, value)) = bearer_header(request.headers()) else {
        return unauthorized_response(&base);
    };
    let identity = match crate::auth::authenticate(&value, &gate.state).await {
        Ok(identity) => identity,
        Err(_) => return unauthorized_response(&base),
    };
    let Some(auth_level) = crate::api::authz::level_of(&gate.state, &identity) else {
        return forbidden_no_scope();
    };
    let level = policy_level(auth_level);
    let filters = parse_filters(request.uri());
    let context = McpRequestContext {
        identity: identity.clone(),
        level,
        actor_id: identity.actor_id(),
        actor_kind: if identity.is_external() {
            "human"
        } else {
            "admin_token"
        },
        platform_authority: identity.has_platform_authority(),
        authorization: Secret::new(authorization),
        filters,
    };
    let (mut parts, body) = request.into_parts();
    let limit = max_body_bytes(&gate.state.config.mcp);
    let bytes = match axum::body::to_bytes(body, limit).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                "the MCP request body exceeds the configured limit",
            )
            .into_response();
        }
    };
    if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        && let Some(response) = preflight_tool_call(&gate, &context, &value, started)
    {
        return response;
    }
    parts.extensions.insert(context);
    let request = Request::from_parts(parts, Body::from(bytes));
    let mut response = next.run(request).await;
    apply_sse_headers(&mut response);
    response
}

pub async fn disabled_endpoint(method: Method) -> Response {
    if method == Method::POST {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "the MCP endpoint is disabled on this instance",
        )
        .into_response()
    } else {
        method_not_allowed_response()
    }
}

pub async fn protected_resource_metadata(
    State(state): State<ServerState>,
    headers: HeaderMap,
) -> Response {
    let base = request_base(&state.config.mcp, &headers);
    Json(json!({
        "resource": format!("{base}/mcp"),
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["mcp:read"],
        "resource_name": "POP Harness MCP",
    }))
    .into_response()
}
