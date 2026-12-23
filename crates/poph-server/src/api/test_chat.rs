use std::convert::Infallible;
use std::time::Duration;

use axum::Json;
use axum::extract::multipart::Field;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures::stream;
use poph_agent::turn::{TransportConsole, TurnEvent, TurnInput, TurnObserver, TurnSummary};
use poph_files::{Content, FileError};
use poph_store::{
    AttachmentRecord, Conversation, Direction, Message, NewChannelAttachment, NewConversation,
    NewMessage, OutboxItem, Page, Role, Turn,
};
use poph_types::{AgentId, AttachmentId, ConversationId, MessageId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use utoipa::ToSchema;

use super::{ListJson, PageQuery, if_match_version, next_cursor};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};

pub const CHANNEL_OF_TEST: &str = "test";

const LIMIT_LISTING: u32 = 200;

const LIMIT_HISTORY: u32 = 200;

const LIMIT_TURN: u32 = 50;

const LIMIT_FILE_SENT: u32 = 200;

#[derive(Debug, Deserialize)]
pub struct AgentPath {
    org_id: String,
    agent_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ConversationPath {
    org_id: String,
    agent_id: String,
    conversation_id: String,
}

enum StreamOutput {
    Event(TurnEvent),
    Summary(Box<TurnSummary>),
    Error(String),
}

struct SseObserver {
    tx: mpsc::UnboundedSender<StreamOutput>,
}

impl TurnObserver for SseObserver {
    fn event(&mut self, event: TurnEvent) {
        if matches!(event, TurnEvent::End { .. }) {
            return;
        }
        let _ = self.tx.send(StreamOutput::Event(event));
    }
}

struct SseGuard {
    state: ServerState,
    conversation: ConversationId,
    entry: Option<TurnInput>,
}

impl SseGuard {
    fn new(state: ServerState, conversation: ConversationId) -> Self {
        Self {
            state,
            conversation,
            entry: None,
        }
    }
}

impl Drop for SseGuard {
    fn drop(&mut self) {
        if let Some(entry) = &self.entry {
            entry.cancellation.cancel();
        }
        self.state.release_test_turn(self.conversation);
    }
}

fn conversation_json(
    c: &Conversation,
    messages: u64,
    answered_turns: u64,
    last_turn_state: Option<&str>,
) -> Value {
    json!({
        "id": c.id.to_string(),
        "org_id": c.org_id.to_string(),
        "agent_id": c.agent_id.to_string(),
        "channel": c.channel,
        "status": c.status.as_text(),
        "summary": c.summary,
        "version": c.version,
        "message_count": messages,
        "answered_turns": answered_turns,
        "last_turn_state": last_turn_state,
        "created_at": c.created_at,
        "updated_at": c.updated_at,
        "last_message_at": c.last_message_at,
    })
}

fn proof_of(
    state: &ServerState,
    org: OrgId,
    conversation: ConversationId,
) -> (u64, Option<&'static str>) {
    match state
        .store
        .turns()
        .proofs(org, &[conversation])
        .unwrap_or_default()
        .get(&conversation)
    {
        Some(proof) => (
            proof.answered_turns,
            proof.last_turn_state.map(|state| state.as_text()),
        ),
        None => (0, None),
    }
}

fn attachment_json(a: &AttachmentRecord) -> Value {
    json!({
        "id": a.id.to_string(),
        "name": a.name,
        "mime": a.mime,
        "size_bytes": a.size_bytes,
        "sha256": a.sha256,
        "has_text": a.extracted_text.as_ref().is_some_and(|t| !t.trim().is_empty()),
        "media_state": a.media_state,
        "media_reason": a.media_reason,
        "kind": a.kind,
        "voice": a.voice,
        "forwarded": a.forwarded,
        "dangerous": a.dangerous,
        "duration_ms": a.duration_ms,
        "extraction_status": a.extraction_status,
        "extraction_reason": a.extraction_reason,
        "extraction_truncated": a.extraction_truncated,
        "transcription_status": a.transcription_status,
        "transcription_text": a.transcription_text,
        "transcription_language": a.transcription_language,
        "transcription_model": a.transcription_model,
        "transcription_cost_micros": a.transcription_cost_micros,
    })
}

fn message_json(m: &Message, attachments: &[AttachmentRecord]) -> Value {
    json!({
        "id": m.id.to_string(),
        "conversation_id": m.conversation_id.to_string(),
        "direction": m.direction.as_text(),
        "role": m.role.as_text(),
        "text": m.text,
        "attachments": attachments.iter().map(attachment_json).collect::<Vec<_>>(),
        "turn_id": m.turn_id.map(|v| v.to_string()),
        "created_at": m.created_at,
    })
}

fn turn_json(t: &Turn, file: &[Value]) -> Value {
    let (names, call) = super::tool_parts(&t.tools_json);
    json!({
        "id": t.id.to_string(),
        "state": t.state.as_text(),
        "jev": serde_json::from_str::<Value>(&t.jev_json).unwrap_or(Value::Null),
        "retrieved": serde_json::from_str::<Value>(&t.passages_json).unwrap_or(Value::Null),
        "tools": names,
        "tool_calls": call,
        "timings": serde_json::from_str::<Value>(&t.times_json).unwrap_or(Value::Null),
        "input_tokens": t.input_tokens,
        "output_tokens": t.output_tokens,
        "cost_micros": t.cost_micros,
        "error": t.error,
        "started_at": t.started_at,
        "finished_at": t.finished_at,
        "files_out": file,
    })
}

fn sent_file_json(item: &OutboxItem) -> Value {
    let payload: Value = serde_json::from_str(&item.content_json).unwrap_or(Value::Null);
    let field = |name: &str| payload.get(name).cloned().unwrap_or(Value::Null);
    json!({
        "id": item.id.to_string(),
        "turn_id": item.turn_id.to_string(),
        "seq": item.seq,
        "file_id": field("file_id"),
        "name": field("name"),
        "mime": field("mime"),
        "size_bytes": field("size_bytes"),
        "sha256": field("sha256"),
        "state": item.state.as_text(),
        "created_at": item.created_at,
    })
}

fn agent_and_conversation(
    state: &ServerState,
    org: OrgId,
    agent_id: AgentId,
    conversation: ConversationId,
) -> Result<Conversation, ApiError> {
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let conversation = state.store.conversations().get(org, conversation)?;
    if conversation.agent_id != agent_id || conversation.channel != CHANNEL_OF_TEST {
        return Err(ApiError::not_found(
            "test conversation",
            &conversation.id.to_string(),
        ));
    }
    Ok(conversation)
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat", tag="test-chat", operation_id="test_chat_create", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path)), responses((status=201, description="Test conversation created", body=Value), (status=404, description="Agent not found", body=crate::error::ErrorResponse)))]
pub async fn create(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;

    let conversation = state.store.conversations().create(
        org,
        NewConversation {
            agent_id,
            integration_id: None,
            channel: CHANNEL_OF_TEST.to_owned(),
            external_peer: None,
            target_department: None,
        },
    )?;
    super::audit::register(
        &state,
        &ident,
        Some(org),
        "test_chat_open",
        "conversation",
        conversation.id.to_string(),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(conversation_json(&conversation, 0, 0, None)),
    ))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat", tag="test-chat", operation_id="test_chat_list", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Test conversations of the agent, newest first", body=ListJson<Value>)))]
pub async fn list(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let page = q.page()?;
    let limit = page.limit.min(LIMIT_LISTING);
    let after = page
        .after
        .map(|id| id.to_string().parse::<ConversationId>())
        .transpose()
        .map_err(|_| ApiError::invalid("cursor is not a conversation id"))?;
    let conversations = state.store.conversations().list_by_agent_channel(
        org,
        agent_id,
        CHANNEL_OF_TEST,
        after,
        limit,
    )?;
    let ids: Vec<ConversationId> = conversations
        .iter()
        .map(|conversation| conversation.id)
        .collect();
    let proofs = state.store.turns().proofs(org, &ids).unwrap_or_default();
    let items: Vec<Value> = conversations
        .iter()
        .map(|conversation| {
            let count = state
                .store
                .messages()
                .count_rows(org, conversation.id)
                .unwrap_or(0);
            let proof = proofs.get(&conversation.id);
            conversation_json(
                conversation,
                count,
                proof.map_or(0, |proof| proof.answered_turns),
                proof
                    .and_then(|proof| proof.last_turn_state)
                    .map(|state| state.as_text()),
            )
        })
        .collect();
    let next_cursor = next_cursor(&items, limit, |v| {
        v["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}", tag="test-chat", operation_id="test_chat_history", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path), ("conversation_id"=String, Path)), responses((status=200, description="Conversation, messages and turns (with what the why panel reads)", body=Value), (status=404, description="Not found", body=crate::error::ErrorResponse)))]
pub async fn history(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = agent_and_conversation(&state, org, agent_id, conversation_id)?;

    let messages =
        state
            .store
            .messages()
            .list(org, conversation_id, Page::with_limit(LIMIT_HISTORY))?;
    let messages: Vec<Value> = messages
        .iter()
        .map(|message| {
            let attachments = if message.attachments_json.trim() == "[]" {
                Vec::new()
            } else {
                state
                    .store
                    .messages()
                    .attachments(org, message.id)
                    .unwrap_or_default()
            };
            message_json(message, &attachments)
        })
        .collect();
    let turns = state
        .store
        .turns()
        .list(org, conversation_id, Page::with_limit(LIMIT_TURN))?;
    let file =
        state
            .store
            .outbox()
            .list_files_of_conversation(org, conversation_id, LIMIT_FILE_SENT)?;
    let mut by_turn: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    for item in &file {
        by_turn
            .entry(item.turn_id.to_string())
            .or_default()
            .push(sent_file_json(item));
    }
    let turns: Vec<Value> = turns
        .iter()
        .map(|turn| {
            let file = by_turn
                .get(&turn.id.to_string())
                .map(Vec::as_slice)
                .unwrap_or_default();
            turn_json(turn, file)
        })
        .collect();
    let (answered_turns, last_turn_state) = proof_of(&state, org, conversation_id);
    Ok(Json(json!({
        "conversation": conversation_json(
            &conversation,
            messages.len() as u64,
            answered_turns,
            last_turn_state,
        ),
        "messages": messages,
        "turns": turns,
    })))
}

#[derive(Debug, Deserialize)]
pub struct AttachmentPath {
    org_id: String,
    agent_id: String,
    conversation_id: String,
    message_id: String,
    attachment_id: String,
}

#[doc = " Content of a history attachment (HR-46b): the blob bytes, so the Console can download the file"]
#[doc = " the customer sent or the agent sent in the turn."]
#[doc = ""]
#[doc = " The scope is the whole path — org, agent, conversation, message and attachment: any id from another"]
#[doc = " org (or from another conversation/agent of the same org) answers `404`, and the content is never served outside the"]
#[doc = " scope. A blob missing from disk also answers `404` with the same generic message."]
#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content", tag="test-chat", operation_id="test_chat_attachment_content", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path), ("conversation_id"=String, Path), ("message_id"=String, Path), ("attachment_id"=String, Path), ("Range"=Option<String>, Header)), responses((status=200, description="Attachment content (bytes with the served MIME, the sha256 in the `x-content-sha256` header; displayable types inline, others as application/octet-stream attachment)", body=Vec<u8>, content_type="application/octet-stream"), (status=206, description="Partial attachment content for one `Range` request, with `Content-Range` and `Content-Length`", body=Vec<u8>, content_type="application/octet-stream"), (status=403, description="Org of another token", body=crate::error::ErrorResponse), (status=404, description="Attachment or content not found", body=crate::error::ErrorResponse), (status=416, description="Range outside the stored length or invalid (`Content-Range: bytes */<size>`)", body=Vec<u8>, content_type="application/octet-stream")))]
pub async fn attachment_content(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<AttachmentPath>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let conversation = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let message = parse_path_id::<MessageId>(&c.message_id)?;
    let attachment = parse_path_id::<AttachmentId>(&c.attachment_id)?;
    agent_and_conversation(&state, org, agent_id, conversation)?;
    state.store.messages().get(org, conversation, message)?;
    let attachments = state.store.messages().attachments(org, message)?;
    let attachment = attachments
        .into_iter()
        .find(|a| a.id == attachment)
        .ok_or_else(|| ApiError::not_found("attachment", &c.attachment_id))?;
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let served = super::content::serve_attachment(&state, org, &attachment, range).await?;
    Ok(served.response)
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/reopen", tag="test-chat", operation_id="test_chat_reopen", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path), ("conversation_id"=String, Path), ("If-Match"=String, Header)), responses((status=200, description="Conversation reopened", body=Value), (status=412, description="Outdated version", body=crate::error::ErrorResponse)))]
pub async fn reopen(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    agent_and_conversation(&state, org, agent_id, conversation_id)?;
    let version = if_match_version(&headers, "conversation")?;
    let conversation = state.store.conversations().reopen_audited(
        org,
        conversation_id,
        version,
        ident.actor_id(),
    )?;
    let count = state
        .store
        .messages()
        .count_rows(org, conversation.id)
        .unwrap_or(0);
    let (answered_turns, last_turn_state) = proof_of(&state, org, conversation.id);
    Ok(Json(conversation_json(
        &conversation,
        count,
        answered_turns,
        last_turn_state,
    )))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages", tag="test-chat", operation_id="test_chat_message", security(("bearer"=[])), params(("org_id"=String, Path), ("agent_id"=String, Path), ("conversation_id"=String, Path)), request_body(content = inline(TestMessageData), content_type = "multipart/form-data"), responses((status=200, description="Turn in `text/event-stream`: `mensagem`, `inicio`, `texto`, `base`, `ferramenta`, `transferencia`, `fim` or `erro`", body=String, content_type="text/event-stream"), (status=409, description="There is already a turn in flight in this conversation", body=crate::error::ErrorResponse), (status=503, description="Turn unavailable (no model key)", body=crate::error::ErrorResponse)))]
pub async fn send_message(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    agent_and_conversation(&state, org, agent_id, conversation_id)?;
    let engine = state.engine.clone().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "turn_unavailable",
            "the turn is not enabled in this server: set the model key to talk in the test chat",
        )
    })?;

    let multipart = multipart.map_err(|_| {
        ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid_body",
            "send the body as `multipart/form-data` with the text in `text` and the files in `file`",
        )
    })?;

    if !state.reserve_test_turn(conversation_id) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "turn_in_progress",
            "this conversation already has a turn in progress: close the other tab or wait for the answer",
        ));
    }
    let mut guard = SseGuard::new(state.clone(), conversation_id);

    let (text, file) = read_multipart(multipart).await?;
    if text.is_empty() && file.is_empty() {
        return Err(ApiError::validation(
            "text",
            "send a text or at least one file",
        ));
    }
    let (attachments, received) = receive_files(&state, org, file).await?;

    let (message, reopened) = state.store.messages().write_with_attachments_reopened(
        org,
        NewMessage {
            conversation_id,
            direction: Direction::Inbound,
            role: Role::User,
            text: text.clone(),
            attachments_json: "[]".to_owned(),
            external_id: None,
            turn_id: None,
            origin: poph_store::Origin::Agent,
            author_name: None,
        },
        &attachments,
    )?;
    state
        .store
        .conversations()
        .touch(org, conversation_id, state.store.now())?;
    super::audit::register(
        &state,
        &ident,
        Some(org),
        "test_chat_message",
        "conversation",
        conversation_id.to_string(),
    )?;

    let entry = TurnInput::new(org, conversation_id, message.id);
    guard.entry = Some(entry.clone());

    let (tx, rx) = mpsc::unbounded_channel::<StreamOutput>();
    let delivery = state.turn.clone();
    tokio::spawn(async move {
        let mut observer = SseObserver { tx: tx.clone() };
        let result = engine.run(entry, &mut observer).await;
        if let Some(delivery) = delivery {
            let _ = delivery
                .send_pending_console(org, &TransportConsole::silencioso())
                .await;
        }
        match result {
            Ok(summary) => {
                let _ = tx.send(StreamOutput::Summary(Box::new(summary)));
            }
            Err(error) => {
                tracing::warn!(error = %error, "the test chat turn could not start");
                let _ = tx.send(StreamOutput::Error(
                    "could not open the turn of this message".to_owned(),
                ));
            }
        }
    });

    let first = message_event(conversation_id, message.id, &text, &received, reopened);
    let flow_of_event = stream::unfold(
        (rx, guard, Some(first), 0u64),
        |(mut rx, guard, initial, mut seq)| async move {
            let event = match initial {
                Some(first) => first,
                None => {
                    let output = rx.recv().await?;
                    match output {
                        StreamOutput::Event(event) => sse_event(event),
                        StreamOutput::Summary(summary) => end_event(&summary),
                        StreamOutput::Error(error) => Event::default()
                            .event("erro")
                            .json_data(json!({
                                "code": "turno_falhou",
                                "message": format!("the turn finished without an answer: {error}"),
                            }))
                            .unwrap_or_else(|_| Event::default().event("erro").data("{}")),
                    }
                }
            };
            seq += 1;
            Some((
                Ok::<_, Infallible>(event.id(seq.to_string())),
                (rx, guard, None, seq),
            ))
        },
    );
    Ok((
        [("cache-control", "no-cache"), ("x-accel-buffering", "no")],
        Sse::new(flow_of_event).keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(10))
                .text("ping"),
        ),
    )
        .into_response())
}

#[doc = " Documented body of `POST …/messages` (multipart). The `file` field may repeat."]
#[doc = ""]
#[doc = " The route reads the multipart by the field names; the type exists for the published contract."]
#[allow(dead_code)]
#[derive(Debug, ToSchema)]
#[schema(as = TestMessageData)]
pub struct TestMessageData {
    #[doc = " Customer text. Optional when there is a file."]
    pub text: Option<String>,
    #[doc = " Customer file (image, PDF or Office). There may be more than one."]
    #[schema(value_type = String, format = Binary)]
    pub file: Option<String>,
}

async fn read_multipart(
    mut multipart: Multipart,
) -> Result<(String, Vec<(String, Vec<u8>)>), ApiError> {
    let mut text = String::new();
    let mut file: Vec<(String, Vec<u8>)> = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::invalid("invalid multipart body or larger than the limit"))?
    {
        read_field(&mut text, &mut file, field).await?;
    }
    Ok((text.trim().to_owned(), file))
}

async fn read_field(
    text: &mut String,
    file: &mut Vec<(String, Vec<u8>)>,
    field: Field<'_>,
) -> Result<(), ApiError> {
    match field.name() {
        Some("text") => {
            *text = field
                .text()
                .await
                .map_err(|_| ApiError::invalid("the `text` field is not text"))?;
        }
        Some("file") => {
            let name = field
                .file_name()
                .map(str::to_owned)
                .unwrap_or_else(|| "file".to_owned());
            let bytes = field
                .bytes()
                .await
                .map_err(|_| ApiError::invalid("could not read the uploaded file"))?
                .to_vec();
            file.push((name, bytes));
        }
        _ => {}
    }
    Ok(())
}

async fn receive_files(
    state: &ServerState,
    org: OrgId,
    file: Vec<(String, Vec<u8>)>,
) -> Result<(Vec<NewChannelAttachment>, Vec<Value>), ApiError> {
    if file.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let config = std::sync::Arc::clone(&state.files);
    let folder_blobs = state.config.blobs();
    let processed = tokio::task::spawn_blocking(move || {
        file.into_iter()
            .map(|(name, bytes)| {
                let stored =
                    poph_files::store(&config, org, &name, std::io::Cursor::new(bytes.as_slice()))?;
                let content = poph_files::read(&config, &stored)?;
                Ok((stored, name, content))
            })
            .collect::<Vec<Result<_, FileError>>>()
    })
    .await
    .map_err(|_| ApiError::internal())?;

    let mut attachments = Vec::with_capacity(processed.len());
    let mut summary = Vec::with_capacity(processed.len());
    for item in processed {
        let (stored, submitted_name, content) = item.map_err(file_error)?;
        let blob_path = stored
            .blob_path
            .strip_prefix(&folder_blobs)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .map_err(|_| ApiError::internal())?;
        let (extracted_text, extraction_status) = match content {
            Content::Image { .. } => (None, "skipped"),
            Content::Text { envelopado, .. } => (Some(envelopado), "ok"),
            Content::NoText => (None, "failed"),
            Content::Skipped => (None, "skipped"),
        };
        summary.push(json!({
            "name": stored.original_name,
            "sent_as": submitted_name,
            "mime": stored.mime_real,
            "size_bytes": stored.size_bytes,
            "sha256": stored.sha256,
            "extraction_status": extraction_status,
        }));
        attachments.push(NewChannelAttachment {
            name: stored.original_name,
            mime: stored.mime_real,
            size_bytes: stored.size_bytes,
            sha256: stored.sha256,
            blob_path,
            extracted_text,
            extraction_status,
            stored_at: None,
        });
    }
    Ok((attachments, summary))
}

fn file_error(error: FileError) -> ApiError {
    match error {
        FileError::Large {
            size_mb: upload_size_mb,
            limit_mb: upload_limit_mb,
        } => ApiError::validation(
            "file",
            format!(
                "the file is {upload_size_mb:.1} MB and the per-file limit is {upload_limit_mb:.0} MB"
            ),
        ),
        FileError::Empty => ApiError::validation("file", "the file is empty"),
        FileError::UnsupportedType(reason) => {
            ApiError::validation("file", format!("file refused: {reason}"))
        }
        FileError::MisleadingExtension { declared, real } => ApiError::validation(
            "file",
            format!("file refused: the name ends in .{declared}, but the content is {real}"),
        ),
        FileError::Reading(reason) => {
            ApiError::validation("file", format!("could not read the file: {reason}"))
        }
        FileError::Time {
            limit_seconds: time_limit_seconds,
        } => ApiError::validation(
            "file",
            format!("the file read passed {time_limit_seconds} s and was interrupted"),
        ),
        FileError::Extractor(detail) => {
            tracing::error!(detail = %detail, "file reader unavailable");
            ApiError::internal()
        }
        FileError::WriteOutcome(detail) => {
            tracing::error!(detail = %detail, "could not write the attachment blob");
            ApiError::internal()
        }
        FileError::Configuration(detail) => {
            tracing::error!(detail = %detail, "invalid file configuration");
            ApiError::internal()
        }
        other => ApiError::validation("file", format!("file refused: {other}")),
    }
}

fn message_event(
    conversation: ConversationId,
    message: MessageId,
    text: &str,
    received: &[Value],
    reopened: bool,
) -> Event {
    Event::default()
        .event("mensagem")
        .json_data(json!({
            "conversation_id": conversation.to_string(),
            "message_id": message.to_string(),
            "text": text,
            "attachments": received,
            "reopened": reopened,
        }))
        .unwrap_or_else(|_| Event::default().event("mensagem").data("{}"))
}

fn sse_event(event: TurnEvent) -> Event {
    match event {
        TurnEvent::Started {
            turn,
            agent: agent_id,
            conversation,
        } => Event::default()
            .event("inicio")
            .json_data(json!({
                "turn_id": turn.to_string(),
                "agent_id": agent_id.to_string(),
                "conversation_id": conversation.to_string(),
            }))
            .unwrap_or_else(|_| Event::default().event("inicio").data("{}")),
        TurnEvent::Text(delta) => Event::default()
            .event("texto")
            .json_data(json!({ "delta": delta }))
            .unwrap_or_else(|_| Event::default().event("texto").data("{}")),
        TurnEvent::Base { sources } => Event::default()
            .event("base")
            .json_data(json!({ "sources": sources }))
            .unwrap_or_else(|_| Event::default().event("base").data("{}")),
        TurnEvent::Tool { name, round } => Event::default()
            .event("ferramenta")
            .json_data(json!({ "name": name, "round": round }))
            .unwrap_or_else(|_| Event::default().event("ferramenta").data("{}")),
        TurnEvent::UiRequest { call_id, actions } => Event::default()
            .event("ui.request")
            .json_data(json!({ "call_id": call_id, "actions": actions }))
            .unwrap_or_else(|_| Event::default().event("ui.request").data("{}")),
        TurnEvent::Handoff {
            department,
            risk_kind: risk_type,
            guidance,
        } => Event::default()
            .event("transferencia")
            .json_data(json!({
                "department_id": department.map(|d| d.to_string()),
                "risk_type": risk_type,
                "guidance": guidance,
            }))
            .unwrap_or_else(|_| Event::default().event("transferencia").data("{}")),
        TurnEvent::End { state, reason } => Event::default()
            .event("fim")
            .json_data(json!({ "state": state, "reason": reason }))
            .unwrap_or_else(|_| Event::default().event("fim").data("{}")),
    }
}

fn end_event(summary: &TurnSummary) -> Event {
    Event::default()
        .event("fim")
        .json_data(json!({
            "turn_id": summary.turn.to_string(),
            "state": summary.state.as_text(),
            "reason": summary.end_reason,
            "text": summary.text,
            "error": summary.error,
            "model_call_failed": summary.model_failure,
            "messages": summary.messages.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
            "input_tokens": summary.input_tokens,
            "output_tokens": summary.output_tokens,
            "model": summary.model,
            "timings": {
                "queue_ms": summary.timings.queue_ms,
                "assembly_ms": summary.timings.assembly_ms,
                "first_text_ms": summary.timings.first_text_ms,
                "total_ms": summary.timings.total_ms,
                "tool_rounds": summary.timings.tool_rounds,
            },
        }))
        .unwrap_or_else(|_| Event::default().event("fim").data("{}"))
}
