#![doc = "Organization event feed over SSE, cursor based on `org_events.seq` and `Last-Event-ID`."]
#![doc = ""]
#![doc = "`GET /admin/v1/orgs/{org_id}/events` opens a `text/event-stream` subscription for one organization. Each frame carries the monotonic `seq` in `id:` and the event kind in `event:`; the kinds are `message.created`, `message.updated`, `conversation.updated`, `assignment.changed`, `read.updated`, `message.reactions`, `conversation.avatar` and `contacts.changed`. The `conversation.avatar` payload is `{\"kind\":\"contact\",\"version\":\"...\"}` only, with `version` null when the picture was replaced by absent. The `data:` line is the stored event as JSON: `{\"seq\":42,\"org_id\":\"...\",\"conversation_id\":\"...\",\"kind\":\"message.created\",\"payload\":{...},\"created_at\":1700000000000}`."]
#![doc = ""]
#![doc = "`after` (query) and `Last-Event-ID` (header) are cursors: the stream resumes after the greater of the two, so a reconnection delivers what was missed without repeating a delivered event. `from=head` (query) starts at the current head of the organization log when no cursor is supplied, so the first frame is the next new event and the stored history is not replayed; with a cursor the stream still resumes after it. Every `200` response carries `x-org-events-cursor` with the effective starting cursor of the stream (the head when `from=head` starts without a cursor, or the greater query and header cursor), so a client that receives no event before a drop can reconnect with `Last-Event-ID` set to that value and replay everything written after it. The stream polls the append-only log while it is open, sends a keep-alive comment every 15 seconds and ends when the client disconnects or the server shuts down."]
#![doc = ""]
#![doc = "The feed also ends when the actor that opened it was offboarded: every poll tick reads the actor's cutoff from `actor_offboarding_state` once (never once per event) and closes the stream when the identity's `iat` is older than the stored cutoff, before any event appended after the cut is delivered. A reconnect with the same token answers `401` because the authentication applies the same rule."]
#![doc = ""]
#![doc = "The feed is scoped to the organization in the path and to the visibility of the authenticated actor: an org token and any manager identity (an `admin`/`platform` level, or a role at `write` with the `manager` role) see every event of the org; any other actor sees events of conversations assigned to it, of conversations of a member-owned channel it owns, of conversations in a department it belongs to and of internal conversations it participates in. A conversation of a member-owned channel owned by another actor is visible only when assigned to it. Events without a conversation are visible to the whole organization, except `contacts.changed` of a member-owned channel, which is visible only to its owner; `contacts.changed` of the organization carries only `{\"scope\":\"org\",\"integration_id\":null}` and that of a channel only `{\"scope\":\"channel\",\"integration_id\":\"...\"}`. An identity from another organization receives `403` before the stream opens."]
use std::collections::VecDeque;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures::stream;
use poph_store::OrgEvent;
use poph_types::OrgId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::members::{Authority, authority_of, person_of};
use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::error::ApiError;
use crate::error::id_from_url as parse_path_id;
use crate::state::ServerState;

const LIMIT_PAGE: u32 = 200;
const POLL_INTERVAL: Duration = Duration::from_millis(200);
const KEEP_ALIVE_SECONDS: u64 = 15;
const PAGE_MAX_LIMIT: u32 = 200;
const PAGE_DEFAULT_LIMIT: u32 = 100;

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/orgs/{org_id}/events", get(events))
        .route("/admin/v1/orgs/{org_id}/events/page", get(page))
}

#[derive(Debug, Default, Deserialize)]
pub struct EventsQuery {
    after: Option<String>,
    from: Option<String>,
}

fn validation(field: &str, reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({ "field": field, "reason": reason }))
}

fn cursor(raw: Option<&str>, field: &str) -> Result<u64, ApiError> {
    raw.map_or(Ok(0), |raw| {
        raw.parse::<u64>()
            .ok()
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or_else(|| validation(field, "provide a non-negative integer"))
    })
}

fn scoped_org(identity: &Identity, raw: &str) -> Result<OrgId, ApiError> {
    let org = parse_path_id::<OrgId>(raw)?;
    identity.require_org(org)?;
    Ok(org)
}

fn head_of(state: &ServerState, org: OrgId) -> Result<u64, ApiError> {
    Ok(state.store.org_events().head(org)?)
}

#[doc = " Event of the organization log in JSON form."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OrgEventJson {
    #[doc = " Monotonic sequence of the organization log."]
    pub seq: u64,
    #[doc = " Organization id."]
    pub org_id: String,
    #[doc = " Conversation id when the event belongs to one."]
    pub conversation_id: Option<String>,
    #[doc = " Event kind."]
    pub kind: String,
    #[doc = " Event payload."]
    #[schema(value_type = Object)]
    pub payload: Value,
    #[doc = " Creation time in milliseconds since the Unix epoch."]
    pub created_at: i64,
}

#[doc = " Page of the organization event log."]
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OrgEventsPageJson {
    #[doc = " Events visible to the caller, in ascending sequence order."]
    pub events: Vec<OrgEventJson>,
    #[doc = " Cursor for the next page; `null` when this is the last one."]
    pub next_cursor: Option<String>,
    #[doc = " Head of the organization log."]
    pub head: u64,
}

impl OrgEventJson {
    fn of(item: OrgEvent) -> Self {
        let payload = serde_json::from_str::<Value>(&item.payload).unwrap_or(Value::Null);
        Self {
            seq: item.seq,
            org_id: item.org_id.to_string(),
            conversation_id: item.conversation_id.map(|id| id.to_string()),
            kind: item.kind,
            payload,
            created_at: item.created_at,
        }
    }
}

fn viewer(state: &ServerState, identity: &Identity) -> Option<String> {
    (authority_of(state, identity) != Authority::Manager).then(|| identity.actor_id())
}

#[derive(Debug, Clone)]
struct Offboarding {
    org: OrgId,
    actor_id: String,
    issued_at: i64,
}

fn offboarding_of(identity: &Identity, org: OrgId) -> Option<Offboarding> {
    identity.issued_at().map(|issued_at| Offboarding {
        org,
        actor_id: identity.actor_id(),
        issued_at,
    })
}

fn revoked(state: &ServerState, offboarding: Option<&Offboarding>) -> bool {
    let Some(offboarding) = offboarding else {
        return false;
    };
    match state
        .store
        .actor_offboarding()
        .cutoff_at(offboarding.org, &offboarding.actor_id)
    {
        Ok(Some(cutoff_at)) => offboarding.issued_at < cutoff_at,
        Ok(None) => false,
        Err(error) => {
            tracing::error!(%error, "failed to read the actor offboarding cutoff");
            true
        }
    }
}

#[utoipa::path(operation_id = "org_events", get, path="/admin/v1/orgs/{org_id}/events", tag="conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("after"=Option<i64>, Query), ("from"=Option<String>, Query), ("Last-Event-ID"=Option<String>, Header)), responses((status=200, description="Organization events over SSE", body=String, content_type="text/event-stream", headers(("x-org-events-cursor" = String, description="Effective starting cursor of the stream: the head when `from=head` starts without a cursor, or the greater of `after` and `Last-Event-ID`"))), (status=403, description="Identity from another organization", body=crate::ErrorResponse), (status=422, description="Invalid cursor", body=crate::ErrorResponse)))]
pub async fn events(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
    parsed: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    let Query(options) = parsed.map_err(|_| validation("query", "invalid query parameters"))?;
    let start_at_head = match options.from.as_deref() {
        None => false,
        Some("head") => true,
        Some(_) => return Err(validation("from", "use head to start at the latest event")),
    };
    let after_cursor = options.after.as_deref();
    let after = cursor(after_cursor, "after")?;
    let last_event_id = headers
        .get("last-event-id")
        .map(|header| {
            header
                .to_str()
                .map_err(|_| validation("Last-Event-ID", "use the identifier of a previous event"))
        })
        .transpose()?;
    let has_cursor = after_cursor.is_some() || last_event_id.is_some();
    let after = after.max(cursor(last_event_id, "Last-Event-ID")?);
    let after = if start_at_head && !has_cursor {
        head_of(&state, org)?
    } else {
        after
    };
    let starting_cursor =
        HeaderValue::from_str(&after.to_string()).map_err(|_| ApiError::internal())?;
    let viewer = viewer(&state, &identity);
    let actor = identity.actor_id();
    let person = person_of(&identity);
    let offboarding = offboarding_of(&identity, org);
    let initial = state.store.org_events().list_visible_since_as(
        org,
        viewer.as_deref(),
        Some(&actor),
        person.as_deref(),
        Some(after),
        LIMIT_PAGE,
    )?;
    let shutdown = state.shutdown_signal();
    let stream = stream::unfold(
        (
            state,
            org,
            viewer,
            actor,
            person,
            offboarding,
            VecDeque::from(initial),
            after,
            shutdown,
        ),
        move |(
            state,
            org,
            viewer,
            actor,
            person,
            offboarding,
            mut buffer,
            mut after,
            mut shutdown,
        )| async move {
            loop {
                if *shutdown.borrow() {
                    return None;
                }
                if let Some(item) = buffer.pop_front() {
                    after = item.seq;
                    let event = encode(item);
                    return Some((
                        event,
                        (
                            state,
                            org,
                            viewer,
                            actor,
                            person,
                            offboarding,
                            buffer,
                            after,
                            shutdown,
                        ),
                    ));
                }
                tokio::select! {
                    _ = tokio::time::sleep(POLL_INTERVAL) => {}
                    _ = shutdown.changed() => {}
                }
                if *shutdown.borrow() {
                    return None;
                }
                let page = match state.store.org_events().list_visible_since_as(
                    org,
                    viewer.as_deref(),
                    Some(&actor),
                    person.as_deref(),
                    Some(after),
                    LIMIT_PAGE,
                ) {
                    Ok(page) => page,
                    Err(error) => {
                        tracing::error!(%error, "failed to read organization events");
                        return None;
                    }
                };
                if revoked(&state, offboarding.as_ref()) {
                    return None;
                }
                if !page.is_empty() {
                    buffer.extend(page);
                }
            }
        },
    );
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(KEEP_ALIVE_SECONDS))
                .text("keep-alive"),
        )
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response.headers_mut().insert(
        HeaderName::from_static("x-org-events-cursor"),
        starting_cursor,
    );
    Ok(response)
}

fn encode(item: OrgEvent) -> Result<Event, axum::Error> {
    let payload = serde_json::from_str::<Value>(&item.payload).unwrap_or(Value::Null);
    let data = json!({
        "seq": item.seq,
        "org_id": item.org_id.to_string(),
        "conversation_id": item.conversation_id.map(|id| id.to_string()),
        "kind": &item.kind,
        "payload": payload,
        "created_at": item.created_at,
    });
    Event::default()
        .id(item.seq.to_string())
        .event(&item.kind)
        .json_data(data)
}

#[derive(Debug, Default, Deserialize)]
pub struct EventsPageQuery {
    after: Option<String>,
    limit: Option<String>,
}

fn page_after(raw: Option<&str>) -> Result<u64, ApiError> {
    raw.map_or(Ok(0), |raw| {
        raw.trim()
            .parse::<u64>()
            .ok()
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or_else(|| validation("after", "provide a non-negative integer"))
    })
}

fn page_limit(raw: Option<&str>) -> Result<u32, ApiError> {
    match raw {
        None => Ok(PAGE_DEFAULT_LIMIT),
        Some(text) => text
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|value| (1..=PAGE_MAX_LIMIT).contains(value))
            .ok_or_else(|| validation("limit", "provide an integer from 1 to 200")),
    }
}

#[doc = " `GET /admin/v1/orgs/{org_id}/events/page` reads a page of the organization event log with the same visibility filter as the SSE feed, in ascending `seq` order, with `next_cursor` and the organization log `head`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/events/page",
    tag = "conversations",
    operation_id = "org_events_page",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("after" = Option<i64>, Query, description = "Cursor: deliver events with seq greater than this value"),
        ("limit" = Option<u32>, Query, description = "Events per page (1 to 200, default 100)")
    ),
    responses(
        (status = 200, description = "Events visible to the caller after the cursor, with next_cursor and the organization log head", body = OrgEventsPageJson),
        (status = 403, description = "Identity from another organization", body = crate::ErrorResponse),
        (status = 422, description = "Invalid cursor or limit", body = crate::ErrorResponse)
    )
)]
pub async fn page(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    parsed: Result<Query<EventsPageQuery>, QueryRejection>,
) -> Result<Json<OrgEventsPageJson>, ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    let Query(options) = parsed.map_err(|_| validation("query", "invalid query parameters"))?;
    let after = page_after(options.after.as_deref())?;
    let limit = page_limit(options.limit.as_deref())?;
    let viewer = viewer(&state, &identity);
    let actor = identity.actor_id();
    let person = person_of(&identity);
    let mut events = state.store.org_events().list_visible_since_as(
        org,
        viewer.as_deref(),
        Some(&actor),
        person.as_deref(),
        Some(after),
        limit + 1,
    )?;
    let has_more = events.len() > limit as usize;
    if has_more {
        events.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        events.last().map(|item| item.seq.to_string())
    } else {
        None
    };
    let head = state.store.org_events().head(org)?;
    Ok(Json(OrgEventsPageJson {
        events: events.into_iter().map(OrgEventJson::of).collect(),
        next_cursor,
        head,
    }))
}
