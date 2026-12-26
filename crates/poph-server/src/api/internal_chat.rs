//! Internal chat between attendants: conversations with `channel = 'internal'`, their messages,
//! their read markers and their participants.
//!
//! An internal conversation is not a customer conversation: it has no integration, no turn and no
//! outbox, it never creates a case, and the customer message route answers
//! `409 conversation_closed` for it because the row is stored `closed`. Only a participant reads and
//! writes it; a conversation of another actor answers `404`, so the route never reveals that it
//! exists. The creator of a group or a manager removes a participant; anyone leaves; a direct
//! conversation does not remove a participant. A new message publishes `message.created` with the
//! participant list and every participant change publishes `conversation.updated`.

use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use poph_store::{
    InternalConversation, InternalConversationItem, InternalLastMessage, InternalMessage,
    InternalParticipant, LIMIT_PARTICIPANT_ID, LIMIT_PARTICIPANTS, NewInternalConversation,
    ParticipantRemoval,
};
use poph_types::{ConversationId, MessageId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::orgs::OrgPath;
use super::{ListJson, PageQuery, next_cursor};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const LIMIT_TITLE: usize = 120;

const LIMIT_INTERNAL_TEXT_BYTES: usize = 16 * 1024;

const LIMIT_AUTHOR_NAME: usize = 100;

const MANAGER_ROLES: [&str; 3] = ["manager", "admin", "owner"];

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations",
            get(list).post(create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages",
            get(messages).post(send_message),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/read",
            post(read),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants",
            post(add_participants),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants/{actor_id}",
            delete(remove_participant),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/leave",
            post(leave),
        )
}

#[derive(Deserialize)]
pub struct InternalPath {
    org_id: String,
    conversation_id: String,
}

#[derive(Deserialize)]
pub struct InternalParticipantPath {
    org_id: String,
    conversation_id: String,
    actor_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = InternalConversationBody)]
pub struct BodyNewInternalConversation {
    #[schema(max_length = 120)]
    title: Option<String>,
    #[serde(default)]
    participant_ids: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = InternalMessageBody)]
pub struct BodyInternalMessage {
    #[schema(min_length = 1, max_length = 16384)]
    text: String,
    #[doc = " Message id of the same internal conversation that this message replies to."]
    #[schema(max_length = 64)]
    reply_to_message_id: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = InternalParticipantsBody)]
pub struct BodyInternalParticipants {
    #[serde(default)]
    actor_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = InternalReadBody)]
pub struct BodyInternalRead {
    #[serde(default, alias = "message_id")]
    last_read_message_id: Option<String>,
}

fn clean_title(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let clean = raw.trim();
    if clean.is_empty() {
        return Ok(None);
    }
    if clean.chars().count() > LIMIT_TITLE {
        return Err(ApiError::validation(
            "title",
            format!("provide at most {LIMIT_TITLE} characters"),
        ));
    }
    Ok(Some(clean.to_owned()))
}

fn clean_actor_ids(field: &'static str, raw: &[String]) -> Result<Vec<String>, ApiError> {
    if raw.len() > LIMIT_PARTICIPANTS {
        return Err(ApiError::validation(
            field,
            format!("provide at most {LIMIT_PARTICIPANTS} participants"),
        ));
    }
    let mut clean: Vec<String> = Vec::new();
    for actor in raw {
        let actor = actor.trim();
        if actor.is_empty() {
            continue;
        }
        if actor.chars().count() > LIMIT_PARTICIPANT_ID {
            return Err(ApiError::validation(
                field,
                format!("provide actor ids of at most {LIMIT_PARTICIPANT_ID} characters"),
            ));
        }
        if actor.chars().any(char::is_control) {
            return Err(ApiError::validation(
                field,
                "an actor id has a control character",
            ));
        }
        if !clean.iter().any(|known| known == actor) {
            clean.push(actor.to_owned());
        }
    }
    Ok(clean)
}

fn clean_author_name(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(LIMIT_AUTHOR_NAME).collect())
}

pub(super) fn author_name(
    e: &ServerState,
    org: OrgId,
    identity: &Identity,
) -> Result<String, ApiError> {
    let claim_name = match identity {
        Identity::External {
            name: Some(name), ..
        } => clean_author_name(name),
        _ => None,
    };
    if let Some(name) = claim_name {
        return Ok(name);
    }
    let actor_id = identity.actor_id();
    let names = e
        .store
        .actor_profiles()
        .names_for(org, std::slice::from_ref(&actor_id))?;
    if let Some(name) = names
        .get(&actor_id)
        .and_then(|name| clean_author_name(name))
    {
        return Ok(name);
    }
    let raw = match identity {
        Identity::Token { label, .. } => label.as_str(),
        Identity::External { subject, .. } => subject.as_str(),
    };
    Ok(clean_author_name(raw)
        .unwrap_or_else(|| crate::matrix_response::DEFAULT_ATTENDANT_NAME.to_owned()))
}

pub(super) fn is_actor_id_name(name: &str, actor_id: &str) -> bool {
    let raw = actor_id
        .strip_prefix("user:")
        .or_else(|| actor_id.strip_prefix("global:"))
        .unwrap_or(actor_id);
    name == actor_id || name == raw
}

pub(super) fn resolved_stored_name(
    stored: Option<&str>,
    actor_id: Option<&str>,
    names: &HashMap<String, String>,
) -> Option<String> {
    let trimmed = stored.map(str::trim).unwrap_or("");
    if let Some(actor_id) = actor_id
        && (trimmed.is_empty() || is_actor_id_name(trimmed, actor_id))
        && let Some(clean) = names
            .get(actor_id)
            .map(|name| name.trim())
            .filter(|name| !name.is_empty())
    {
        return Some(clean.to_owned());
    }
    stored.map(str::to_owned)
}

pub(crate) fn remember_own_name(
    e: &ServerState,
    org: OrgId,
    identity: &Identity,
) -> Result<(), ApiError> {
    let Identity::External {
        name: Some(name), ..
    } = identity
    else {
        return Ok(());
    };
    let Some(name) = clean_author_name(name) else {
        return Ok(());
    };
    let actor_id = identity.actor_id();
    let known = e
        .store
        .actor_profiles()
        .names_for(org, std::slice::from_ref(&actor_id))?;
    if known.get(&actor_id).map(String::as_str) == Some(name.as_str()) {
        return Ok(());
    }
    e.store.actor_profiles().remember(org, &actor_id, &name)?;
    Ok(())
}

pub(crate) fn display_names(
    e: &ServerState,
    org: OrgId,
    actor_ids: &[String],
) -> Result<HashMap<String, String>, ApiError> {
    let mut names = e.store.actor_profiles().names_for(org, actor_ids)?;
    let missing: Vec<String> = actor_ids
        .iter()
        .filter(|actor_id| !names.contains_key(actor_id.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        names.extend(e.store.internal_chat().latest_author_names(org, &missing)?);
    }
    Ok(names)
}

fn participant_actor_ids(conversation: &InternalConversation) -> Vec<String> {
    let mut seen = HashSet::new();
    conversation
        .participants
        .iter()
        .filter(|participant| seen.insert(participant.actor_id.clone()))
        .map(|participant| participant.actor_id.clone())
        .collect()
}

fn is_manager(identity: &Identity) -> bool {
    match identity {
        Identity::Token { .. } => true,
        Identity::External {
            roles, platform, ..
        } => {
            *platform
                || roles.iter().any(|role| {
                    MANAGER_ROLES
                        .iter()
                        .any(|manager| role.eq_ignore_ascii_case(manager))
                })
        }
    }
}

fn participant_json(participant: &InternalParticipant, names: &HashMap<String, String>) -> Value {
    json!({
        "actor_id": participant.actor_id,
        "display_name": names.get(&participant.actor_id),
        "role": participant.role,
        "added_at": participant.added_at,
    })
}

fn conversation_json(
    conversation: &InternalConversation,
    names: &HashMap<String, String>,
) -> Value {
    let participants: Vec<Value> = conversation
        .participants
        .iter()
        .map(|participant| participant_json(participant, names))
        .collect();
    let conversation_type = if conversation.is_group() {
        "group"
    } else {
        "direct"
    };
    json!({
        "id": conversation.id.to_string(),
        "org_id": conversation.org_id.to_string(),
        "channel": poph_store::CHANNEL_INTERNAL,
        "title": conversation.title,
        "type": conversation_type,
        "created_by": conversation.creator(),
        "participants": participants,
        "created_at": conversation.created_at,
        "updated_at": conversation.updated_at,
        "last_message_at": conversation.last_message_at,
    })
}

fn last_message_json(message: &InternalLastMessage, names: &HashMap<String, String>) -> Value {
    json!({
        "id": message.id.to_string(),
        "author_id": message.author_id,
        "author_name": resolved_stored_name(
            message.author_name.as_deref(),
            message.author_id.as_deref(),
            names,
        ),
        "text": super::conversations::preview_text(&message.text),
        "created_at": message.created_at,
    })
}

fn conversation_item_json(
    item: &InternalConversationItem,
    names: &HashMap<String, String>,
) -> Value {
    let mut value = conversation_json(&item.conversation, names);
    value["last_message"] = item
        .last_message
        .as_ref()
        .map(|message| last_message_json(message, names))
        .unwrap_or(Value::Null);
    value["unread"] = json!(item.unread);
    value["event_seq"] = json!(item.event_seq);
    value
}

fn attachment_values(
    e: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    attachments: &[poph_store::AttachmentRecord],
) -> Vec<Value> {
    attachments
        .iter()
        .map(|attachment| {
            let url = e
                .media_signing_key
                .as_deref()
                .map(|key| super::attachments::signed_path(key, org, conversation, attachment.id));
            super::conversations::attachment_json(attachment, url)
        })
        .collect()
}

pub(super) fn message_json_for(
    e: &ServerState,
    org: OrgId,
    message: &InternalMessage,
    names: &HashMap<String, String>,
) -> Value {
    json!({
        "id": message.id.to_string(),
        "org_id": message.org_id.to_string(),
        "conversation_id": message.conversation_id.to_string(),
        "channel": poph_store::CHANNEL_INTERNAL,
        "author_id": message.author_id,
        "author_name": resolved_stored_name(
            message.author_name.as_deref(),
            message.author_id.as_deref(),
            names,
        ),
        "text": message.text,
        "attachments": attachment_values(e, org, message.conversation_id, &message.attachments),
        "created_at": message.created_at,
    })
}

pub(super) fn message_value_with_replies(
    e: &ServerState,
    org: OrgId,
    message: &InternalMessage,
    names: &HashMap<String, String>,
    caller_write: bool,
) -> Result<Value, ApiError> {
    let mut value = message_json_for(e, org, message, names);
    let fields = super::replies::internal_fields(
        e,
        org,
        message.conversation_id,
        std::slice::from_ref(message),
        caller_write,
    )?;
    super::replies::attach_reply_fields(&mut value, fields.get(&message.id));
    Ok(value)
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations", tag="internal-chat", operation_id="internal_conversations_create", security(("bearer"=[])), params(("org_id"=String, Path)), request_body=BodyNewInternalConversation, responses((status=201, description="Internal conversation created with the creator and the participants", body=Value), (status=400, description="Invalid body, title or participant id", body=crate::error::ErrorResponse), (status=403, description="Identity of another org", body=crate::error::ErrorResponse)))]
pub async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    body: Result<Json<BodyNewInternalConversation>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid("invalid JSON body: use {\"title\": ..., \"participant_ids\": [...]}")
    })?;
    let title = clean_title(data.title)?;
    let participants = clean_actor_ids("participant_ids", &data.participant_ids)?;
    remember_own_name(&e, org, &ident)?;
    let conversation = e.store.internal_chat().create(
        org,
        NewInternalConversation {
            title: title.as_deref(),
            created_by: &ident.actor_id(),
            participant_ids: &participants,
        },
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "create",
        "internal_conversation",
        conversation.id.to_string(),
    )?;
    let names = display_names(&e, org, &participant_actor_ids(&conversation))?;
    Ok((
        StatusCode::CREATED,
        Json(conversation_json(&conversation, &names)),
    )
        .into_response())
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/internal-conversations", tag="internal-chat", operation_id="internal_conversations_list", security(("bearer"=[])), params(("org_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Internal conversations of the actor", body=ListJson<Value>), (status=403, description="Identity of another org", body=crate::error::ErrorResponse)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let page = q.page()?;
    remember_own_name(&e, org, &ident)?;
    let conversations = e
        .store
        .internal_chat()
        .list_for(org, &ident.actor_id(), page)?;
    let actor_ids: Vec<String> = conversations
        .iter()
        .flat_map(|item| participant_actor_ids(&item.conversation))
        .chain(conversations.iter().filter_map(|item| {
            item.last_message
                .as_ref()
                .and_then(|message| message.author_id.clone())
        }))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let names = display_names(&e, org, &actor_ids)?;
    let items: Vec<Value> = conversations
        .iter()
        .map(|item| conversation_item_json(item, &names))
        .collect::<Vec<_>>();
    let next = next_cursor(&items, page.limit, |value| {
        value["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson {
        items,
        next_cursor: next,
    }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages", tag="internal-chat", operation_id="internal_conversations_messages_list", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Messages of an internal conversation of the actor", body=ListJson<Value>), (status=404, description="Conversation outside the org or of another actor", body=crate::error::ErrorResponse)))]
pub async fn messages(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let page = q.page()?;
    remember_own_name(&e, org, &ident)?;
    let messages =
        e.store
            .internal_chat()
            .messages(org, conversation_id, &ident.actor_id(), page)?;
    let author_ids: Vec<String> = messages
        .iter()
        .filter_map(|message| message.author_id.clone())
        .collect();
    let names = display_names(&e, org, &author_ids)?;
    let reply_fields = super::replies::internal_fields(
        &e,
        org,
        conversation_id,
        &messages,
        super::reactions::caller_can_write(&e, &ident),
    )?;
    let items: Vec<Value> = messages
        .iter()
        .map(|message| {
            let mut value = message_json_for(&e, org, message, &names);
            super::replies::attach_reply_fields(&mut value, reply_fields.get(&message.id));
            value
        })
        .collect();
    let next = next_cursor(&items, page.limit, |value| {
        value["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson {
        items,
        next_cursor: next,
    }))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages", tag="internal-chat", operation_id="internal_conversations_message_create", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body=BodyInternalMessage, responses((status=201, description="Message stored: no outbox item, no status change and a `message.created` event", body=Value), (status=400, description="Invalid body, empty text or malformed `reply_to_message_id`", body=crate::error::ErrorResponse), (status=404, description="Conversation outside the org or of another actor, or reply target not in this conversation (`reply_target_not_found`)", body=crate::error::ErrorResponse), (status=409, description="Reply not supported (`reply_not_supported`)", body=crate::error::ErrorResponse)))]
pub async fn send_message(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalPath>,
    body: Result<Json<BodyInternalMessage>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let Json(data) =
        body.map_err(|_| ApiError::invalid("invalid JSON body: use {\"text\": ...}"))?;
    let text = data.text.trim();
    if text.is_empty() {
        return Err(ApiError::validation("text", "provide the message text"));
    }
    if text.len() > LIMIT_INTERNAL_TEXT_BYTES {
        return Err(ApiError::validation(
            "text",
            format!("provide at most {LIMIT_INTERNAL_TEXT_BYTES} bytes"),
        ));
    }
    let reply_id = super::replies::parse_reply_parameter(data.reply_to_message_id.as_deref())?;
    e.store
        .internal_chat()
        .conversation_for(org, conversation_id, &ident.actor_id())?;
    let reply_target =
        super::replies::validate_internal_target(&e, org, conversation_id, reply_id)?;
    remember_own_name(&e, org, &ident)?;
    let name = author_name(&e, org, &ident)?;
    let message = e
        .store
        .internal_chat()
        .post(
            org,
            conversation_id,
            &ident.actor_id(),
            &name,
            text,
            reply_id,
        )
        .map_err(super::replies::map_reply_store_error)?;
    super::replies::apply_created_thumbnail(&e, org, message.id, reply_target.as_ref()).await?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "message",
        "internal_conversation",
        conversation_id.to_string(),
    )?;
    let names = HashMap::from([(ident.actor_id(), name)]);
    let payload = message_value_with_replies(
        &e,
        org,
        &message,
        &names,
        super::reactions::caller_can_write(&e, &ident),
    )?;
    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/read", tag="internal-chat", operation_id="internal_conversations_read", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body=BodyInternalRead, responses((status=200, description="Personal read marker stored (an empty body marks the whole conversation)", body=Value), (status=400, description="Malformed message id", body=crate::error::ErrorResponse), (status=404, description="Conversation or message outside the org or of another actor", body=crate::error::ErrorResponse)))]
pub async fn read(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalPath>,
    body: Option<Json<BodyInternalRead>>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    e.store
        .internal_chat()
        .conversation_for(org, conversation_id, &ident.actor_id())?;
    let last_read_message_id = match body.and_then(|Json(data)| data.last_read_message_id) {
        Some(text) => Some(parse_path_id::<MessageId>(text.trim())?),
        None => None,
    };
    let read = e.store.conversations().mark_read(
        org,
        conversation_id,
        ident.actor_id(),
        last_read_message_id,
    )?;
    Ok(Json(json!({
        "conversation_id": read.conversation_id.to_string(),
        "actor_id": read.actor_id,
        "last_read_message_id": read.last_read_message_id.map(|id| id.to_string()),
        "updated_at": read.updated_at,
    })))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants", tag="internal-chat", operation_id="internal_conversations_participants_add", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body=BodyInternalParticipants, responses((status=200, description="Participants added; the conversation returns with the full list", body=Value), (status=400, description="Invalid body or participant id", body=crate::error::ErrorResponse), (status=404, description="Conversation outside the org or of another actor", body=crate::error::ErrorResponse)))]
pub async fn add_participants(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalPath>,
    body: Result<Json<BodyInternalParticipants>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let Json(data) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"actor_ids\": [\"user:...\"]}"))?;
    let participants = clean_actor_ids("actor_ids", &data.actor_ids)?;
    remember_own_name(&e, org, &ident)?;
    let conversation = e.store.internal_chat().add_participants(
        org,
        conversation_id,
        &ident.actor_id(),
        &participants,
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "add_participant",
        "internal_conversation",
        conversation_id.to_string(),
    )?;
    let names = display_names(&e, org, &participant_actor_ids(&conversation))?;
    Ok(Json(conversation_json(&conversation, &names)))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/leave", tag="internal-chat", operation_id="internal_conversations_leave", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), responses((status=200, description="The actor left the conversation", body=Value), (status=404, description="Conversation outside the org or of another actor", body=crate::error::ErrorResponse)))]
pub async fn leave(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let actor_id = ident.actor_id();
    e.store
        .internal_chat()
        .leave(org, conversation_id, &actor_id)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "leave",
        "internal_conversation",
        conversation_id.to_string(),
    )?;
    Ok(Json(json!({
        "conversation_id": conversation_id.to_string(),
        "actor_id": actor_id,
        "left": true,
    })))
}

#[utoipa::path(delete, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants/{actor_id}", tag="internal-chat", operation_id="internal_conversations_participant_remove", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("actor_id"=String, Path)), responses((status=200, description="Participant removed by the creator of the group or by a manager", body=Value), (status=403, description="The actor neither created the group nor is a manager", body=crate::error::ErrorResponse), (status=404, description="Conversation or participant not found for the actor", body=crate::error::ErrorResponse), (status=409, description="A direct conversation does not remove a participant", body=crate::error::ErrorResponse)))]
pub async fn remove_participant(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InternalParticipantPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let target = c.actor_id.trim();
    if target.is_empty() {
        return Err(ApiError::validation(
            "actor_id",
            "provide the participant to remove",
        ));
    }
    let outcome = e.store.internal_chat().remove_participant(
        org,
        conversation_id,
        &ident.actor_id(),
        is_manager(&ident),
        target,
    )?;
    match outcome {
        ParticipantRemoval::Removed => {
            super::audit::register(
                &e,
                &ident,
                Some(org),
                "remove_participant",
                "internal_conversation",
                conversation_id.to_string(),
            )?;
            remember_own_name(&e, org, &ident)?;
            let conversation = e.store.internal_chat().get(org, conversation_id)?;
            let names = display_names(&e, org, &participant_actor_ids(&conversation))?;
            Ok(Json(conversation_json(&conversation, &names)))
        }
        ParticipantRemoval::DirectConversation => Err(ApiError::new(
            StatusCode::CONFLICT,
            "direct_conversation",
            "a direct conversation does not remove a participant: leave it instead",
        )),
        ParticipantRemoval::Forbidden => Err(ApiError::forbidden(
            "only the creator of the group or a manager removes a participant",
        )),
        ParticipantRemoval::Missing => Err(ApiError::not_found(
            "conversation",
            &conversation_id.to_string(),
        )),
    }
}
