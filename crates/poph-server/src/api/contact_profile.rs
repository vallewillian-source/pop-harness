use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use poph_store::{AdminIntegration, AvatarKey, AvatarKind, ContactDetail, StoreError};
use poph_types::{DomainError, OrgId};
use serde::Deserialize;
use serde_json::Value;

use super::contacts::{
    ContactDetailJson, contact_not_found, contact_visibility, detail_json, kind_has_contacts,
};
use super::members::Authority;
use crate::auth::Identity;
use crate::contact_profile::{ProfileTarget, refresh_contact_profile};
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const MAX_AGE_SECONDS: i64 = 86_400;
const CACHE_CONTROL_PREFIX: &str = "private, max-age=";
const AVATAR_CSP: &str = "default-src 'none'; sandbox";

#[derive(Debug, Clone, Deserialize)]
pub struct ContactProfilePath {
    org_id: String,
    contact_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct ContactAvatarQuery {
    v: Option<String>,
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh",
            post(refresh),
        )
        .route(
            "/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar",
            get(avatar),
        )
}

fn channel_connected(channel: &AdminIntegration) -> bool {
    channel.status == "active" && channel.connection_state == "connected"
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
        "no avatar is available for this contact",
    )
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

fn load_detail(
    state: &ServerState,
    org: OrgId,
    visibility: &super::contacts::ContactVisibility,
    contact_id: &str,
) -> Result<Option<ContactDetail>, ApiError> {
    Ok(state.store.contacts().detail(
        org,
        &visibility.access,
        &visibility.conversations,
        contact_id,
    )?)
}

async fn profile_target(
    state: &ServerState,
    org: OrgId,
    detail: &ContactDetail,
) -> Result<Option<ProfileTarget>, ApiError> {
    for origin in &detail.origins {
        let Some(integration) = origin.integration_id else {
            continue;
        };
        if origin.external_key.trim().is_empty() {
            continue;
        }
        let channel = match state.store.get_org_integration(org, integration) {
            Ok(channel) => channel,
            Err(StoreError::Domain(DomainError::NotFound { .. })) => continue,
            Err(error) => return Err(error.into()),
        };
        if !channel_connected(&channel) {
            continue;
        }
        if !kind_has_contacts(state, &channel.kind).await {
            continue;
        }
        return Ok(Some(ProfileTarget {
            integration_id: integration,
            external_key: origin.external_key.clone(),
            phone: origin.phone.clone(),
            alias: origin.alias.clone(),
            line_phone: integration_phone(&channel.configuration),
            details_at: origin.details_at,
        }));
    }
    Ok(None)
}

#[utoipa::path(operation_id = "org_contact_refresh", post, path = "/admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("contact_id" = String, Path)), responses((status = 200, description = "Stored contact detail, refreshed from the channel profile when due and within the per-channel limits", body = ContactDetailJson), (status = 403, description = "Read level cannot refresh contact details", body = crate::error::ErrorResponse), (status = 404, description = "Contact not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn refresh(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<ContactProfilePath>,
) -> Result<Json<ContactDetailJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let contact_id = path.contact_id.trim();
    if contact_id.is_empty() {
        return Err(contact_not_found(contact_id));
    }
    let visibility = contact_visibility(&state, org, &ident)?;
    if visibility.actor.authority == Authority::Viewer {
        return Err(ApiError::forbidden(
            "read level cannot refresh contact details",
        ));
    }
    let Some(detail) = load_detail(&state, org, &visibility, contact_id)? else {
        return Err(contact_not_found(contact_id));
    };
    let Some(target) = profile_target(&state, org, &detail).await? else {
        return Ok(Json(detail_json(detail)));
    };
    let now = state.store.now();
    if target.is_fresh(now) {
        return Ok(Json(detail_json(detail)));
    }
    let _guard = state
        .contact_profile
        .acquire(org, target.integration_id, &target.external_key)
        .await;
    let Some(current) = load_detail(&state, org, &visibility, contact_id)? else {
        return Err(contact_not_found(contact_id));
    };
    let Some(current_target) = profile_target(&state, org, &current).await? else {
        return Ok(Json(detail_json(current)));
    };
    let now = state.store.now();
    if current_target.is_fresh(now) {
        return Ok(Json(detail_json(current)));
    }
    let has_client = state
        .whatsapp_resolver()
        .by_integration(org, current_target.integration_id)
        .and_then(|channel| channel.client)
        .is_some();
    if !has_client {
        return Ok(Json(detail_json(current)));
    }
    if !state
        .contact_profile
        .take_rate(org, current_target.integration_id, now)
    {
        return Ok(Json(detail_json(current)));
    }
    let _ = refresh_contact_profile(&state, org, &current_target).await;
    let Some(latest) = load_detail(&state, org, &visibility, contact_id)? else {
        return Err(contact_not_found(contact_id));
    };
    Ok(Json(detail_json(latest)))
}

#[utoipa::path(operation_id = "org_contact_avatar", get, path = "/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("contact_id" = String, Path), ("v" = Option<String>, Query), ("If-None-Match" = Option<String>, Header)), responses((status = 200, description = "Avatar image bytes with the detected image Content-Type", body = Vec<u8>, content_type = "image/*"), (status = 304, description = "Avatar not modified: the ETag matches If-None-Match"), (status = 404, description = "Contact or origin not visible, or the avatar is unavailable", body = crate::error::ErrorResponse)))]
pub async fn avatar(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<ContactProfilePath>,
    Query(query): Query<ContactAvatarQuery>,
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
    path: ContactProfilePath,
    query: ContactAvatarQuery,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let _ = query.v;
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let contact_id = path.contact_id.trim();
    if contact_id.is_empty() {
        return Err(contact_not_found(contact_id));
    }
    let visibility = contact_visibility(state, org, &ident)?;
    let Some(detail) = load_detail(state, org, &visibility, contact_id)? else {
        return Err(contact_not_found(contact_id));
    };
    let origin = detail
        .origins
        .iter()
        .find(|origin| origin.integration_id.is_some() && origin.avatar_version.is_some())
        .or_else(|| {
            detail.origins.iter().find(|origin| {
                origin.integration_id.is_some() && !origin.external_key.trim().is_empty()
            })
        });
    let Some(origin) = origin else {
        return Err(avatar_unavailable());
    };
    let Some(integration) = origin.integration_id else {
        return Err(avatar_unavailable());
    };
    let key = AvatarKey::contact(integration, origin.external_key.clone());
    let now = state.store.now();
    let lookup = state.store.avatars().lookup(org, &key, now)?;
    if lookup.needs_refresh {
        state.avatar_sync.request_list(
            org,
            integration,
            AvatarKind::Contact,
            key.identity_key.clone(),
        );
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
                tracing::warn!(org = %org, reason = %error, "contact avatar content unavailable");
                state.avatar_sync.request_list(
                    org,
                    integration,
                    AvatarKind::Contact,
                    key.identity_key.clone(),
                );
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
