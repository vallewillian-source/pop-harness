use std::collections::VecDeque;
use std::time::Duration;

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use futures::stream;
use poph_store::{SiteEvent, SiteOutcome, SiteSubmission, SiteTurnKey};
use poph_types::{AgentId, ConversationId, MessageId, OrgId, StructuredInstructions, TurnId};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::id_from_url as parse_path_id;
use crate::{ApiError, ServerState};

pub fn routes() -> Router<ServerState> {
    use axum::routing::{get, post};
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/site-conversations",
            post(create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/site-conversations/{id}/messages",
            get(history).post(submit),
        )
        .route(
            "/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}",
            get(turn),
        )
        .route(
            "/admin/v1/orgs/{org_id}/site-conversations/{id}/events",
            get(events),
        )
        .route(
            "/admin/v1/orgs/{org_id}/site-conversations/{id}/events/stream",
            get(events_stream),
        )
        .route(
            "/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}/cancel",
            post(cancel),
        )
}

#[derive(Deserialize)]
pub struct AgentPath {
    org_id: String,
    agent_id: String,
}

#[derive(Deserialize)]
pub struct ConversationPath {
    org_id: String,
    id: String,
}

#[derive(Deserialize)]
pub struct TurnPath {
    org_id: String,
    id: String,
    turn_id: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateBody {
    #[schema(min_length = 1, max_length = 128)]
    external_ref: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageBody {
    text: String,
    #[schema(min_length = 1, max_length = 128)]
    idempotency_key: String,
}

#[derive(Deserialize)]
pub struct EventsQuery {
    after: Option<String>,
    limit: Option<String>,
}

#[derive(Deserialize)]
pub struct HistoryQuery {
    before: Option<String>,
    limit: Option<String>,
}

fn validation(field: &str, reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({ "field": field, "reason": reason }))
}

fn body<T>(value: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    value
        .map(|Json(data)| data)
        .map_err(|_| validation("body", "send a JSON object with the route fields"))
}

fn query<T>(value: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    value
        .map(|Query(data)| data)
        .map_err(|_| validation("query", "invalid query parameters"))
}

fn scoped_org(identity: &Identity, raw: &str) -> Result<OrgId, ApiError> {
    let org = parse_path_id::<OrgId>(raw)?;
    identity.require_org(org)?;
    Ok(org)
}

fn allowed_agent(state: &ServerState, org: OrgId, agent: AgentId) -> Result<(), ApiError> {
    state.store.agents().get(org, agent)?;
    let configured = match state.store.instructions().get(org, agent) {
        Ok(instructions) => {
            StructuredInstructions::from_tolerant_json(&instructions.structured_json).ok()
        }
        Err(error) if error.is_not_found() => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if configured.is_some_and(|instructions| {
        instructions
            .enabled_tools()
            .iter()
            .all(|tool| state.config.site_chat.permits_tool(&tool.name))
    }) {
        return Ok(());
    }
    Err(ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "agent_not_public",
        "this agent has tools unavailable for site conversations",
    ))
}

fn scoped_conversation(
    state: &ServerState,
    identity: &Identity,
    raw_org: &str,
    raw_id: &str,
) -> Result<(OrgId, ConversationId), ApiError> {
    let org = scoped_org(identity, raw_org)?;
    let id = parse_path_id::<ConversationId>(raw_id)?;
    let conversation = state.store.conversations().get(org, id)?;
    if conversation.channel != "site" {
        return Err(ApiError::not_found("conversation", raw_id));
    }
    allowed_agent(state, org, conversation.agent_id)?;
    Ok((org, id))
}

fn scoped_turn(
    state: &ServerState,
    identity: &Identity,
    path: &TurnPath,
) -> Result<SiteTurnKey, ApiError> {
    let (org, conversation) = scoped_conversation(state, identity, &path.org_id, &path.id)?;
    let turn = path
        .turn_id
        .parse::<TurnId>()
        .map_err(|_| validation("turn_id", "provide a turn id"))?;
    Ok(SiteTurnKey {
        org,
        conversation,
        turn,
    })
}

fn cursor(raw: Option<&str>, field: &str) -> Result<i64, ApiError> {
    raw.map_or(Ok(0), |raw| {
        raw.parse::<i64>()
            .ok()
            .filter(|value| *value >= 0)
            .ok_or_else(|| validation(field, "provide a non-negative integer"))
    })
}

fn limit(raw: Option<&str>, max: u32, default: u32) -> Result<u32, ApiError> {
    raw.map_or(Ok(default), |raw| {
        raw.parse::<u32>()
            .ok()
            .filter(|value| (1..=max).contains(value))
            .ok_or_else(|| validation("limit", &format!("provide an integer from 1 to {max}")))
    })
}

#[utoipa::path(operation_id = "create", post, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/site-conversations", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path)), request_body=CreateBody, responses((status=201, description="Conversation created", body=Value), (status=200, description="Existing conversation", body=Value), (status=422, description="Agent or data refused", body=crate::ErrorResponse)))]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<AgentPath>,
    json: Result<Json<CreateBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = scoped_org(&identity, &path.org_id)?;
    let agent = parse_path_id::<AgentId>(&path.agent_id)?;
    allowed_agent(&state, org, agent)?;
    let data = body(json)?;
    if !(1..=128).contains(&data.external_ref.chars().count()) {
        return Err(validation("external_ref", "provide 1 to 128 characters"));
    }
    let (conversation, created) = state
        .store
        .site_chat()
        .create(org, agent, data.external_ref)?;
    if created {
        super::audit::register(
            &state,
            &identity,
            Some(org),
            "site_chat_open",
            "conversation",
            conversation.to_string(),
        )?;
    }
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(json!({"conversation_id": conversation}))).into_response())
}

#[utoipa::path(operation_id = "submit", post, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/messages", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path)), request_body=MessageBody, responses((status=202, description="Message accepted", body=Value), (status=200, description="Repetition of the message", body=Value), (status=409, description="Active turn or key already used for another text", body=crate::ErrorResponse), (status=422, description="Agent or data refused", body=crate::ErrorResponse)))]
pub async fn submit(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ConversationPath>,
    json: Result<Json<MessageBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, conversation) = scoped_conversation(&state, &identity, &path.org_id, &path.id)?;
    let data = body(json)?;
    let max = state.config.site_chat.max_text_bytes;
    if !(1..=max).contains(&data.text.len()) {
        return Err(validation("text", &format!("provide 1 to {max} bytes")));
    }
    if !(1..=128).contains(&data.idempotency_key.chars().count()) {
        return Err(validation("idempotency_key", "provide 1 to 128 characters"));
    }
    let (status, message_id, turn_id) =
        match state
            .store
            .site_chat()
            .submit(org, conversation, data.idempotency_key, data.text)?
        {
            SiteSubmission::Accepted(message, turn) => {
                super::audit::register(
                    &state,
                    &identity,
                    Some(org),
                    "site_chat_message",
                    "message",
                    message.to_string(),
                )?;
                crate::site_chat::launch(
                    state,
                    SiteTurnKey {
                        org,
                        conversation,
                        turn,
                    },
                );
                (StatusCode::ACCEPTED, message, turn)
            }
            SiteSubmission::Replayed(message, turn) => (StatusCode::OK, message, turn),
            SiteSubmission::Conflict => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "idempotency_conflict",
                    "the key was already used for another text",
                ));
            }
            SiteSubmission::Busy(turn) => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "turn_in_progress",
                    "this conversation already has a turn in progress",
                )
                .with_details(json!({"turn_id": turn})));
            }
        };
    Ok((
        status,
        Json(json!({"message_id": message_id, "turn_id": turn_id, "status": "accepted"})),
    )
        .into_response())
}

#[utoipa::path(operation_id = "turn", get, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path), ("turn_id"=String, Path)), responses((status=200, description="Turn state", body=Value), (status=404, description="Turn not found", body=crate::ErrorResponse)))]
pub async fn turn(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TurnPath>,
) -> Result<Json<Value>, ApiError> {
    let key = scoped_turn(&state, &identity, &path)?;
    Ok(Json(json!(state.store.site_chat().turn(key)?)))
}

#[utoipa::path(operation_id = "cancel", post, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}/cancel", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path), ("turn_id"=String, Path)), responses((status=200, description="Final turn state", body=Value), (status=404, description="Turn not found", body=crate::ErrorResponse)))]
pub async fn cancel(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TurnPath>,
) -> Result<Json<Value>, ApiError> {
    let key = scoped_turn(&state, &identity, &path)?;
    let previous = state.store.site_chat().turn(key)?;
    let result = state
        .store
        .site_chat()
        .finish(key, SiteOutcome::Cancelled)?;
    state.site_workers.cancel(key);
    if previous.status != "cancelled" && result.status == "cancelled" {
        super::audit::register(
            &state,
            &identity,
            Some(key.org),
            "site_chat_cancel",
            "turn",
            key.turn.to_string(),
        )?;
    }
    Ok(Json(json!(result)))
}

#[utoipa::path(operation_id = "history", get, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/messages", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path), ("before"=Option<String>, Query), ("limit"=Option<u32>, Query)), responses((status=200, description="Visitor and agent messages, from the newest to the oldest", body=Value), (status=404, description="Conversation not found", body=crate::ErrorResponse)))]
pub async fn history(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ConversationPath>,
    parsed: Result<Query<HistoryQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let (org, conversation) = scoped_conversation(&state, &identity, &path.org_id, &path.id)?;
    let options = query(parsed)?;
    let before = options
        .before
        .map(|raw| {
            raw.parse::<MessageId>()
                .map_err(|_| validation("before", "provide a message id"))
        })
        .transpose()?;
    let limit = limit(options.limit.as_deref(), 100, 50)?;
    Ok(Json(
        json!({"messages": state.store.site_chat().history(org, conversation, before, limit)?}),
    ))
}

#[utoipa::path(operation_id = "events", get, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/events", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path), ("after"=Option<i64>, Query), ("limit"=Option<u32>, Query)), responses((status=200, description="Events ordered after the cursor", body=Value), (status=404, description="Conversation not found", body=crate::ErrorResponse)))]
pub async fn events(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ConversationPath>,
    parsed: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let (org, conversation) = scoped_conversation(&state, &identity, &path.org_id, &path.id)?;
    let options = query(parsed)?;
    let after = cursor(options.after.as_deref(), "after")?;
    let limit = limit(options.limit.as_deref(), 200, 100)?;
    Ok(Json(
        json!({"events": state.store.site_chat().events(org, conversation, after, limit)?}),
    ))
}

#[utoipa::path(operation_id = "events_stream", get, path="/admin/v1/orgs/{org_id}/site-conversations/{id}/events/stream", tag="site-conversations", security(("bearer"=[])), params(("org_id"=String, Path), ("id"=String, Path), ("after"=Option<i64>, Query), ("Last-Event-ID"=Option<String>, Header)), responses((status=200, description="Site events over SSE", body=String, content_type="text/event-stream"), (status=404, description="Conversation not found", body=crate::ErrorResponse)))]
pub async fn events_stream(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ConversationPath>,
    headers: HeaderMap,
    parsed: Result<Query<EventsQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let (org, conversation) = scoped_conversation(&state, &identity, &path.org_id, &path.id)?;
    let options = query(parsed)?;
    let after = cursor(options.after.as_deref(), "after")?;
    let header = headers
        .get("last-event-id")
        .map(|header| {
            header
                .to_str()
                .map_err(|_| validation("Last-Event-ID", "use the identifier of a previous event"))
        })
        .transpose()?;
    let after = after.max(cursor(header, "Last-Event-ID")?);
    let changes = state.site_workers.changes.subscribe();
    let shutdown = state.shutdown_signal();
    let initial = state
        .store
        .site_chat()
        .events(org, conversation, after, 200)?;
    let stream = stream::unfold(
        (state, changes, shutdown, VecDeque::from(initial), after),
        move |(state, mut changes, mut shutdown, mut buffer, mut after)| async move {
            loop {
                if *shutdown.borrow() {
                    return None;
                }
                if let Some(item) = buffer.pop_front() {
                    after = item.seq;
                    let event = encode(item);
                    return Some((event, (state, changes, shutdown, buffer, after)));
                }
                let page = match state
                    .store
                    .site_chat()
                    .events(org, conversation, after, 200)
                {
                    Ok(page) => page,
                    Err(error) => {
                        tracing::error!(%error, "failed to read site events");
                        return None;
                    }
                };
                if !page.is_empty() {
                    buffer.extend(page);
                    continue;
                }
                loop {
                    tokio::select! {
                        message = changes.recv() => match message {
                            Ok(scope) if scope != (org, conversation) => {}
                            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => break,
                            Err(broadcast::error::RecvError::Closed) => return None,
                        },
                        _ = shutdown.changed() => {}
                    }
                    if *shutdown.borrow() {
                        return None;
                    }
                }
            }
        },
    );
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}

fn encode(item: SiteEvent) -> Result<Event, axum::Error> {
    Event::default()
        .id(item.seq.to_string())
        .event(&item.kind)
        .json_data(&item)
}
