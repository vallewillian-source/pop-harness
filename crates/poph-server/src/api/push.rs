#![doc = "Web Push subscriptions (VAPID): registration, removal, public key and delivery to the PWA."]
#![doc = ""]
#![doc = "`GET /admin/v1/orgs/{org_id}/push/key` publishes the VAPID public key the browser needs to subscribe; it answers `enabled: false` when the server has no VAPID key pair, and the Console then leaves push off. `POST /admin/v1/orgs/{org_id}/push/subscriptions` stores the browser subscription (`endpoint` plus the `p256dh` and `auth` keys) for the authenticated actor, and repeating the same endpoint updates the actor and the keys instead of creating a second row. `DELETE /admin/v1/orgs/{org_id}/push/subscriptions/{subscription_id}` removes it, and only its owner can remove it."]
#![doc = ""]
#![doc = "The keys come from the environment (`POPH_VAPID_PRIVATE_KEY`, `POPH_VAPID_PUBLIC_KEY` and `POPH_VAPID_SUBJECT`); nothing is hardcoded. Delivery is described in `docs/concepts/input-and-output.md`."]
use axum::Json;
use axum::Router;
use axum::extract::{Path, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use poph_types::{OrgId, PushSubscriptionId};
use serde::Deserialize;
use serde_json::{Value, json};

use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const LIMIT_ENDPOINT: usize = 2048;
const LIMIT_KEY: usize = 256;

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/orgs/{org_id}/push/key", get(key))
        .route(
            "/admin/v1/orgs/{org_id}/push/subscriptions",
            post(subscribe),
        )
        .route(
            "/admin/v1/orgs/{org_id}/push/subscriptions/{subscription_id}",
            delete(unsubscribe),
        )
}

#[derive(Debug, Deserialize)]
pub struct BodyPushSubscription {
    endpoint: String,
    keys: BodyPushKeys,
}

#[derive(Debug, Deserialize)]
pub struct BodyPushKeys {
    p256dh: String,
    auth: String,
}

#[derive(Debug, Deserialize)]
pub struct SubscriptionPath {
    org_id: String,
    subscription_id: String,
}

fn scoped_org(identity: &Identity, raw: &str) -> Result<OrgId, ApiError> {
    let org = parse_path_id::<OrgId>(raw)?;
    identity.require_org(org)?;
    Ok(org)
}

fn disabled() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "push_disabled",
        "this server has no VAPID key pair; Web Push is off",
    )
}

fn trimmed(field: &str, value: &str, limit: usize) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ApiError::validation(field, "provide a non-empty value"));
    }
    if value.len() > limit {
        return Err(ApiError::validation(
            field,
            format!("provide at most {limit} bytes"),
        ));
    }
    Ok(value.to_owned())
}

#[utoipa::path(operation_id = "push_key", get, path = "/admin/v1/orgs/{org_id}/push/key", tag = "push", security(("bearer" = [])), params(("org_id" = String, Path)), responses((status = 200, description = "VAPID public key for the browser subscription; `enabled` is false when the server has no key pair", body = Value), (status = 401, description = "No token", body = crate::ErrorResponse), (status = 403, description = "Identity from another organization", body = crate::ErrorResponse)))]
pub async fn key(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Json<Value>, ApiError> {
    let _org = scoped_org(&identity, &path.org_id)?;
    let (enabled, public_key) = match state.push.as_ref() {
        Some(service) => (true, json!(service.public_key())),
        None => (false, Value::Null),
    };
    Ok(Json(json!({
        "enabled": enabled,
        "public_key": public_key,
    })))
}

#[utoipa::path(operation_id = "push_subscribe", post, path = "/admin/v1/orgs/{org_id}/push/subscriptions", tag = "push", security(("bearer" = [])), params(("org_id" = String, Path)), request_body(content = Value, content_type = "application/json", description = "Browser subscription: `{endpoint, keys: {p256dh, auth}}`"), responses((status = 201, description = "Subscription stored; repeating the endpoint updates it", body = Value), (status = 400, description = "Invalid body, endpoint or keys", body = crate::ErrorResponse), (status = 401, description = "No token", body = crate::ErrorResponse), (status = 403, description = "Identity from another organization", body = crate::ErrorResponse), (status = 503, description = "Server without a VAPID key pair", body = crate::ErrorResponse)))]
pub async fn subscribe(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<BodyPushSubscription>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    if state.push.is_none() {
        return Err(disabled());
    }
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"endpoint\": \"https://...\", \"keys\": {\"p256dh\": \"...\", \"auth\": \"...\"}}",
        )
    })?;
    let endpoint = trimmed("endpoint", &data.endpoint, LIMIT_ENDPOINT)?;
    let parsed = reqwest::Url::parse(&endpoint)
        .map_err(|_| ApiError::validation("endpoint", "provide an absolute http or https URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ApiError::validation(
            "endpoint",
            "give an http or https endpoint",
        ));
    }
    let p256dh = trimmed("keys.p256dh", &data.keys.p256dh, LIMIT_KEY)?;
    let auth = trimmed("keys.auth", &data.keys.auth, LIMIT_KEY)?;
    let stored = state.store.push_subscriptions().register(
        org,
        &identity.actor_id(),
        poph_store::NewPushSubscription {
            endpoint,
            p256dh,
            auth,
        },
    )?;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": stored.id.to_string(),
            "org_id": stored.org_id.to_string(),
            "actor_id": stored.actor_id,
            "endpoint": stored.endpoint,
            "created_at": stored.created_at,
        })),
    ))
}

#[utoipa::path(operation_id = "push_unsubscribe", delete, path = "/admin/v1/orgs/{org_id}/push/subscriptions/{subscription_id}", tag = "push", security(("bearer" = [])), params(("org_id" = String, Path), ("subscription_id" = String, Path)), responses((status = 204, description = "Subscription removed"), (status = 401, description = "No token", body = crate::ErrorResponse), (status = 403, description = "Identity from another organization", body = crate::ErrorResponse), (status = 404, description = "Subscription not found for this actor", body = crate::ErrorResponse)))]
pub async fn unsubscribe(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<SubscriptionPath>,
) -> Result<StatusCode, ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    let id = parse_path_id::<PushSubscriptionId>(&path.subscription_id)?;
    if state
        .store
        .push_subscriptions()
        .remove(org, id, &identity.actor_id())?
    {
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(ApiError::not_found(
        "push subscription",
        &path.subscription_id,
    ))
}
