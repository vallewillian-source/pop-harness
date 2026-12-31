#![doc = "Notification decision for the Console and the Tauri desktop app."]
#![doc = ""]
#![doc = "`GET /admin/v1/orgs/{org_id}/notifications/events/{seq}` answers `{\"notify\": false}` or `{\"notify\": true, \"notification\": {...}}` for the event and the calling actor, using the same target rule and notification object as Web Push delivery. An event from another organization, an unknown sequence, a non-notifying kind or a non-target actor all answer the same `{\"notify\": false}` body. The route works whether or not the server has a VAPID key pair."]
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use poph_types::OrgId;
use serde::Deserialize;
use serde_json::{Value, json};

use super::members::person_of;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::notification_rules::decide;
use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new().route(
        "/admin/v1/orgs/{org_id}/notifications/events/{seq}",
        get(decision),
    )
}

#[derive(Debug, Deserialize)]
pub struct NotificationEventPath {
    org_id: String,
    seq: String,
}

fn scoped_org(identity: &Identity, raw: &str) -> Result<OrgId, ApiError> {
    let org = parse_path_id::<OrgId>(raw)?;
    identity.require_org(org)?;
    Ok(org)
}

fn parse_seq(raw: &str) -> Result<u64, ApiError> {
    raw.parse::<u64>()
        .map_err(|_| ApiError::invalid_id("event", raw, "provide a non-negative integer"))
}

#[utoipa::path(operation_id = "notification_decision", get, path = "/admin/v1/orgs/{org_id}/notifications/events/{seq}", tag = "push", security(("bearer" = [])), params(("org_id" = String, Path), ("seq" = String, Path)), responses((status = 200, description = "Whether the calling actor is a target of the event and, when it is, the notification object; `{notify: false}` for any event outside the organization, an unknown sequence, a non-notifying kind or a non-target actor", body = Value), (status = 400, description = "Invalid organization or sequence", body = crate::ErrorResponse), (status = 401, description = "No token", body = crate::ErrorResponse), (status = 403, description = "Identity from another organization", body = crate::ErrorResponse)))]
pub async fn decision(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<NotificationEventPath>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    let seq = parse_seq(&path.seq)?;
    let actor = identity.actor_id();
    let person = person_of(&identity);
    let Some(event) = state.store.push_subscriptions().event_by_seq(org, seq)? else {
        return Ok(Json(json!({ "notify": false })));
    };
    let Some(conversation) = event.conversation_id else {
        return Ok(Json(json!({ "notify": false })));
    };
    let payload = serde_json::from_str::<Value>(&event.payload).unwrap_or(Value::Null);
    let Some(target) = state.store.push_subscriptions().target_for_actor(
        org,
        conversation,
        &actor,
        person.as_deref(),
    )?
    else {
        return Ok(Json(json!({ "notify": false })));
    };
    let Some(notification) = decide(&event, &payload, &target) else {
        return Ok(Json(json!({ "notify": false })));
    };
    Ok(Json(json!({
        "notify": true,
        "notification": notification,
    })))
}
