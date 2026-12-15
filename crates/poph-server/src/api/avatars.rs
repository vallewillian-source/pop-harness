use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use poph_store::{AvatarKey, AvatarKind};
use poph_types::{ConversationId, OrgId};
use serde::Deserialize;
use serde_json::Value;

use super::conversations::require_visible;
use super::members::visibility_of;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const MAX_AGE_SECONDS: i64 = 86_400;
const CACHE_CONTROL_PREFIX: &str = "private, max-age=";
const AVATAR_CSP: &str = "default-src 'none'; sandbox";

pub fn routes() -> Router<ServerState> {
    Router::new().route(
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/avatar",
        get(avatar),
    )
}

#[derive(Debug, Deserialize)]
pub struct AvatarPath {
    org_id: String,
    conversation_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct AvatarQuery {
    kind: Option<String>,
    v: Option<String>,
}

fn parse_kind(raw: Option<&str>) -> Result<AvatarKind, ApiError> {
    match raw {
        None => Ok(AvatarKind::Contact),
        Some("contact") => Ok(AvatarKind::Contact),
        Some("account") => Ok(AvatarKind::Account),
        Some(_) => Err(ApiError::validation("kind", "use contact or account")),
    }
}

fn integration_phone(configuration: &Value) -> Option<String> {
    configuration
        .get("phone")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|phone| !phone.is_empty())
        .map(str::to_owned)
}

fn avatar_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "avatar_unavailable",
        "no avatar is available for this conversation",
    )
}

fn conversation_not_found(id: ConversationId) -> ApiError {
    ApiError::not_found("conversation", &id.to_string())
}

fn if_none_match_matches(headers: &HeaderMap, version: &str) -> bool {
    let Some(value) = headers.get(header::IF_NONE_MATCH) else {
        return false;
    };
    let Ok(text) = value.to_str() else {
        return false;
    };
    let expected = format!("\"{version}\"");
    text.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*" || candidate.trim_start_matches("W/").trim() == expected
    })
}

fn security_headers(headers: &mut HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(AVATAR_CSP),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
}

fn cache_headers(headers: &mut HeaderMap, etag: HeaderValue, cache_control: HeaderValue) {
    headers.insert(header::CACHE_CONTROL, cache_control);
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Authorization"));
    security_headers(headers);
}

fn cache_control(valid_until: i64, now: i64) -> HeaderValue {
    let remaining_ms = valid_until.saturating_sub(now);
    let seconds = (remaining_ms / 1000).clamp(0, MAX_AGE_SECONDS);
    HeaderValue::from_str(&format!("{CACHE_CONTROL_PREFIX}{seconds}"))
        .unwrap_or_else(|_| HeaderValue::from_static("private, max-age=0"))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/avatar", tag="conversations", operation_id="conversations_avatar", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("kind"=Option<String>, Query), ("v"=Option<String>, Query), ("If-None-Match"=Option<String>, Header)), responses((status=200, description="Avatar image bytes with the detected image Content-Type", body=Vec<u8>, content_type="image/*"), (status=304, description="Avatar not modified: the ETag matches If-None-Match"), (status=400, description="Invalid avatar kind or identifier", body=crate::error::ErrorResponse), (status=404, description="Conversation not visible or not WhatsApp, or the avatar is unavailable", body=crate::error::ErrorResponse)))]
pub async fn avatar(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<AvatarPath>,
    Query(query): Query<AvatarQuery>,
    headers: HeaderMap,
) -> Response {
    let response = match avatar_inner(&state, ident, path, query, headers).await {
        Ok(response) => response,
        Err(error) => error.into_response(),
    };
    match response.status().as_u16() {
        200 => state.metrics.avatars.route_200.increment(1),
        304 => state.metrics.avatars.route_304.increment(1),
        404 => state.metrics.avatars.route_404.increment(1),
        _ => state.metrics.avatars.route_other.increment(1),
    }
    response
}

async fn avatar_inner(
    state: &ServerState,
    ident: Identity,
    path: AvatarPath,
    query: AvatarQuery,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&path.conversation_id)?;
    let AvatarQuery { kind, v } = query;
    let _ = v;
    let kind = parse_kind(kind.as_deref())?;
    let conversation = state.store.conversations().get(org, conversation_id)?;
    let visibility = visibility_of(state, org, &ident)?;
    require_visible(state, org, &visibility, &conversation)?;
    if conversation.channel != "whatsapp" {
        return Err(conversation_not_found(conversation.id));
    }
    let Some(integration) = conversation.integration_id else {
        return Err(conversation_not_found(conversation.id));
    };
    let Some(peer) = conversation
        .external_peer
        .as_deref()
        .filter(|peer| !peer.trim().is_empty())
    else {
        return Err(conversation_not_found(conversation.id));
    };
    let Some(channel) = state
        .store
        .channel_integration(org, integration)?
        .filter(|channel| channel.kind == "whatsapp")
    else {
        return Err(conversation_not_found(conversation.id));
    };
    let key = match kind {
        AvatarKind::Contact => AvatarKey::contact(integration, peer.to_owned()),
        AvatarKind::Account => {
            let admin = state
                .store
                .get_integration(org, channel.agent_id, integration)?;
            let Some(phone) = integration_phone(&admin.configuration) else {
                return Err(avatar_unavailable());
            };
            AvatarKey::account(integration, phone)
        }
    };
    let now = state.store.now();
    let lookup = state.store.avatars().lookup(org, &key, now)?;
    if lookup.needs_refresh {
        state
            .avatar_sync
            .request(org, integration, kind, key.identity_key.clone());
    }
    let Some(entry) = lookup.entry else {
        return Err(avatar_unavailable());
    };
    state.store.avatars().touch_requested(org, &key, now)?;
    let etag = HeaderValue::from_str(&format!("\"{}\"", entry.version))
        .map_err(|_| ApiError::internal())?;
    let cache_control = cache_control(entry.valid_until, now);
    if if_none_match_matches(&headers, &entry.version) {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        cache_headers(response.headers_mut(), etag, cache_control);
        return Ok(response);
    }
    let folder = state.config.avatars_folder();
    let sha256 = entry.sha256.clone();
    let limit = state.config.avatars.max_bytes;
    let bytes =
        tokio::task::spawn_blocking(move || poph_files::blob::read(&folder, org, &sha256, limit))
            .await
            .map_err(|_| ApiError::internal())?
            .map_err(|error| {
                tracing::warn!(org = %org, reason = %error, "avatar content unavailable");
                state
                    .avatar_sync
                    .request(org, integration, kind, key.identity_key.clone());
                avatar_unavailable()
            })?;
    let mime = HeaderValue::from_str(&entry.mime).map_err(|_| ApiError::internal())?;
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, mime);
    out.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("inline; filename=\"avatar\""),
    );
    cache_headers(out, etag, cache_control);
    Ok(response)
}
