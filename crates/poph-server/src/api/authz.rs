use std::collections::BTreeMap;

use axum::extract::{FromRequestParts, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use poph_types::OrgId;
use poph_types::config::AuthLevel;

use crate::auth::Identity;
use crate::error::ApiError;
use crate::state::ServerState;

pub const CALENDAR_CONTEXT_SCOPE: &str = "poph:calendar-context";

pub(crate) async fn middleware(
    State(state): State<ServerState>,
    request: Request,
    next: Next,
) -> Response {
    if !state.auth.accepts_external() {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let identity = match Identity::from_request_parts(&mut parts, &state).await {
        Ok(identity) => identity,
        Err(error) => return error.into_response(),
    };
    if identity.is_external() {
        if let Some(scope) = required_scope(parts.method.as_str(), parts.uri.path()) {
            if !identity.has_scope(scope) {
                return ApiError::forbidden("this identity's scopes do not allow this access")
                    .into_response();
            }
            return next.run(Request::from_parts(parts, body)).await;
        }
        let required = required_level(parts.method.as_str(), parts.uri.path());
        let allowed =
            level_of(&state, &identity).is_some_and(|level| rank(level) >= rank(required));
        if !allowed {
            return ApiError::forbidden("this identity's role does not allow this access level")
                .into_response();
        }
    }
    next.run(Request::from_parts(parts, body)).await
}

pub(crate) fn level_of(state: &ServerState, identity: &Identity) -> Option<AuthLevel> {
    match identity {
        Identity::Token { org: None, .. } => Some(AuthLevel::Platform),
        Identity::Token { .. } => Some(AuthLevel::Admin),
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
    if method == "POST" && path == "/admin/v1/orgs" {
        return true;
    }
    if method == "POST" && path == "/admin/v1/cluster/reload" {
        return true;
    }
    false
}

fn is_admin_route(method: &str, path: &str) -> bool {
    if is_org_resource(path, "tokens") {
        return true;
    }
    if is_org_resource(path, "backup") {
        return true;
    }
    method == "DELETE" && is_org_root(path)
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
            required_level("POST", "/admin/v1/cluster/reload"),
            AuthLevel::Platform
        );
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
            })
            .expect_err("token identity")
            .status(),
            axum::http::StatusCode::FORBIDDEN
        );
    }
}
