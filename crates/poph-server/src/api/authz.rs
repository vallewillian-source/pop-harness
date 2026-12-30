use std::collections::BTreeMap;

use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use poph_store::{Audience, Level};
use poph_types::OrgId;
use poph_types::config::AuthLevel;

use crate::auth::Identity;
use crate::auth_external::FLOW_SCOPE;
use crate::error::ApiError;
use crate::state::ServerState;

pub const CALENDAR_CONTEXT_SCOPE: &str = "poph:calendar-context";
pub const ACTOR_OFFBOARD_SCOPE: &str = "poph:actor-offboard";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct McpOrigin;

pub(crate) async fn middleware(
    State(state): State<ServerState>,
    request: Request,
    next: Next,
) -> Response {
    if !state.auth.accepts_external() && !state.auth.accepts_tokens() {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let has_credentials = parts.headers.contains_key(AUTHORIZATION);
    let identity = match Identity::from_request_parts(&mut parts, &state).await {
        Ok(identity) => identity,
        Err(error) => {
            if state.auth.accepts_external() || has_credentials {
                return error.into_response();
            }
            return next.run(Request::from_parts(parts, body)).await;
        }
    };
    parts.extensions.insert(identity.clone());
    if let Err(error) = admit(&state, &identity, &parts) {
        return error.into_response();
    }
    next.run(Request::from_parts(parts, body)).await
}

pub(crate) async fn mcp_gate_middleware(
    State(state): State<ServerState>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if path == "/mcp" || path.starts_with("/.well-known/oauth-protected-resource") {
        return next.run(request).await;
    }
    if !state.auth.accepts_tokens() || request.extensions().get::<McpOrigin>().is_some() {
        return next.run(request).await;
    }
    let Some(value) = bearer_value(request.headers()) else {
        return next.run(request).await;
    };
    if !value.starts_with(crate::auth::ORG_PREFIX) && !value.starts_with(crate::auth::GLOBAL_PREFIX)
    {
        return next.run(request).await;
    }
    let Ok(identity) = crate::auth::authenticate(&value, &state).await else {
        return next.run(request).await;
    };
    if matches!(
        &identity,
        Identity::Token {
            audience: Audience::Mcp,
            ..
        }
    ) {
        return ApiError::unauthorized().into_response();
    }
    let mut request = request;
    request.extensions_mut().insert(identity);
    next.run(request).await
}

fn bearer_value(headers: &axum::http::HeaderMap) -> Option<String> {
    let header = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, value) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

pub(crate) fn mcp_origin_gate(parts: &Parts, identity: &Identity) -> Result<(), ApiError> {
    if let Identity::Token {
        audience: Audience::Mcp,
        ..
    } = identity
        && parts.extensions.get::<McpOrigin>().is_none()
    {
        return Err(ApiError::unauthorized());
    }
    Ok(())
}

fn admit(state: &ServerState, identity: &Identity, parts: &Parts) -> Result<(), ApiError> {
    mcp_origin_gate(parts, identity)?;
    let method = parts.method.as_str();
    let path = parts.uri.path();
    if identity.is_external() {
        if identity.has_scope(FLOW_SCOPE) {
            return admit_flow(state, identity, method, path);
        }
        if let Some(scope) = required_scope(method, path) {
            if !identity.has_scope(scope) {
                return Err(ApiError::forbidden(
                    "this identity's scopes do not allow this access",
                ));
            }
            return Ok(());
        }
        let required = required_level(method, path);
        let allowed = level_of(state, identity).is_some_and(|level| rank(level) >= rank(required));
        if allowed {
            return Ok(());
        }
        return Err(ApiError::forbidden(
            "this identity's role does not allow this access level",
        ));
    }
    let required = required_level(method, path);
    let allowed = level_of(state, identity).is_some_and(|level| rank(level) >= rank(required));
    if allowed {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "this token's access level does not allow this action",
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FlowTarget<'a> {
    org: Option<&'a str>,
}

fn admit_flow(
    state: &ServerState,
    identity: &Identity,
    method: &str,
    path: &str,
) -> Result<(), ApiError> {
    let target = flow_route(method, path)
        .ok_or_else(|| ApiError::forbidden("this flow credential is not allowed on this route"))?;
    let own_org = identity
        .org()
        .ok_or_else(|| ApiError::forbidden("this flow credential has no mapped organization"))?
        .to_string();
    if let Some(requested) = target.org
        && requested != own_org.as_str()
    {
        return Err(ApiError::forbidden(
            "this flow credential acts only in its own organization",
        ));
    }
    if !flow_admin(state, identity) {
        return Err(ApiError::forbidden(
            "this flow credential needs the admin role in its mapped organization",
        ));
    }
    Ok(())
}

fn flow_admin(state: &ServerState, identity: &Identity) -> bool {
    match identity {
        Identity::External { roles, .. } => {
            highest_level(roles, &state.config.auth.external.levels)
                .is_some_and(|level| rank(level) >= rank(AuthLevel::Admin))
        }
        Identity::Token { .. } => false,
    }
}

fn flow_route<'a>(method: &str, path: &'a str) -> Option<FlowTarget<'a>> {
    let segments = flow_segments(path)?;
    match segments.as_slice() {
        ["admin", "v1", "orgs"] if is_get_method(method) => Some(FlowTarget { org: None }),
        ["admin", "v1", "orgs", org, tail @ ..] if flow_tail_allowed(method, tail) => {
            Some(FlowTarget { org: Some(org) })
        }
        _ => None,
    }
}

fn flow_segments(path: &str) -> Option<Vec<&str>> {
    let rest = path.strip_prefix('/')?;
    if rest.is_empty() {
        return None;
    }
    let segments: Vec<&str> = rest.split('/').collect();
    let normalized = segments.iter().all(|segment| {
        !segment.is_empty()
            && *segment != "."
            && *segment != ".."
            && !segment.contains('%')
            && !segment.contains('\\')
    });
    normalized.then_some(segments)
}

fn flow_tail_allowed(method: &str, tail: &[&str]) -> bool {
    let get = is_get_method(method);
    match tail {
        ["flows"] => get,
        ["flows", "format"] => method == "POST",
        ["flows", flow] if !flow.is_empty() => get,
        ["flows", flow, "revisions"] if !flow.is_empty() => get,
        ["flows", flow, "revisions", number] if !flow.is_empty() && !number.is_empty() => get,
        ["flows", flow, "diff"] if !flow.is_empty() => get,
        ["flows", flow, "runs"] if !flow.is_empty() => get,
        ["flows", flow, "runs", run] if !flow.is_empty() && !run.is_empty() => get,
        ["agents"] => get,
        ["departments"] => get,
        ["documents"] => get,
        ["documents", file] if !file.is_empty() => get,
        ["agents", agent, "flows"] if !agent.is_empty() => get || method == "PUT",
        ["flows", "authoring", "project"] => method == "POST",
        ["flows", "authoring", "lower"] => method == "POST",
        ["flows", "authoring", "simulate"] => method == "POST",
        ["flow-publications"] => method == "POST",
        ["flow-publications", operation] if !operation.is_empty() => get,
        ["flow-publications", "status", flow] if !flow.is_empty() => method == "PATCH",
        _ => false,
    }
}

fn is_get_method(method: &str) -> bool {
    method == "GET"
}

pub(crate) fn level_of(state: &ServerState, identity: &Identity) -> Option<AuthLevel> {
    match identity {
        Identity::Token {
            org, access_level, ..
        } => Some(token_level(*org, *access_level)),
        Identity::External {
            roles, platform, ..
        } => {
            if *platform {
                Some(AuthLevel::Platform)
            } else {
                highest_level(roles, &state.config.auth.external.levels)
            }
        }
    }
}

fn token_level(org: Option<OrgId>, access_level: Option<Level>) -> AuthLevel {
    if org.is_none() {
        return AuthLevel::Platform;
    }
    match access_level {
        Some(Level::Read) => AuthLevel::Read,
        Some(Level::Write) => AuthLevel::Write,
        Some(Level::Admin) | None => AuthLevel::Admin,
    }
}

pub(crate) fn required_level(method: &str, path: &str) -> AuthLevel {
    if is_platform_route(method, path) {
        return AuthLevel::Platform;
    }
    if is_personal_read_route(method, path) {
        return AuthLevel::Read;
    }
    if is_admin_route(method, path) {
        return AuthLevel::Admin;
    }
    if matches!(method, "GET" | "HEAD" | "OPTIONS") {
        return AuthLevel::Read;
    }
    AuthLevel::Write
}

pub(crate) fn required_scope(method: &str, path: &str) -> Option<&'static str> {
    if method == "POST" && path == "/v1/internal/actors/offboard" {
        return Some(ACTOR_OFFBOARD_SCOPE);
    }
    if !matches!(method, "GET" | "HEAD") {
        return None;
    }
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let calendar = matches!(
        segments.as_slice(),
        ["v1", "internal", "calendars", "agents"]
    ) || matches!(
        segments.as_slice(),
        ["v1", "internal", "calendars", "context", case] if !case.is_empty()
    );
    calendar.then_some(CALENDAR_CONTEXT_SCOPE)
}

pub(crate) fn offboarding_org(identity: &Identity) -> Result<OrgId, ApiError> {
    let Identity::External {
        roles, org, scopes, ..
    } = identity
    else {
        return Err(ApiError::forbidden(
            "actor offboarding requires an external service identity",
        ));
    };
    if !roles.is_empty() {
        return Err(ApiError::forbidden(
            "actor offboarding requires a token without a role",
        ));
    }
    if !scopes.iter().any(|scope| scope == ACTOR_OFFBOARD_SCOPE) {
        return Err(ApiError::forbidden(
            "this identity's scopes do not include `poph:actor-offboard`",
        ));
    }
    org.ok_or_else(|| {
        ApiError::forbidden("this token carries no organization: actor offboarding needs one")
    })
}

pub(crate) fn calendar_org(identity: &Identity) -> Result<OrgId, ApiError> {
    if !identity.has_scope(CALENDAR_CONTEXT_SCOPE) {
        return Err(ApiError::forbidden(
            "this identity's scopes do not include `poph:calendar-context`",
        ));
    }
    identity.org().ok_or_else(|| {
        ApiError::forbidden("this token carries no organization: the calendar reads need one")
    })
}

fn is_personal_read_route(method: &str, path: &str) -> bool {
    if method != "POST" {
        return false;
    }
    let segments: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    matches!(
        segments.as_slice(),
        ["admin", "v1", "orgs", org, conversations, conversation, "read"]
            if !org.is_empty()
                && !conversation.is_empty()
                && matches!(*conversations, "conversations" | "internal-conversations")
    ) || matches!(
        segments.as_slice(),
        ["admin", "v1", "orgs", org, "assistant", "threads"] if !org.is_empty()
    ) || matches!(
        segments.as_slice(),
        ["admin", "v1", "orgs", org, "assistant", "threads", thread, "messages"]
            if !org.is_empty() && !thread.is_empty()
    ) || matches!(
        segments.as_slice(),
        ["admin", "v1", "orgs", org, "assistant", "turns", turn, "cancel"]
            if !org.is_empty() && !turn.is_empty()
    ) || matches!(
        segments.as_slice(),
        ["admin", "v1", "orgs", org, "assistant", "turns", turn, "ui-results"]
            if !org.is_empty() && !turn.is_empty()
    )
}

fn is_platform_route(method: &str, path: &str) -> bool {
    if method == "POST" && matches!(path, "/admin/v1/orgs" | "/admin/v1/orgs/example") {
        return true;
    }
    if method == "POST" && path == "/admin/v1/cluster/reload" {
        return true;
    }
    matches!(
        (method, path),
        ("GET" | "PUT", "/admin/v1/instance/model")
            | ("POST", "/admin/v1/instance/model/test")
            | ("GET", "/admin/v1/instance/update")
    )
}

fn is_admin_route(method: &str, path: &str) -> bool {
    if is_org_resource(path, "tokens") {
        return true;
    }
    if is_org_resource(path, "backup") {
        return true;
    }
    if is_mcp_settings_route(method, path) {
        return true;
    }
    method == "DELETE" && is_org_root(path)
}

fn is_mcp_settings_route(method: &str, path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    let segments: Vec<&str> = trimmed.trim_start_matches('/').split('/').collect();
    match segments.as_slice() {
        ["admin", "v1", "orgs", id, "mcp"] if !id.is_empty() => method == "PUT",
        ["admin", "v1", "orgs", id, "mcp", "activity"] if !id.is_empty() => true,
        _ => false,
    }
}

fn is_org_resource(path: &str, resource: &str) -> bool {
    let mut segments = path.trim_start_matches('/').split('/');
    matches!(
        (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next()
        ),
        (Some("admin"), Some("v1"), Some("orgs"), Some(id), Some(name))
            if !id.is_empty() && name == resource
    )
}

fn is_org_root(path: &str) -> bool {
    let mut segments = path.trim_start_matches('/').split('/');
    matches!(
        (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next()
        ),
        (Some("admin"), Some("v1"), Some("orgs"), Some(id), None) if !id.is_empty()
    )
}

fn highest_level(roles: &[String], levels: &BTreeMap<String, AuthLevel>) -> Option<AuthLevel> {
    roles
        .iter()
        .filter_map(|role| levels.get(role).copied())
        .max_by_key(|level| rank(*level))
}

fn rank(level: AuthLevel) -> u8 {
    match level {
        AuthLevel::Read => 0,
        AuthLevel::Write => 1,
        AuthLevel::Admin => 2,
        AuthLevel::Platform => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_methods_and_routes() {
        assert_eq!(required_level("GET", "/admin/v1/orgs"), AuthLevel::Read);
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/agents"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/agents"),
            AuthLevel::Write
        );
        assert_eq!(
            required_level("DELETE", "/admin/v1/orgs/abc"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/tokens"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/tokens"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/backup"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/backup/import"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/usage/tokens"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/conversations/c1/read"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/internal-conversations/c1/read"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/conversations/c1/takeover"),
            AuthLevel::Write
        );
        assert_eq!(
            required_level(
                "PUT",
                "/admin/v1/orgs/abc/conversations/c1/messages/m1/reaction"
            ),
            AuthLevel::Write
        );
        assert_eq!(
            required_level(
                "DELETE",
                "/admin/v1/orgs/abc/conversations/c1/messages/m1/reaction"
            ),
            AuthLevel::Write
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/conversations/c1/reactions"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/assistant/threads"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/assistant/threads"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/assistant/threads/t1/messages"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("PATCH", "/admin/v1/orgs/abc/assistant/threads/t1"),
            AuthLevel::Write
        );
        assert_eq!(
            required_level("DELETE", "/admin/v1/orgs/abc/assistant/threads/t1"),
            AuthLevel::Write
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/assistant/turns/t1/cancel"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/abc/assistant/turns/t1/ui-results"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("POST", "/admin/v1/orgs/example"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("POST", "/admin/v1/cluster/reload"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("GET", "/admin/v1/instance/model"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("PUT", "/admin/v1/instance/model"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("POST", "/admin/v1/instance/model/test"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level("GET", "/admin/v1/instance/update"),
            AuthLevel::Platform
        );
        assert_eq!(
            required_level(
                "GET",
                "/admin/v1/orgs/abc/agents/019c2f4e-0000-7000-8000-000000000002/avatar"
            ),
            AuthLevel::Read
        );
        assert_eq!(
            required_level(
                "PUT",
                "/admin/v1/orgs/abc/agents/019c2f4e-0000-7000-8000-000000000002/avatar"
            ),
            AuthLevel::Write
        );
        assert_eq!(
            required_level(
                "DELETE",
                "/admin/v1/orgs/abc/agents/019c2f4e-0000-7000-8000-000000000002/avatar"
            ),
            AuthLevel::Write
        );
        assert_eq!(
            required_level(
                "PATCH",
                "/admin/v1/orgs/abc/agents/019c2f4e-0000-7000-8000-000000000002"
            ),
            AuthLevel::Write
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/mcp"),
            AuthLevel::Read
        );
        assert_eq!(
            required_level("PUT", "/admin/v1/orgs/abc/mcp"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/mcp/activity"),
            AuthLevel::Admin
        );
        assert_eq!(
            required_level("GET", "/admin/v1/orgs/abc/events/page"),
            AuthLevel::Read
        );
    }

    #[test]
    fn token_level_is_capped_by_the_access_level() {
        let org = OrgId::generate();
        assert_eq!(token_level(Some(org), Some(Level::Read)), AuthLevel::Read);
        assert_eq!(token_level(Some(org), Some(Level::Write)), AuthLevel::Write);
        assert_eq!(token_level(Some(org), Some(Level::Admin)), AuthLevel::Admin);
        assert_eq!(token_level(Some(org), None), AuthLevel::Admin);
        assert_eq!(token_level(None, None), AuthLevel::Platform);
    }

    #[test]
    fn mcp_token_is_rejected_on_rest_without_the_internal_origin_marker() {
        let identity = Identity::Token {
            token_id: None,
            label: "mcp".to_owned(),
            org: Some(OrgId::generate()),
            access_level: Some(Level::Read),
            audience: Audience::Mcp,
        };
        let plain = axum::http::Request::builder()
            .body(())
            .expect("request")
            .into_parts()
            .0;
        assert_eq!(
            mcp_origin_gate(&plain, &identity)
                .expect_err("mcp token on REST")
                .status(),
            axum::http::StatusCode::UNAUTHORIZED
        );
        let internal = axum::http::Request::builder()
            .extension(McpOrigin)
            .body(())
            .expect("request")
            .into_parts()
            .0;
        assert!(mcp_origin_gate(&internal, &identity).is_ok());
        let api = Identity::Token {
            token_id: None,
            label: "api".to_owned(),
            org: Some(OrgId::generate()),
            access_level: None,
            audience: Audience::Api,
        };
        assert!(mcp_origin_gate(&plain, &api).is_ok());
    }

    #[test]
    fn unknown_roles_map_to_nothing() {
        let levels = BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
        ]);
        assert_eq!(highest_level(&["unknown".to_owned()], &levels), None);
        assert_eq!(
            highest_level(&["viewer".to_owned(), "operator".to_owned()], &levels),
            Some(AuthLevel::Write)
        );
    }

    #[test]
    fn only_the_offboarding_post_asks_for_the_offboarding_scope() {
        assert_eq!(
            required_scope("POST", "/v1/internal/actors/offboard"),
            Some(ACTOR_OFFBOARD_SCOPE)
        );
        assert_eq!(
            required_scope("POST", "/v1/internal/actors/offboard/"),
            None
        );
        assert_eq!(required_scope("GET", "/v1/internal/actors/offboard"), None);
        assert_eq!(
            required_scope("POST", "/v1/internal/actors/offboard/extra"),
            None
        );
    }

    #[test]
    fn only_the_calendar_reads_ask_for_the_service_scope() {
        assert_eq!(
            required_scope("GET", "/v1/internal/calendars/agents"),
            Some(CALENDAR_CONTEXT_SCOPE)
        );
        assert_eq!(
            required_scope(
                "GET",
                "/v1/internal/calendars/context/019c2f4e-0000-7000-8000-000000000000"
            ),
            Some(CALENDAR_CONTEXT_SCOPE)
        );
        assert_eq!(
            required_scope("GET", "/v1/internal/calendars/context/"),
            None
        );
        assert_eq!(
            required_scope("POST", "/v1/internal/calendars/agents"),
            None
        );
        assert_eq!(required_scope("GET", "/admin/v1/orgs/abc/agents"), None);
    }

    fn external(scopes: &[&str], org: Option<OrgId>) -> Identity {
        Identity::External {
            issuer: "https://auth.example.test".to_owned(),
            subject: "usr_0123456789abcdef".to_owned(),
            name: None,
            org,
            roles: Vec::new(),
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
            sid: None,
            auth_time: None,
            issued_at: 0,
            platform: false,
        }
    }

    #[test]
    fn the_calendar_scope_needs_a_mapped_org() {
        let org = OrgId::generate();
        let allowed =
            calendar_org(&external(&["poph:calendar-context"], Some(org))).expect("scope and org");
        assert_eq!(allowed, org);
        assert_eq!(
            calendar_org(&external(&["poph:platform"], Some(org)))
                .expect_err("other scope")
                .status(),
            axum::http::StatusCode::FORBIDDEN
        );
        assert_eq!(
            calendar_org(&external(&["poph:calendar-context"], None))
                .expect_err("no org")
                .status(),
            axum::http::StatusCode::FORBIDDEN
        );
        assert_eq!(
            calendar_org(&Identity::Token {
                token_id: None,
                label: "global".to_owned(),
                org: None,
                access_level: None,
                audience: Audience::Api,
            })
            .expect_err("token identity")
            .status(),
            axum::http::StatusCode::FORBIDDEN
        );
    }

    const FLOW_ORG: &str = "019c2f4e-0000-7000-8000-000000000000";

    fn flow_path(tail: &str) -> String {
        format!("/admin/v1/orgs/{FLOW_ORG}{tail}")
    }

    #[test]
    fn flow_matrix_admits_only_the_contracted_routes() {
        for (method, tail) in [
            ("GET", "/flows"),
            ("GET", "/flows/019c2f4e-0000-7000-8000-000000000001"),
            (
                "GET",
                "/flows/019c2f4e-0000-7000-8000-000000000001/revisions",
            ),
            (
                "GET",
                "/flows/019c2f4e-0000-7000-8000-000000000001/revisions/3",
            ),
            ("GET", "/flows/019c2f4e-0000-7000-8000-000000000001/diff"),
            ("GET", "/flows/019c2f4e-0000-7000-8000-000000000001/runs"),
            (
                "GET",
                "/flows/019c2f4e-0000-7000-8000-000000000001/runs/run-1",
            ),
            ("GET", "/agents"),
            ("GET", "/departments"),
            ("GET", "/documents"),
            ("GET", "/documents/019c2f4e-0000-7000-8000-000000000009"),
            ("GET", "/agents/019c2f4e-0000-7000-8000-000000000002/flows"),
            ("PUT", "/agents/019c2f4e-0000-7000-8000-000000000002/flows"),
            ("POST", "/flows/authoring/project"),
            ("POST", "/flows/authoring/lower"),
            ("POST", "/flows/authoring/simulate"),
            ("POST", "/flows/format"),
            ("POST", "/flow-publications"),
            ("GET", "/flow-publications/operation-1"),
            (
                "PATCH",
                "/flow-publications/status/019c2f4e-0000-7000-8000-000000000001",
            ),
        ] {
            assert!(
                flow_route(method, &flow_path(tail)).is_some(),
                "{method} {tail} must be inside the flow matrix"
            );
        }
        assert_eq!(
            flow_route("GET", "/admin/v1/orgs"),
            Some(FlowTarget { org: None })
        );
        assert_eq!(
            flow_route("GET", &flow_path("/flows")),
            Some(FlowTarget {
                org: Some(FLOW_ORG)
            })
        );
    }

    #[test]
    fn flow_matrix_denies_platform_unrelated_case_and_mutating_routes() {
        for (method, path) in [
            ("POST", "/admin/v1/orgs".to_owned()),
            ("POST", "/admin/v1/cluster/reload".to_owned()),
            ("HEAD", "/admin/v1/orgs".to_owned()),
            ("HEAD", flow_path("/flows")),
            ("DELETE", flow_path("")),
            ("GET", flow_path("/cases")),
            ("GET", flow_path("/cases/case-1")),
            ("POST", flow_path("/cases/case-1/flow-runs")),
            ("POST", flow_path("/cases/case-1/flow-runs/run-1/actions")),
            ("POST", flow_path("/cases/case-1/flow-runs/run-1/abandon")),
            ("POST", flow_path("/cases/case-1/close")),
            ("POST", flow_path("/flows")),
            (
                "PATCH",
                flow_path("/flows/019c2f4e-0000-7000-8000-000000000001"),
            ),
            (
                "DELETE",
                flow_path("/flows/019c2f4e-0000-7000-8000-000000000001"),
            ),
            (
                "POST",
                flow_path("/flows/019c2f4e-0000-7000-8000-000000000001/publish"),
            ),
            ("POST", flow_path("/flows/validate")),
            (
                "GET",
                flow_path("/flows/019c2f4e-0000-7000-8000-000000000001/preview"),
            ),
            ("GET", flow_path("/tokens")),
            ("POST", flow_path("/tokens")),
            ("GET", flow_path("/backup")),
            (
                "GET",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002"),
            ),
            (
                "PATCH",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002"),
            ),
            (
                "GET",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002/avatar"),
            ),
            (
                "PUT",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002/avatar"),
            ),
            (
                "DELETE",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002/avatar"),
            ),
            (
                "POST",
                flow_path("/agents/019c2f4e-0000-7000-8000-000000000002/flows"),
            ),
            ("GET", flow_path("/products")),
            ("GET", "/admin/v1/ui-config".to_owned()),
            ("POST", flow_path("/documents")),
            (
                "PUT",
                flow_path("/documents/019c2f4e-0000-7000-8000-000000000009"),
            ),
            (
                "DELETE",
                flow_path("/documents/019c2f4e-0000-7000-8000-000000000009"),
            ),
            (
                "GET",
                flow_path(
                    "/agents/019c2f4e-0000-7000-8000-000000000002/files/019c2f4e-0000-7000-8000-000000000009/fields",
                ),
            ),
            (
                "PUT",
                flow_path(
                    "/agents/019c2f4e-0000-7000-8000-000000000002/files/019c2f4e-0000-7000-8000-000000000009/fields",
                ),
            ),
            (
                "POST",
                flow_path(
                    "/agents/019c2f4e-0000-7000-8000-000000000002/files/019c2f4e-0000-7000-8000-000000000009/fields/preview",
                ),
            ),
        ] {
            assert!(
                flow_route(method, &path).is_none(),
                "{method} {path} must stay outside the flow matrix"
            );
        }
    }

    #[test]
    fn flow_matrix_rejects_other_path_shapes() {
        for shape in [
            format!("{}/", flow_path("/flows")),
            flow_path("/flows/"),
            flow_path("/flows/."),
            flow_path("/flows/.."),
            flow_path("/cases/../flows"),
            flow_path("/flows/../cases"),
            format!("/admin//v1/orgs/{FLOW_ORG}/flows"),
            format!("/admin/v1/orgs/{FLOW_ORG}//flows"),
            format!("/admin/v1/orgs//{FLOW_ORG}/flows"),
            format!("/admin/v1/orgs/{FLOW_ORG}/%66lows"),
            format!("/admin/v1/orgs/{FLOW_ORG}/fl%6Fws"),
            format!("/admin\\v1\\orgs\\{FLOW_ORG}\\flows"),
            format!("admin/v1/orgs/{FLOW_ORG}/flows"),
            format!("/admin/v1/orgs/{FLOW_ORG}/flows?x=1"),
        ] {
            assert!(
                flow_route("GET", &shape).is_none(),
                "{shape} must not be normalized into the flow matrix"
            );
        }
        assert!(flow_route("get", &flow_path("/flows")).is_none());
        assert!(flow_route("POST", &flow_path("/flows/authoring/project/")).is_none());
    }

    #[test]
    fn offboarding_needs_the_exact_scope_an_org_and_no_role() {
        let org = OrgId::generate();
        let mut identity = external(&[ACTOR_OFFBOARD_SCOPE], Some(org));
        assert_eq!(offboarding_org(&identity).expect("scope and org"), org);
        identity = external(&["poph:platform"], Some(org));
        assert_eq!(
            offboarding_org(&identity)
                .expect_err("other scope")
                .status(),
            axum::http::StatusCode::FORBIDDEN
        );
        identity = external(&[ACTOR_OFFBOARD_SCOPE], None);
        assert_eq!(
            offboarding_org(&identity).expect_err("no org").status(),
            axum::http::StatusCode::FORBIDDEN
        );
        let mut with_role = external(&[ACTOR_OFFBOARD_SCOPE], Some(org));
        if let Identity::External { roles, .. } = &mut with_role {
            roles.push("admin".to_owned());
        }
        assert_eq!(
            offboarding_org(&with_role).expect_err("role").status(),
            axum::http::StatusCode::FORBIDDEN
        );
        assert_eq!(
            offboarding_org(&Identity::Token {
                token_id: None,
                label: "global".to_owned(),
                org: None,
                access_level: None,
                audience: Audience::Api,
            })
            .expect_err("token identity")
            .status(),
            axum::http::StatusCode::FORBIDDEN
        );
    }
}
