use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use poph_store::{
    Direction, InternalMessage, LIMIT_REPLY_THUMBNAIL_BYTES, Message, MessageReply,
    REPLY_CONFLICT_ENTITY, REPLY_NOT_SUPPORTED_REASON, ReplyAuthorKind, ReplyKind, ReplyScope,
    ReplyThumbnail, ResolvedReplyTarget, Role, StoreError,
};
use poph_types::{ConversationId, DomainError, MessageId, OrgId};
use serde_json::{Value, json};

use crate::error::ApiError;
use crate::manifests::ManifestFailure;
use crate::state::ServerState;

const THUMBNAIL_TIMEOUT: Duration = Duration::from_millis(1500);
const POLL_INTERVAL: Duration = Duration::from_millis(5);

pub const CODE_REPLY_TARGET_NOT_FOUND: &str = "reply_target_not_found";
pub const CODE_REPLY_NOT_SUPPORTED: &str = "reply_not_supported";

pub fn parse_reply_parameter(raw: Option<&str>) -> Result<Option<MessageId>, ApiError> {
    match raw.map(str::trim) {
        None => Ok(None),
        Some("") => Err(ApiError::validation(
            "reply_to_message_id",
            "provide a message id",
        )),
        Some(text) => text
            .parse::<MessageId>()
            .map(Some)
            .map_err(|_| ApiError::validation("reply_to_message_id", "provide a message id")),
    }
}

pub fn reply_target_not_found() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        CODE_REPLY_TARGET_NOT_FOUND,
        "the message to reply to was not found in this conversation",
    )
}

pub fn reply_not_supported() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        CODE_REPLY_NOT_SUPPORTED,
        "the message cannot be quoted in this conversation",
    )
}

pub fn map_reply_store_error(error: StoreError) -> ApiError {
    match &error {
        StoreError::Domain(DomainError::NotFound { entity, .. }) if *entity == "message" => {
            reply_target_not_found()
        }
        StoreError::Domain(DomainError::Conflict { entity, reason, .. })
            if *entity == REPLY_CONFLICT_ENTITY && reason == REPLY_NOT_SUPPORTED_REASON =>
        {
            reply_not_supported()
        }
        _ => ApiError::from(error),
    }
}

pub async fn channel_accepts_replies(e: &ServerState, kind: &str) -> bool {
    match e.manifests.manifest(kind).await {
        Ok(manifest) => manifest.capabilities.reply,
        Err(ManifestFailure::Undeclared) => kind.eq_ignore_ascii_case("whatsapp"),
        Err(ManifestFailure::Unavailable { .. }) => false,
    }
}

fn has_external_address(target: &ResolvedReplyTarget) -> bool {
    target.integration_id.is_some()
        && target
            .chat_key
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
}

pub async fn validate_conversation_target(
    e: &ServerState,
    org: OrgId,
    conversation: &poph_store::Conversation,
    target: Option<MessageId>,
) -> Result<Option<ResolvedReplyTarget>, ApiError> {
    let Some(target_id) = target else {
        return Ok(None);
    };
    let resolved = e
        .store
        .replies()
        .resolve_target(org, conversation.id, target_id)
        .map_err(map_reply_store_error)?;
    if !channel_accepts_replies(e, &conversation.channel).await {
        return Err(reply_not_supported());
    }
    if !has_external_address(&resolved) {
        return Err(reply_not_supported());
    }
    Ok(Some(resolved))
}

pub fn validate_internal_target(
    e: &ServerState,
    org: OrgId,
    conversation_id: ConversationId,
    target: Option<MessageId>,
) -> Result<Option<ResolvedReplyTarget>, ApiError> {
    let Some(target_id) = target else {
        return Ok(None);
    };
    e.store
        .replies()
        .resolve_target(org, conversation_id, target_id)
        .map(Some)
        .map_err(map_reply_store_error)
}

pub fn message_reply_json(reply: &MessageReply) -> Value {
    let (state, message_id) = match reply.quoted_message_id {
        Some(id) => ("linked", Some(id.to_string())),
        None => match reply.scope {
            ReplyScope::Conversation => ("missing", None),
            ReplyScope::Chat => ("other_conversation", None),
            ReplyScope::Elsewhere => ("other_chat", None),
        },
    };
    let author_id = (reply.summary.author_kind == ReplyAuthorKind::Member)
        .then(|| reply.summary.author_id.clone())
        .flatten();
    let thumbnail = reply.summary.thumbnail.as_ref().map(|thumbnail| {
        json!({
            "mime": thumbnail.mime,
            "data": thumbnail.data,
        })
    });
    json!({
        "message_id": message_id,
        "state": state,
        "author": {
            "kind": reply.summary.author_kind.as_text(),
            "id": author_id,
            "name": reply.summary.author_name,
            "participant_number": Value::Null,
        },
        "kind": reply.summary.kind.as_text(),
        "text": reply.summary.text,
        "duration_ms": reply.summary.duration_ms,
        "file_name": reply.summary.file_name,
        "protected": reply.summary.protected,
        "thumbnail": thumbnail,
        "delivery": reply.delivery.map(|delivery| delivery.as_text()),
    })
}

fn reply_fields_value(can_reply: bool, reply: Value) -> Value {
    json!({
        "can_reply": can_reply,
        "reply": reply,
    })
}

pub fn attach_reply_fields(value: &mut Value, fields: Option<&Value>) {
    let Some(map) = value.as_object_mut() else {
        return;
    };
    let (can_reply, reply) = match fields.and_then(Value::as_object) {
        Some(fields) => (
            fields
                .get("can_reply")
                .cloned()
                .unwrap_or_else(|| json!(false)),
            fields.get("reply").cloned().unwrap_or(Value::Null),
        ),
        None => (json!(false), Value::Null),
    };
    map.insert("can_reply".to_owned(), can_reply);
    map.insert("reply".to_owned(), reply);
}

fn conversation_has_address(conversation: &poph_store::Conversation) -> bool {
    conversation.integration_id.is_some()
        && conversation
            .external_peer
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
}

fn conversation_message_can_reply(
    e: &ServerState,
    org: OrgId,
    conversation_id: ConversationId,
    message: &Message,
    has_address: bool,
) -> Result<bool, ApiError> {
    if !has_address || matches!(message.role, Role::Tool | Role::System) {
        return Ok(false);
    }
    if message.direction == Direction::Inbound {
        return Ok(true);
    }
    match e
        .store
        .replies()
        .resolve_target(org, conversation_id, message.id)
    {
        Ok(_) => Ok(true),
        Err(StoreError::Domain(_)) => Ok(false),
        Err(other) => Err(ApiError::from(other)),
    }
}

pub async fn conversation_fields(
    e: &ServerState,
    org: OrgId,
    conversation: &poph_store::Conversation,
    messages: &[Message],
    caller_write: bool,
) -> Result<HashMap<MessageId, Value>, ApiError> {
    let ids: Vec<MessageId> = messages.iter().map(|message| message.id).collect();
    let stored = e
        .store
        .replies()
        .load_for_messages(org, conversation.id, &ids)?;
    let capable = caller_write && channel_accepts_replies(e, &conversation.channel).await;
    let has_address = conversation_has_address(conversation);
    let mut fields = HashMap::with_capacity(messages.len());
    for message in messages {
        let can_reply = if capable {
            conversation_message_can_reply(e, org, conversation.id, message, has_address)?
        } else {
            false
        };
        let reply = stored
            .get(&message.id)
            .map(message_reply_json)
            .unwrap_or(Value::Null);
        fields.insert(message.id, reply_fields_value(can_reply, reply));
    }
    Ok(fields)
}

fn internal_message_can_reply(
    e: &ServerState,
    org: OrgId,
    conversation_id: ConversationId,
    message_id: MessageId,
) -> Result<bool, ApiError> {
    match e
        .store
        .replies()
        .resolve_target(org, conversation_id, message_id)
    {
        Ok(_) => Ok(true),
        Err(StoreError::Domain(_)) => Ok(false),
        Err(other) => Err(ApiError::from(other)),
    }
}

pub fn internal_fields(
    e: &ServerState,
    org: OrgId,
    conversation_id: ConversationId,
    messages: &[InternalMessage],
    caller_write: bool,
) -> Result<HashMap<MessageId, Value>, ApiError> {
    let ids: Vec<MessageId> = messages.iter().map(|message| message.id).collect();
    let stored = e
        .store
        .replies()
        .load_for_messages(org, conversation_id, &ids)?;
    let mut fields = HashMap::with_capacity(messages.len());
    for message in messages {
        let can_reply =
            caller_write && internal_message_can_reply(e, org, conversation_id, message.id)?;
        let reply = stored
            .get(&message.id)
            .map(message_reply_json)
            .unwrap_or(Value::Null);
        fields.insert(message.id, reply_fields_value(can_reply, reply));
    }
    Ok(fields)
}

fn local_blob_path(folder: &Path, org: OrgId, blob_path: &str, sha256: &str) -> Option<PathBuf> {
    let candidate = PathBuf::from(blob_path);
    let candidate = if candidate.is_absolute() {
        candidate
    } else if candidate
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        folder.join(candidate)
    } else {
        PathBuf::new()
    };
    if !candidate.as_os_str().is_empty() && candidate.starts_with(folder) && candidate.is_file() {
        return Some(candidate);
    }
    if sha256.is_empty() {
        return None;
    }
    let by_hash = folder.join(org.to_string()).join(sha256);
    by_hash.is_file().then_some(by_hash)
}

pub async fn create_reply_thumbnail(
    e: &ServerState,
    org: OrgId,
    target: &ResolvedReplyTarget,
) -> Option<ReplyThumbnail> {
    let mode = match target.summary.kind {
        ReplyKind::Image | ReplyKind::Gif | ReplyKind::Sticker => "image",
        ReplyKind::Video => "video",
        _ => return None,
    };
    if target.summary.protected {
        return None;
    }
    let started = Instant::now();
    let attachments = e
        .store
        .messages()
        .attachments(org, target.message_id)
        .ok()?;
    let attachment = attachments.into_iter().find(|attachment| {
        !attachment.dangerous
            && attachment.extraction_reason.as_deref() != Some("password")
            && !attachment.blob_path.trim().is_empty()
    })?;
    let source = local_blob_path(
        &e.files.blob_folder,
        org,
        &attachment.blob_path,
        &attachment.sha256,
    )?;
    let program = e.files.effective_extractor_path().ok()?;
    if !program.is_file() {
        return None;
    }
    let folder = e.files.blob_folder.clone();
    std::fs::create_dir_all(&folder).ok()?;
    let output = folder.join(format!(
        ".reply-thumb-{}-{}.img",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    ));
    let remaining = THUMBNAIL_TIMEOUT.checked_sub(started.elapsed())?;
    let memory_cap = e.files.extraction_memory_bytes;
    tokio::task::spawn_blocking(move || {
        run_thumbnail(&program, mode, memory_cap, &source, &output, remaining)
    })
    .await
    .ok()
    .flatten()
}

fn run_thumbnail(
    program: &Path,
    mode: &str,
    memory_cap: u64,
    input: &Path,
    output: &Path,
    timeout: Duration,
) -> Option<ReplyThumbnail> {
    let deadline = Instant::now() + timeout;
    let mut child = Command::new(program)
        .arg("thumbnail")
        .arg(mode)
        .arg(memory_cap.to_string())
        .arg(input)
        .arg(output)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(output);
                    return None;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(output);
                return None;
            }
        }
    };
    if !status.success() {
        let _ = std::fs::remove_file(output);
        return None;
    }
    let mut stdout = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_end(&mut stdout);
    }
    let _ = child.wait();
    let value: Value = serde_json::from_slice(&stdout).ok()?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let _ = std::fs::remove_file(output);
        return None;
    }
    let mime = value
        .get("mime_type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if !matches!(mime.as_str(), "image/jpeg" | "image/png" | "image/webp") {
        let _ = std::fs::remove_file(output);
        return None;
    }
    let bytes = std::fs::read(output).ok();
    let _ = std::fs::remove_file(output);
    let bytes = bytes?;
    if bytes.is_empty() || bytes.len() > LIMIT_REPLY_THUMBNAIL_BYTES {
        return None;
    }
    Some(ReplyThumbnail {
        mime,
        data: STANDARD.encode(bytes),
    })
}

pub async fn apply_created_thumbnail(
    e: &ServerState,
    org: OrgId,
    message: MessageId,
    target: Option<&ResolvedReplyTarget>,
) -> Result<(), ApiError> {
    let Some(target) = target else {
        return Ok(());
    };
    let Some(thumbnail) = create_reply_thumbnail(e, org, target).await else {
        return Ok(());
    };
    let _ = e
        .store
        .replies()
        .set_thumbnail(org, message, Some(thumbnail))?;
    Ok(())
}
