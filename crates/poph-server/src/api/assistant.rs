use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures::stream;
use poph_agent::turn::client_tools::{Action, ClientError, Outcome, UiResult, apply_ui_result};
use poph_agent::turn::{
    AssistantCaller, ToolCategory, ToolState, TurnEvent, TurnInput, TurnObserver, TurnSummary,
};
use poph_store::{
    AssistantThread, AssistantThreadStatus, Direction, NewConversation, NewMessage, Origin, Role,
};
use poph_types::config::AuthLevel;
use poph_types::{AssistantThreadId, ConversationId, OrgId, TurnId};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use super::assistant_changes::items_json;
use super::{ListJson, PageQuery, next_cursor};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub const CHANNEL_OF_ASSISTANT: &str = "assistant";

pub const CONSOLE_MAP: &str = "\
You operate the console together with the person. Never invent a route, a field or a button \
that the portrait does not show. Work one compact step at a time.

Console routes (the static map):
- inbox: conversations, the queue, handoff and read state.
- agents: customer assistants, instructions, tools, knowledge and files.
- knowledge: knowledge groups and items used by the read tools.
- channels: WhatsApp, Matrix, e-mail and website integrations.
- team: members, roles, departments and memberships.
- products: catalogue, categories and prices.
- company: organization profile and settings.
- help: documentation and support.

The current screen arrives as a portrait in the @screen grammar: header, affordances and a final \
nav line. Treat the portrait as the only source of ids and labels. Commits always wait for the \
approval tray.";

const DEFAULT_TITLE: &str = "New conversation";

const LIMIT_TITLE: usize = 200;

const LIMIT_MESSAGE: usize = 16 * 1024;

const LIMIT_CLIENT_MESSAGE_ID: usize = 128;

const BUCKET_ASSISTANT: &str = "assistant";

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads",
            get(list).post(create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}",
            get(show).patch(update).delete(delete),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/messages",
            post(send_message),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/cancel",
            post(cancel),
        )
        .route(
            "/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/ui-results",
            post(ui_results),
        )
}

#[derive(Debug, Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ThreadPath {
    org_id: String,
    thread_id: String,
}

#[derive(Debug, Deserialize)]
pub struct TurnPath {
    org_id: String,
    turn_id: String,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantThreadData)]
pub struct CreateThreadBody {
    title: Option<String>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantThreadChange)]
pub struct UpdateThreadBody {
    title: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantMessageData)]
pub struct MessageBody {
    text: String,
    #[schema(min_length = 1, max_length = 128)]
    client_message_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AssistantUiResultData)]
pub struct UiResultBody {
    call_id: String,
    outcome: String,
    snapshot_diff: Option<String>,
    error: Option<Value>,
}

enum StreamOutput {
    Started(TurnId),
    Text(String),
    ToolStart {
        id: String,
        tool: &'static str,
    },
    ToolEnd {
        id: String,
        tool: &'static str,
        state: &'static str,
    },
    UiRequest {
        call_id: String,
        actions: Vec<Action>,
    },
    TrayUpdate {
        thread_id: String,
        items: Vec<Value>,
    },
    Summary(Box<TurnSummary>),
    Aborted(TurnId),
    Error(String),
}

struct OpenTool {
    id: String,
    tool: &'static str,
}

struct AssistantObserver {
    tx: mpsc::UnboundedSender<StreamOutput>,
    state: ServerState,
    org: OrgId,
    entry: TurnInput,
    turn: Option<TurnId>,
    open_tools: Vec<OpenTool>,
    tool_seq: u64,
}

impl AssistantObserver {
    fn close_open_tools(&mut self) {
        let open = std::mem::take(&mut self.open_tools);
        for tool in open {
            let _ = self.tx.send(StreamOutput::ToolEnd {
                id: tool.id,
                tool: tool.tool,
                state: ToolState::Cancelled.as_text(),
            });
        }
    }
}

impl TurnObserver for AssistantObserver {
    fn event(&mut self, event: TurnEvent) {
        match event {
            TurnEvent::Started { turn, .. } => {
                {
                    let mut turns = active_turns()
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner());
                    turns.insert(turn, self.entry.clone());
                }
                if let Err(error) =
                    self.state
                        .store
                        .assistant()
                        .mark_turn_bucket(self.org, turn, BUCKET_ASSISTANT)
                {
                    tracing::warn!(%error, "could not mark the assistant turn bucket");
                }
                self.turn = Some(turn);
                let _ = self.tx.send(StreamOutput::Started(turn));
            }
            TurnEvent::Text(delta) => {
                let _ = self.tx.send(StreamOutput::Text(delta));
            }
            TurnEvent::UiRequest { call_id, actions } => {
                let _ = self.tx.send(StreamOutput::UiRequest { call_id, actions });
            }
            _ => {}
        }
    }

    fn tool_started(&mut self, category: ToolCategory) {
        self.tool_seq = self.tool_seq.saturating_add(1);
        let id = format!("tool-{}", self.tool_seq);
        let tool = category.as_text();
        self.open_tools.push(OpenTool {
            id: id.clone(),
            tool,
        });
        let _ = self.tx.send(StreamOutput::ToolStart { id, tool });
    }

    fn tool_finished(&mut self, category: ToolCategory, state: ToolState) {
        let tool = category.as_text();
        let Some(position) = self.open_tools.iter().rposition(|open| open.tool == tool) else {
            return;
        };
        let open = self.open_tools.remove(position);
        let _ = self.tx.send(StreamOutput::ToolEnd {
            id: open.id,
            tool: open.tool,
            state: state.as_text(),
        });
    }

    fn ui_result(&mut self, _call_id: &str, _outcome: &Outcome) {
        let Some(turn) = self.turn else {
            return;
        };
        let Ok(Some(thread)) = self
            .state
            .store
            .assistant()
            .by_conversation(self.org, self.entry.conversation)
        else {
            return;
        };
        let Ok(items) = self
            .state
            .store
            .assistant()
            .list_tray_items(self.org, thread.id)
        else {
            return;
        };
        let current: Vec<_> = items
            .into_iter()
            .filter(|item| item.turn_id == turn)
            .collect();
        if current.is_empty() {
            return;
        }
        let _ = self.tx.send(StreamOutput::TrayUpdate {
            thread_id: thread.id.to_string(),
            items: items_json(&current),
        });
    }
}

struct TurnGuard {
    state: ServerState,
    conversation: ConversationId,
    entry: Option<TurnInput>,
}

impl TurnGuard {
    fn new(state: ServerState, conversation: ConversationId) -> Self {
        Self {
            state,
            conversation,
            entry: None,
        }
    }
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if let Some(entry) = &self.entry {
            entry.cancellation.cancel();
        }
        forget_conversation(self.conversation);
        self.state.release_test_turn(self.conversation);
    }
}

fn active_turns() -> &'static Mutex<HashMap<TurnId, TurnInput>> {
    static TURNS: OnceLock<Mutex<HashMap<TurnId, TurnInput>>> = OnceLock::new();
    TURNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn forget_conversation(conversation: ConversationId) {
    active_turns()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .retain(|_, entry| entry.conversation != conversation);
}

pub(super) fn enabled(state: &ServerState) -> Result<(), ApiError> {
    if state.config.assistant.enabled {
        Ok(())
    } else {
        Err(ApiError::not_found("assistant", "disabled"))
    }
}

pub(super) fn scoped_org(
    state: &ServerState,
    identity: &Identity,
    raw: &str,
) -> Result<OrgId, ApiError> {
    enabled(state)?;
    let org = parse_path_id::<OrgId>(raw)?;
    identity.require_org(org)?;
    Ok(org)
}

fn thread_title(raw: Option<String>) -> Result<String, ApiError> {
    let value = raw.unwrap_or_else(|| DEFAULT_TITLE.to_owned());
    let value = value.trim().to_owned();
    if value.is_empty() {
        return Err(ApiError::validation("title", "provide a non-empty title"));
    }
    if value.chars().count() > LIMIT_TITLE {
        return Err(ApiError::validation(
            "title",
            format!("provide up to {LIMIT_TITLE} characters"),
        ));
    }
    Ok(value)
}

fn thread_json(thread: &AssistantThread) -> Value {
    json!({
        "id": thread.id.to_string(),
        "title": thread.title,
        "status": thread.status.as_text(),
        "conversation_id": thread.conversation_id.to_string(),
        "created_at": thread.created_at,
        "updated_at": thread.updated_at,
        "version": thread.version,
    })
}

fn thread_status(raw: &str) -> Result<AssistantThreadStatus, ApiError> {
    match raw.trim() {
        "open" => Ok(AssistantThreadStatus::Open),
        "archived" => Ok(AssistantThreadStatus::Archived),
        _ => Err(ApiError::validation("status", "use open or archived")),
    }
}

fn assembled_prompt(state: &ServerState) -> Result<String, ApiError> {
    let mut prompt = String::new();
    if let Some(path) = &state.config.assistant.instructions_file {
        let text = std::fs::read_to_string(path).map_err(|error| {
            tracing::error!(path = %path.display(), %error, "could not read the assistant instructions");
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "assistant_instructions_unreadable",
                "could not read the assistant instructions file",
            )
        })?;
        prompt.push_str(text.trim());
        prompt.push_str("\n\n");
    }
    prompt.push_str(CONSOLE_MAP);
    if let Some(knowledge_base) = state
        .config
        .assistant
        .knowledge_base
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        prompt.push_str("\n\nKnowledge base: ");
        prompt.push_str(knowledge_base);
    }
    Ok(prompt)
}

fn parse_thread_id(raw: &str) -> Result<AssistantThreadId, ApiError> {
    parse_path_id::<AssistantThreadId>(raw)
}

fn outcome(raw: &str) -> Result<Outcome, ApiError> {
    match raw {
        "ok" => Ok(Outcome::Ok),
        "unavailable" => Ok(Outcome::Unavailable),
        "stale" => Ok(Outcome::Stale),
        "refused" => Ok(Outcome::Refused),
        "timeout" => Ok(Outcome::Timeout),
        _ => Err(ApiError::validation(
            "outcome",
            "use ok, unavailable, stale, refused or timeout",
        )),
    }
}

fn client_error(error: ClientError) -> ApiError {
    match error {
        ClientError::UnknownCall => ApiError::new(
            StatusCode::CONFLICT,
            "unknown_ui_call",
            "the `call_id` is unknown or already timed out",
        ),
        ClientError::TurnEnded => ApiError::new(
            StatusCode::CONFLICT,
            "turn_ended",
            "the turn has already ended",
        ),
        ClientError::LimitExceeded => ApiError::new(
            StatusCode::CONFLICT,
            "call_limit_exceeded",
            "the turn has already reached its client call limit",
        ),
    }
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/threads", tag="assistant", operation_id="assistant_thread_create", security(("bearer"=[])), params(("org_id"=String, Path)), request_body=CreateThreadBody, responses((status=201, description="Thread created", body=Value), (status=404, description="Assistant disabled or organization outside the token", body=crate::error::ErrorResponse)))]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    parsed: Result<Json<CreateThreadBody>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let data = parsed
        .map(|Json(data)| data)
        .map_err(|_| ApiError::validation("body", "send a JSON object with the thread fields"))?;
    let title = thread_title(data.title)?;
    let model = state.config.assistant.model_or_default(&state.config.llm);
    let prompt = assembled_prompt(&state)?;
    let agent =
        state
            .store
            .assistant()
            .ensure_agent(org, &state.config.llm.provider, &model, &prompt)?;
    let conversation = state.store.conversations().create(
        org,
        NewConversation {
            agent_id: agent.id,
            integration_id: None,
            channel: CHANNEL_OF_ASSISTANT.to_owned(),
            external_peer: None,
            target_department: None,
        },
    )?;
    let thread =
        state
            .store
            .assistant()
            .create(org, &identity.actor_id(), &title, conversation.id)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_thread_open",
        "assistant thread",
        thread.id.to_string(),
    )?;
    Ok((StatusCode::CREATED, Json(thread_json(&thread))))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/assistant/threads", tag="assistant", operation_id="assistant_thread_list", security(("bearer"=[])), params(("org_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Threads of the caller, newest first", body=ListJson<Value>), (status=404, description="Assistant disabled or organization outside the token", body=crate::error::ErrorResponse)))]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Query(query): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let page = query.page()?;
    let after = page
        .after
        .map(|id| id.to_string().parse::<AssistantThreadId>())
        .transpose()
        .map_err(|_| ApiError::invalid("cursor is not an assistant thread id"))?;
    let threads = state
        .store
        .assistant()
        .list(org, &identity.actor_id(), after, page.limit)?;
    let items: Vec<Value> = threads.iter().map(thread_json).collect();
    let next_cursor = next_cursor(&items, page.limit, |value| {
        value["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}", tag="assistant", operation_id="assistant_thread_show", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), responses((status=200, description="Thread of the caller", body=Value), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse)))]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ThreadPath>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let id = parse_thread_id(&path.thread_id)?;
    let thread = state.store.assistant().get(org, &identity.actor_id(), id)?;
    Ok(Json(thread_json(&thread)))
}

#[utoipa::path(patch, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}", tag="assistant", operation_id="assistant_thread_update", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path), ("If-Match"=String, Header)), request_body=UpdateThreadBody, responses((status=200, description="Thread updated", body=Value), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse), (status=412, description="Outdated version", body=crate::error::ErrorResponse), (status=428, description="Missing If-Match", body=crate::error::ErrorResponse)))]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ThreadPath>,
    headers: HeaderMap,
    parsed: Result<Json<UpdateThreadBody>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let id = parse_thread_id(&path.thread_id)?;
    let data = parsed
        .map(|Json(data)| data)
        .map_err(|_| ApiError::validation("body", "send a JSON object with the thread fields"))?;
    state.store.assistant().get(org, &identity.actor_id(), id)?;
    let version = super::if_match_version(&headers, "assistant thread")?;
    let title = data
        .title
        .map(|value| thread_title(Some(value)))
        .transpose()?;
    let status = data.status.as_deref().map(thread_status).transpose()?;
    let thread =
        state
            .store
            .assistant()
            .update(org, &identity.actor_id(), id, version, title, status)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_thread_update",
        "assistant thread",
        id.to_string(),
    )?;
    Ok(Json(thread_json(&thread)))
}

#[utoipa::path(delete, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}", tag="assistant", operation_id="assistant_thread_delete", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), responses((status=200, description="Thread removed", body=Value), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse)))]
pub async fn delete(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ThreadPath>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let id = parse_thread_id(&path.thread_id)?;
    state
        .store
        .assistant()
        .delete(org, &identity.actor_id(), id)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_thread_delete",
        "assistant thread",
        id.to_string(),
    )?;
    Ok(Json(
        json!({ "removed": true, "thread_id": id.to_string() }),
    ))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/messages", tag="assistant", operation_id="assistant_message_create", security(("bearer"=[])), params(("org_id"=String, Path), ("thread_id"=String, Path)), request_body=MessageBody, responses((status=200, description="Turn in `text/event-stream`: `message.start`, `message.text`, `tool.start`, `tool.end`, `ui.request`, `tray.update`, `message.end` or `error`", body=String, content_type="text/event-stream"), (status=404, description="Thread outside the caller or assistant disabled", body=crate::error::ErrorResponse), (status=409, description="There is already a turn in flight in this thread", body=crate::error::ErrorResponse), (status=503, description="Turn unavailable (no model key)", body=crate::error::ErrorResponse)))]
pub async fn send_message(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<ThreadPath>,
    parsed: Result<Json<MessageBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let id = parse_thread_id(&path.thread_id)?;
    let thread = state.store.assistant().get(org, &identity.actor_id(), id)?;
    let engine = state.engine.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "turn_unavailable",
            "the turn is not enabled in this server: set the model key to talk to the assistant",
        )
    })?;
    let data = parsed
        .map(|Json(data)| data)
        .map_err(|_| ApiError::validation("body", "send a JSON object with the message fields"))?;
    if !(1..=LIMIT_MESSAGE).contains(&data.text.len()) {
        return Err(ApiError::validation(
            "text",
            format!("provide 1 to {LIMIT_MESSAGE} bytes"),
        ));
    }
    if !(1..=LIMIT_CLIENT_MESSAGE_ID).contains(&data.client_message_id.chars().count()) {
        return Err(ApiError::validation(
            "client_message_id",
            format!("provide 1 to {LIMIT_CLIENT_MESSAGE_ID} characters"),
        ));
    }
    if !state.reserve_test_turn(thread.conversation_id) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "turn_in_progress",
            "this thread already has a turn in progress: wait for the answer or cancel it",
        ));
    }
    let mut guard = TurnGuard::new(state.clone(), thread.conversation_id);

    let message = state.store.messages().write(
        org,
        NewMessage {
            conversation_id: thread.conversation_id,
            direction: Direction::Inbound,
            role: Role::User,
            text: data.text,
            attachments_json: "[]".to_owned(),
            external_id: Some(data.client_message_id),
            turn_id: None,
            origin: Origin::Human,
            author_name: None,
        },
    )?;
    state
        .store
        .conversations()
        .touch(org, thread.conversation_id, state.store.now())?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_message",
        "message",
        message.id.to_string(),
    )?;

    let level = super::authz::level_of(&state, &identity).unwrap_or(AuthLevel::Read);
    let entry = TurnInput::new(org, thread.conversation_id, message.id)
        .with_caller(AssistantCaller::new(level, identity.actor_id()))
        .without_outbox();
    guard.entry = Some(entry.clone());

    let (tx, rx) = mpsc::unbounded_channel::<StreamOutput>();
    let observer_entry = entry.clone();
    let observer_state = state.clone();
    let conversation = thread.conversation_id;
    tokio::spawn(async move {
        let mut observer = AssistantObserver {
            tx: tx.clone(),
            state: observer_state,
            org,
            entry: observer_entry,
            turn: None,
            open_tools: Vec::new(),
            tool_seq: 0,
        };
        let result = engine.run(entry, &mut observer).await;
        observer.close_open_tools();
        let started = observer.turn;
        forget_conversation(conversation);
        match result {
            Ok(summary) => {
                let _ = tx.send(StreamOutput::Summary(Box::new(summary)));
            }
            Err(error) => {
                tracing::warn!(%error, "the assistant turn failed");
                match started {
                    Some(turn) => {
                        let _ = tx.send(StreamOutput::Aborted(turn));
                    }
                    None => {
                        let _ = tx.send(StreamOutput::Error(
                            "could not open the turn of this message".to_owned(),
                        ));
                    }
                }
            }
        }
    });

    let thread_id = thread.id;
    let message_id = message.id;
    let flow = stream::unfold(
        (rx, guard, 0u64),
        move |(mut rx, guard, mut seq)| async move {
            let output = rx.recv().await?;
            let event = match output {
                StreamOutput::Started(turn) => event(
                    "message.start",
                    json!({
                        "thread_id": thread_id.to_string(),
                        "turn_id": turn.to_string(),
                        "message_id": message_id.to_string(),
                    }),
                ),
                StreamOutput::Text(delta) => event("message.text", json!({ "delta": delta })),
                StreamOutput::ToolStart { id, tool } => {
                    event("tool.start", json!({ "id": id, "tool": tool }))
                }
                StreamOutput::ToolEnd { id, tool, state } => event(
                    "tool.end",
                    json!({ "id": id, "tool": tool, "state": state }),
                ),
                StreamOutput::UiRequest { call_id, actions } => event(
                    "ui.request",
                    json!({ "call_id": call_id, "actions": actions }),
                ),
                StreamOutput::TrayUpdate { thread_id, items } => event(
                    "tray.update",
                    json!({ "thread_id": thread_id, "items": items }),
                ),
                StreamOutput::Summary(summary) => end_event(&summary),
                StreamOutput::Aborted(turn) => aborted_event(turn),
                StreamOutput::Error(message) => event(
                    "error",
                    json!({ "code": "turn_failed", "message": message }),
                ),
            };
            seq += 1;
            Some((
                Ok::<_, Infallible>(event.id(seq.to_string())),
                (rx, guard, seq),
            ))
        },
    );
    Ok((
        [("cache-control", "no-cache"), ("x-accel-buffering", "no")],
        Sse::new(flow).keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(10))
                .text("ping"),
        ),
    )
        .into_response())
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/cancel", tag="assistant", operation_id="assistant_turn_cancel", security(("bearer"=[])), params(("org_id"=String, Path), ("turn_id"=String, Path)), responses((status=200, description="Turn cancelled", body=Value), (status=404, description="Turn outside the caller or assistant disabled", body=crate::error::ErrorResponse)))]
pub async fn cancel(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TurnPath>,
) -> Result<Json<Value>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let turn_id = path
        .turn_id
        .parse::<TurnId>()
        .map_err(|_| ApiError::validation("turn_id", "provide a turn id"))?;
    let turn = state.store.turns().get(org, turn_id)?;
    let thread = state
        .store
        .assistant()
        .by_conversation(org, turn.conversation_id)?
        .ok_or_else(|| ApiError::not_found("turn", &path.turn_id))?;
    if thread.user_sub != identity.actor_id() {
        return Err(ApiError::not_found("turn", &path.turn_id));
    }
    let entry = active_turns()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&turn_id);
    if let Some(entry) = entry {
        entry.cancellation.cancel();
    }
    let state_text = if turn.state == poph_store::TurnState::Running {
        "cancelled".to_owned()
    } else {
        turn.state.as_text().to_owned()
    };
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_turn_cancel",
        "turn",
        turn_id.to_string(),
    )?;
    Ok(Json(json!({
        "turn_id": turn_id.to_string(),
        "state": state_text,
    })))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/ui-results", tag="assistant", operation_id="assistant_turn_ui_results", security(("bearer"=[])), params(("org_id"=String, Path), ("turn_id"=String, Path)), request_body=UiResultBody, responses((status=200, description="Client call result accepted", body=Value), (status=404, description="Turn outside the caller or assistant disabled", body=crate::error::ErrorResponse), (status=409, description="Unknown call, ended turn or call limit", body=crate::error::ErrorResponse), (status=422, description="Invalid outcome", body=crate::error::ErrorResponse)))]
pub async fn ui_results(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TurnPath>,
    body: Result<Json<UiResultBody>, JsonRejection>,
) -> Result<Json<UiResult>, ApiError> {
    let org = scoped_org(&state, &identity, &path.org_id)?;
    let turn_id = path
        .turn_id
        .parse::<TurnId>()
        .map_err(|_| ApiError::validation("turn_id", "provide a turn id"))?;
    let turn = state.store.turns().get(org, turn_id)?;
    let thread = state
        .store
        .assistant()
        .by_conversation(org, turn.conversation_id)?
        .ok_or_else(|| ApiError::not_found("turn", &path.turn_id))?;
    if thread.user_sub != identity.actor_id() {
        return Err(ApiError::not_found("turn", &path.turn_id));
    }
    let Json(body) = body.map_err(|_| {
        ApiError::validation(
            "body",
            "send a JSON object with call_id, outcome and snapshot_diff",
        )
    })?;
    let result = apply_ui_result(
        turn_id,
        &body.call_id,
        outcome(&body.outcome)?,
        body.snapshot_diff,
    )
    .map_err(client_error)?;
    let _ = body.error;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "assistant_ui_result",
        "turn",
        turn_id.to_string(),
    )?;
    Ok(Json(result))
}

fn event(name: &str, data: Value) -> Event {
    Event::default()
        .event(name)
        .json_data(data)
        .unwrap_or_else(|_| Event::default().event(name).data("{}"))
}

fn end_event(summary: &TurnSummary) -> Event {
    let resources: Vec<Value> = summary
        .resources
        .iter()
        .map(|resource| {
            json!({
                "kind": resource.kind,
                "ref": resource.reference,
                "title": resource.title,
                "subtitle": resource.subtitle,
            })
        })
        .collect();
    let reason = summary.end_reason.clone().or_else(|| summary.error.clone());
    event(
        "message.end",
        json!({
            "turn_id": summary.turn.to_string(),
            "state": summary.state.as_text(),
            "reason": reason,
            "timings": {
                "queue_ms": summary.timings.queue_ms,
                "assembly_ms": summary.timings.assembly_ms,
                "first_text_ms": summary.timings.first_text_ms,
                "total_ms": summary.timings.total_ms,
                "tool_rounds": summary.timings.tool_rounds,
            },
            "tokens": {
                "input": summary.input_tokens,
                "output": summary.output_tokens,
            },
            "resources": resources,
        }),
    )
}

fn aborted_event(turn: TurnId) -> Event {
    event(
        "message.end",
        json!({
            "turn_id": turn.to_string(),
            "state": "failed",
            "reason": "the turn ended without a summary",
            "timings": {
                "queue_ms": 0,
                "assembly_ms": 0,
                "first_text_ms": null,
                "total_ms": 0,
                "tool_rounds": 0,
            },
            "tokens": {
                "input": 0,
                "output": 0,
            },
            "resources": [],
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::CONSOLE_MAP;

    #[test]
    fn console_map_is_compact() {
        assert!(!CONSOLE_MAP.trim().is_empty());
        assert!(CONSOLE_MAP.chars().count() < 2_000);
        assert!(CONSOLE_MAP.contains("@screen"));
        assert!(CONSOLE_MAP.contains("inbox"));
    }
}
