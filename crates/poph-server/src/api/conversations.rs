use super::internal_chat::{display_names, remember_own_name, resolved_stored_name};
use super::members::{ActorVisibility, Authority, visibility_of};
use super::orgs::OrgPath;
use super::{ListJson, PageQuery, next_cursor};
use crate::{
    auth::Identity,
    avatar_sync::AvatarRequest,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{
    Json,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use poph_store::{
    AttachmentRecord, AvatarKey, AvatarVersions, ConversationAssignment, ConversationLastMessage,
    ConversationStatus, Direction, FilterConversations, HumanMessage, HumanMessageOutcome,
    LineFilter, MemberLineAccess, NewHumanMessage, OrderConversations, Origin, Page, Role,
    StoreError,
};
use poph_types::{
    AgentId, AttachmentId, ConversationId, DepartmentId, DomainError, IntegrationId, MessageId,
    OrgId, Secret,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use utoipa::ToSchema;

const LIMIT_HUMAN_TEXT_BYTES: usize = 16 * 1024;
const LIMIT_CLIENT_MESSAGE_ID: usize = 128;
const LIMIT_AUTHOR_NAME: usize = 100;
const LIMIT_ATTACHMENT_IDS: usize = 10;
const LIMIT_SEARCH_TEXT: usize = 200;
const LIMIT_PREVIEW_CHARS: usize = 160;

#[derive(Deserialize)]
pub struct ConversationPath {
    org_id: String,
    conversation_id: String,
}

#[derive(Default)]
struct Complements {
    agents: HashMap<AgentId, String>,
    agent_summaries: HashMap<AgentId, poph_store::AgentSummary>,
    no_assistant_anchor: Option<AgentId>,
    room: HashMap<ConversationId, String>,
    assignments: HashMap<ConversationId, ConversationAssignment>,
    last_messages: HashMap<ConversationId, ConversationLastMessage>,
    channel_owners: HashMap<ConversationId, String>,
    reads: HashMap<ConversationId, poph_store::ConversationReadState>,
    avatars: HashMap<ConversationId, AvatarVersions>,
    actor_names: HashMap<String, String>,
}

fn push_avatar_key(keys: &mut Vec<AvatarKey>, key: AvatarKey) {
    if !keys.iter().any(|existing| existing == &key) {
        keys.push(key);
    }
}

fn load_avatar_complements(
    e: &ServerState,
    org: OrgId,
    conversations: &[poph_store::Conversation],
) -> Result<HashMap<ConversationId, AvatarVersions>, ApiError> {
    let eligible: Vec<&poph_store::Conversation> = conversations
        .iter()
        .filter(|conversation| {
            conversation.channel == "whatsapp"
                && conversation.integration_id.is_some()
                && conversation
                    .external_peer
                    .as_deref()
                    .is_some_and(|peer| !peer.trim().is_empty())
        })
        .collect();
    if eligible.is_empty() {
        return Ok(HashMap::new());
    }
    let versions = e.store.avatars().versions_for(org, conversations)?;
    let now = e.store.now();
    let mut integrations: Vec<IntegrationId> = eligible
        .iter()
        .filter_map(|conversation| conversation.integration_id)
        .collect();
    integrations.sort();
    integrations.dedup();
    let mut known: HashMap<IntegrationId, Option<String>> = HashMap::new();
    for integration in integrations {
        let Some(channel) = e.store.channel_integration(org, integration)? else {
            continue;
        };
        if channel.kind != "whatsapp" {
            continue;
        }
        let Ok(admin) = e.store.get_integration(org, channel.agent_id, integration) else {
            continue;
        };
        let phone = admin
            .configuration
            .get("phone")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        known.insert(integration, phone);
    }
    let mut candidate_keys: Vec<AvatarKey> = Vec::new();
    for conversation in &eligible {
        let Some(integration) = conversation.integration_id else {
            continue;
        };
        let Some(phone) = known.get(&integration) else {
            continue;
        };
        if let Some(peer) = conversation.external_peer.as_deref() {
            push_avatar_key(
                &mut candidate_keys,
                AvatarKey::contact(integration, peer.to_owned()),
            );
        }
        if let Some(phone) = phone {
            push_avatar_key(
                &mut candidate_keys,
                AvatarKey::account(integration, phone.clone()),
            );
        }
    }
    if !candidate_keys.is_empty() {
        let due = e
            .store
            .avatars()
            .keys_needing_refresh(org, &candidate_keys, now)?;
        if !due.is_empty() {
            let requests: Vec<AvatarRequest> = due
                .into_iter()
                .map(|key| AvatarRequest::new(org, key.integration_id, key.kind, key.identity_key))
                .collect();
            e.avatar_sync.request_many(requests);
        }
    }
    let mut served_keys: Vec<AvatarKey> = Vec::new();
    for conversation in &eligible {
        let Some(integration) = conversation.integration_id else {
            continue;
        };
        let Some(phone) = known.get(&integration) else {
            continue;
        };
        let Some(versions) = versions.get(&conversation.id) else {
            continue;
        };
        if versions.contact.is_some()
            && let Some(peer) = conversation.external_peer.as_deref()
        {
            push_avatar_key(
                &mut served_keys,
                AvatarKey::contact(integration, peer.to_owned()),
            );
        }
        if versions.account.is_some()
            && let Some(phone) = phone
        {
            push_avatar_key(
                &mut served_keys,
                AvatarKey::account(integration, phone.clone()),
            );
        }
    }
    if !served_keys.is_empty() {
        e.store
            .avatars()
            .touch_requested_many(org, &served_keys, now)?;
    }
    let valid: HashMap<ConversationId, AvatarVersions> = versions
        .into_iter()
        .filter(|(id, _)| {
            eligible.iter().any(|conversation| {
                conversation.id == *id
                    && conversation
                        .integration_id
                        .is_some_and(|integration| known.contains_key(&integration))
            })
        })
        .collect();
    Ok(valid)
}

fn complements_of(
    e: &ServerState,
    org: OrgId,
    actor: &str,
    conversations: &[poph_store::Conversation],
) -> Result<Complements, ApiError> {
    let mut agent_ids: Vec<AgentId> = conversations.iter().map(|c| c.agent_id).collect();
    agent_ids.sort();
    agent_ids.dedup();
    let no_assistant_anchor = e.store.agents().no_assistant_anchor(org)?;
    let agent_summaries = e.store.agents().summaries(org, &agent_ids)?;
    let agents: HashMap<AgentId, String> = agent_summaries
        .values()
        .map(|summary| (summary.id, summary.name.clone()))
        .collect();
    let ids: Vec<ConversationId> = conversations.iter().map(|c| c.id).collect();
    let (assignments, last_messages, channel_owners) = e
        .store
        .conversations()
        .assignments_and_last_messages(org, &ids)?;
    let reads = e
        .store
        .conversations()
        .read_states(org, actor.to_owned(), &ids)?;
    let room = if e.store.matrix().state(org)?.linked {
        e.store.matrix().rooms_ready(org, &ids)?
    } else {
        HashMap::new()
    };
    let avatars = load_avatar_complements(e, org, conversations)?;
    let preview_author_ids: Vec<String> = last_messages
        .values()
        .filter_map(|message| message.author_id.clone())
        .collect();
    let actor_names = display_names(e, org, &preview_author_ids)?;
    Ok(Complements {
        agents,
        agent_summaries,
        no_assistant_anchor,
        room,
        assignments,
        last_messages,
        channel_owners,
        reads,
        avatars,
        actor_names,
    })
}

fn assigned_to(
    e: &ServerState,
    org: OrgId,
    conversation: &poph_store::Conversation,
    actor: &str,
) -> Result<bool, ApiError> {
    let assignments = e
        .store
        .conversations()
        .assignments(org, std::slice::from_ref(&conversation.id))?;
    Ok(assignments
        .get(&conversation.id)
        .and_then(|assignment| assignment.assignee_id.as_deref())
        == Some(actor))
}

pub(super) fn require_visible(
    e: &ServerState,
    org: OrgId,
    visibility: &ActorVisibility,
    conversation: &poph_store::Conversation,
) -> Result<(), ApiError> {
    if let Some(owner) = conversation.personal_owner_id.as_deref() {
        if visibility.person.as_deref() != Some(owner) {
            return Err(ApiError::not_found(
                "conversation",
                &conversation.id.to_string(),
            ));
        }
        return Ok(());
    }
    if visibility.authority != Authority::Operator {
        return Ok(());
    }
    if conversation.integration_id.is_some() {
        match e.store.conversations().member_line_access(
            org,
            conversation.id,
            visibility.actor_id.clone(),
        )? {
            MemberLineAccess::Owner => return Ok(()),
            MemberLineAccess::OtherOwner => {
                if assigned_to(e, org, conversation, &visibility.actor_id)? {
                    return Ok(());
                }
                return Err(ApiError::not_found(
                    "conversation",
                    &conversation.id.to_string(),
                ));
            }
            MemberLineAccess::NotMemberLine => {}
        }
    }
    if visibility.sees_department(conversation.target_department) {
        return Ok(());
    }
    if assigned_to(e, org, conversation, &visibility.actor_id)? {
        return Ok(());
    }
    Err(ApiError::not_found(
        "conversation",
        &conversation.id.to_string(),
    ))
}

fn strip_links(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut plain = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let start = if chars[index] == '!' && chars.get(index + 1) == Some(&'[') {
            index + 1
        } else if chars[index] == '[' {
            index
        } else {
            plain.push(chars[index]);
            index += 1;
            continue;
        };
        let mut depth = 0;
        let mut close = None;
        for (position, character) in chars.iter().enumerate().skip(start) {
            if *character == '[' {
                depth += 1;
            } else if *character == ']' {
                depth -= 1;
                if depth == 0 {
                    close = Some(position);
                    break;
                }
            }
        }
        let Some(close) = close else {
            plain.push(chars[index]);
            index += 1;
            continue;
        };
        if chars.get(close + 1) != Some(&'(') {
            plain.push(chars[index]);
            index += 1;
            continue;
        }
        let mut depth = 0;
        let mut end = None;
        for (position, character) in chars.iter().enumerate().skip(close + 1) {
            if *character == '(' {
                depth += 1;
            } else if *character == ')' {
                depth -= 1;
                if depth == 0 {
                    end = Some(position);
                    break;
                }
            }
        }
        let Some(end) = end else {
            plain.push(chars[index]);
            index += 1;
            continue;
        };
        for character in &chars[start + 1..close] {
            plain.push(*character);
        }
        index = end + 1;
    }
    plain
}

fn strip_line_prefix(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") {
        return None;
    }
    let mut rest = trimmed.trim_start_matches('#').trim_start();
    if let Some(after) = rest.strip_prefix('>') {
        rest = after.trim_start();
    }
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        rest = after.trim_start();
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            let after_number = &rest[digits..];
            if let Some(after) = after_number
                .strip_prefix(". ")
                .or_else(|| after_number.strip_prefix(") "))
            {
                rest = after.trim_start();
            }
        }
    }
    Some(rest)
}

pub(crate) fn preview_text(text: &str) -> String {
    let plain = strip_links(text);
    let mut lines = Vec::new();
    for line in plain.lines() {
        if let Some(prefix) = strip_line_prefix(line) {
            lines.push(prefix);
        }
    }
    let joined = lines.join(" ");
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    let characters: Vec<char> = collapsed.chars().collect();
    let mut without_marks = String::with_capacity(collapsed.len());
    for (index, character) in characters.iter().enumerate() {
        match character {
            '*' | '`' | '~' => {}
            '_' => {
                let previous_alphanumeric = index > 0 && characters[index - 1].is_alphanumeric();
                let next_alphanumeric = characters
                    .get(index + 1)
                    .is_some_and(|next| next.is_alphanumeric());
                if previous_alphanumeric && next_alphanumeric {
                    without_marks.push('_');
                }
            }
            other => without_marks.push(*other),
        }
    }
    without_marks
        .chars()
        .take(LIMIT_PREVIEW_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

fn preview_origin(message: &ConversationLastMessage) -> &'static str {
    if message.role == Role::System {
        return "system";
    }
    if message.direction == Direction::Inbound {
        return "client";
    }
    match message.origin {
        Origin::Agent => "agent",
        Origin::Human => "human",
        Origin::Device => "device",
    }
}

fn last_message_json(
    message: &ConversationLastMessage,
    agent_name: Option<&String>,
    actor_names: &HashMap<String, String>,
) -> Value {
    let origin = preview_origin(message);
    let resolved = resolved_stored_name(
        message.author_name.as_deref(),
        message.author_id.as_deref(),
        actor_names,
    );
    let author_name = match origin {
        "agent" => resolved.or_else(|| agent_name.cloned()),
        "human" => resolved,
        _ => None,
    };
    let media = message.media.as_ref().map(|media| {
        json!({
            "kind": media.kind,
            "duration_ms": media.duration_ms,
            "name": media.name,
            "transcription": media.transcription,
        })
    });
    json!({
        "text": preview_text(&message.text),
        "at": message.created_at,
        "origin": origin,
        "author_name": author_name,
        "media": media,
    })
}

fn conversation_json(c: &poph_store::Conversation, complements: &Complements) -> Value {
    let assignment = complements.assignments.get(&c.id);
    let assignee_id = assignment.and_then(|assignment| assignment.assignee_id.clone());
    let assigned_at = assignment.and_then(|assignment| assignment.assigned_at);
    let read = complements.reads.get(&c.id).copied().unwrap_or_default();
    let has_assistant = complements.no_assistant_anchor != Some(c.agent_id);
    let agent_name = has_assistant
        .then(|| complements.agents.get(&c.agent_id))
        .flatten();
    let last_message = complements
        .last_messages
        .get(&c.id)
        .map(|message| last_message_json(message, agent_name, &complements.actor_names));
    let agent_summary = has_assistant
        .then(|| complements.agent_summaries.get(&c.agent_id))
        .flatten();
    let avatar_versions = complements.avatars.get(&c.id);
    let avatar_version = avatar_versions.and_then(|versions| versions.contact.as_deref());
    let account_avatar_version = avatar_versions.and_then(|versions| versions.account.as_deref());
    json!({"id":c.id.to_string(), "org_id":c.org_id.to_string(), "agent_id": has_assistant.then(|| c.agent_id.to_string()),
      "integration_id":c.integration_id.map(|x| x.to_string()),
      "channel_owner_actor_id": complements.channel_owners.get(&c.id),
      "channel":c.channel, "external_peer":c.external_peer,
      "status":c.status.as_text(), "target_department_id":c.target_department.map(|x| x.to_string()),
      "summary":c.summary, "version":c.version, "created_at":c.created_at, "updated_at":c.updated_at,
      "last_message_at":c.last_message_at,
      "personal": c.personal_owner_id.is_some(),
      "last_message": last_message,
      "unread": read.unread,
      "last_read_message_id": read.last_read_message_id.map(|id| id.to_string()),
      "client_name": c.customer_name.as_deref().filter(|name| !name.trim().is_empty()),
      "agent_name": agent_name,
      "agent_avatar_version": agent_summary.and_then(|summary| summary.avatar_version.as_deref()),
      "agent_avatar_border_color": agent_summary.and_then(|summary| summary.avatar_border_color.as_deref()),
      "assignee_id": assignee_id,
      "assigned_at": assigned_at,
      "matrix_room_id": complements.room.get(&c.id),
      "avatar_version": avatar_version,
      "account_avatar_version": account_avatar_version})
}

pub(super) fn attachment_json(a: &AttachmentRecord, url: Option<String>) -> Value {
    json!({
        "id": a.id.to_string(),
        "name": a.name,
        "mime": a.mime,
        "size_bytes": a.size_bytes,
        "url": url,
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

fn message_attachments(
    e: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    message: &poph_store::Message,
    media: Option<&Secret>,
) -> Result<Vec<Value>, ApiError> {
    let ids = serde_json::from_str::<Vec<String>>(&message.attachments_json).unwrap_or_default();
    let mut items = Vec::with_capacity(ids.len());
    for text in ids {
        let Ok(id) = text.parse::<AttachmentId>() else {
            continue;
        };
        let Some(record) = e
            .store
            .messages()
            .attachment_of_conversation(org, conversation, id)?
        else {
            continue;
        };
        let url = media.map(|key| super::attachments::signed_path(key, org, conversation, id));
        items.push(attachment_json(&record, url));
    }
    Ok(items)
}

fn message_json(
    m: &poph_store::Message,
    author_id: Option<&String>,
    author_name: Option<String>,
    attachments: &[Value],
) -> Value {
    json!({"id":m.id.to_string(),"org_id":m.org_id.to_string(),"conversation_id":m.conversation_id.to_string(),"direction":m.direction.as_text(),"role":m.role.as_text(),"origin":m.origin.as_text(),"author_id":author_id,"author_name":author_name,"text":m.text,"attachments":attachments,"turn_id":m.turn_id.map(|v|v.to_string()),"created_at":m.created_at})
}

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
#[schema(as = ConversationCountsJson)]
pub struct ConversationCountsJson {
    pub all: u64,
    pub queue: u64,
    pub mine: u64,
    pub ai: u64,
    pub unread: u64,
    pub closed: u64,
}

impl From<poph_store::InboxCounts> for ConversationCountsJson {
    fn from(counts: poph_store::InboxCounts) -> Self {
        Self {
            all: counts.all,
            queue: counts.queue,
            mine: counts.mine,
            ai: counts.ai,
            unread: counts.unread,
            closed: counts.closed,
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ConversationPage)]
pub struct ConversationPage {
    pub items: Vec<Value>,
    pub next_cursor: Option<String>,
    pub counts: ConversationCountsJson,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DepartmentCountJson)]
pub struct DepartmentCountJson {
    pub department_id: String,
    pub open: u64,
    pub unread: u64,
    pub waiting: u64,
    pub activity: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DepartmentCountsJson)]
pub struct DepartmentCountsJson {
    pub departments: Vec<DepartmentCountJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationQueueJson)]
pub struct OperationQueueJson {
    pub count: u64,
    pub oldest_waiting_at: Option<i64>,
    pub department_id: Option<String>,
    pub department_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationAgentCountJson)]
pub struct OperationAgentCountJson {
    pub agent_id: String,
    pub name: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationAiJson)]
pub struct OperationAiJson {
    pub count: u64,
    pub by_agent: Vec<OperationAgentCountJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationTeamJson)]
pub struct OperationTeamJson {
    pub count: u64,
    pub mine: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationChannelJson)]
pub struct OperationChannelJson {
    pub channel: String,
    pub connected: bool,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationChannelsJson)]
pub struct OperationChannelsJson {
    pub connected: u64,
    pub total: u64,
    pub online: bool,
    pub items: Vec<OperationChannelJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OperationSnapshotJson)]
pub struct OperationSnapshotJson {
    pub queue: OperationQueueJson,
    pub ai: OperationAiJson,
    pub team: OperationTeamJson,
    pub channels: OperationChannelsJson,
    pub generated_at: i64,
}

impl From<poph_store::OperationSnapshot> for OperationSnapshotJson {
    fn from(snapshot: poph_store::OperationSnapshot) -> Self {
        Self {
            queue: OperationQueueJson {
                count: snapshot.queue.count,
                oldest_waiting_at: snapshot.queue.oldest_waiting_at,
                department_id: snapshot.queue.department_id.map(|id| id.to_string()),
                department_name: snapshot.queue.department_name,
            },
            ai: OperationAiJson {
                count: snapshot.ai.count,
                by_agent: snapshot
                    .ai
                    .by_agent
                    .into_iter()
                    .map(|agent| OperationAgentCountJson {
                        agent_id: agent.agent_id.to_string(),
                        name: agent.name,
                        count: agent.count,
                    })
                    .collect(),
            },
            team: OperationTeamJson {
                count: snapshot.team.count,
                mine: snapshot.team.mine,
            },
            channels: OperationChannelsJson {
                connected: snapshot.channels.connected,
                total: snapshot.channels.total,
                online: snapshot.channels.online,
                items: snapshot
                    .channels
                    .items
                    .into_iter()
                    .map(|item| OperationChannelJson {
                        channel: item.channel,
                        connected: item.connected,
                        online: item.online,
                    })
                    .collect(),
            },
            generated_at: snapshot.generated_at,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct ConversationsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    external_peer: Option<String>,
    status: Option<String>,
    sort: Option<String>,
    last_activity_before: Option<String>,
    assignee: Option<String>,
    unassigned: Option<bool>,
    department: Option<String>,
    channel: Option<String>,
    q: Option<String>,
    unread: Option<bool>,
    queue: Option<bool>,
    line: Option<String>,
    line_owner: Option<String>,
}

fn required_text(value: &Option<String>, field: &str) -> Result<Option<String>, ApiError> {
    match value.as_deref().map(str::trim) {
        None => Ok(None),
        Some("") => Err(ApiError::validation(
            field,
            format!("provide a non-empty `{field}`"),
        )),
        Some(text) => Ok(Some(text.to_owned())),
    }
}

fn query_filter(q: &ConversationsQuery, actor: &str) -> Result<FilterConversations, ApiError> {
    let status = match q.status.as_deref() {
        None => None,
        Some("open") => Some(ConversationStatus::Open),
        Some("transferred") => Some(ConversationStatus::Transferred),
        Some("closed") => Some(ConversationStatus::Closed),
        Some(_) => {
            return Err(ApiError::invalid(
                "invalid status: use open, transferred or closed",
            ));
        }
    };
    let external_peer = match q.external_peer.as_deref() {
        None => None,
        Some(peer) => {
            let clean = peer.trim();
            if clean.is_empty() {
                return Err(ApiError::invalid(
                    "external_peer cannot be empty: provide the customer identifier",
                ));
            }
            Some(clean.to_owned())
        }
    };
    let last_activity_before = match q.last_activity_before.as_deref() {
        None => None,
        Some(text) => Some(text.trim().parse::<i64>().map_err(|_| {
            ApiError::invalid(
                "invalid last_activity_before: provide the instant in milliseconds since 1970",
            )
        })?),
    };
    let unassigned = q.unassigned.unwrap_or(false);
    let assignee = required_text(&q.assignee, "assignee")?
        .map(|text| if text == "me" { actor.to_owned() } else { text });
    if unassigned && assignee.is_some() {
        return Err(ApiError::invalid(
            "assignee and unassigned=true cannot be combined",
        ));
    }
    let department = match required_text(&q.department, "department")? {
        Some(text) => Some(
            text.parse::<DepartmentId>()
                .map_err(|_| ApiError::validation("department", "provide a department id"))?,
        ),
        None => None,
    };
    let channel = required_text(&q.channel, "channel")?;
    let search = match required_text(&q.q, "q")? {
        Some(text) if text.chars().count() > LIMIT_SEARCH_TEXT => {
            return Err(ApiError::validation(
                "q",
                format!("provide at most {LIMIT_SEARCH_TEXT} characters"),
            ));
        }
        Some(text) => Some(text),
        None => None,
    };
    let line_owner = q.line_owner.as_deref().map(str::trim);
    let line = match q.line.as_deref().map(str::trim) {
        None => {
            if line_owner.is_some() {
                return Err(
                    ApiError::invalid("line_owner is only allowed with line=personal")
                        .with_details(json!({
                            "field": "line_owner",
                            "reason": "line_owner is only allowed with line=personal",
                        })),
                );
            }
            LineFilter::All
        }
        Some("company") => {
            if line_owner.is_some() {
                return Err(
                    ApiError::invalid("line_owner is only allowed with line=personal")
                        .with_details(json!({
                            "field": "line_owner",
                            "reason": "line_owner is only allowed with line=personal",
                        })),
                );
            }
            LineFilter::Company
        }
        Some("personal") => match line_owner {
            None => LineFilter::Personal { owner: None },
            Some("me") => LineFilter::Personal {
                owner: Some(actor.to_owned()),
            },
            Some(_) => {
                return Err(ApiError::invalid(
                    "invalid line_owner: use me or do not send line_owner",
                )
                .with_details(json!({
                    "field": "line_owner",
                    "reason": "invalid line_owner: use me or do not send line_owner",
                })));
            }
        },
        Some(_) => {
            return Err(ApiError::invalid(
                "invalid line: use company, personal or do not send line",
            )
            .with_details(json!({
                "field": "line",
                "reason": "invalid line: use company, personal or do not send line",
            })));
        }
    };
    Ok(FilterConversations {
        status,
        external_peer,
        last_activity_before,
        assignee,
        unassigned,
        department,
        channel,
        search,
        unread_by: q.unread.unwrap_or(false).then(|| actor.to_owned()),
        queue: q.queue.unwrap_or(false),
        visibility: None,
        viewer: None,
        person: None,
        line,
    })
}

fn counts_filter(q: &ConversationsQuery, filter: &FilterConversations) -> FilterConversations {
    let mut counted = filter.clone();
    counted.status = None;
    counted.external_peer = None;
    counted.last_activity_before = None;
    counted.unassigned = false;
    counted.queue = false;
    counted.unread_by = None;
    if q.assignee.as_deref().map(str::trim) == Some("me") {
        counted.assignee = None;
    }
    counted
}

fn query_order(q: &ConversationsQuery) -> Result<OrderConversations, ApiError> {
    match q.sort.as_deref() {
        None => Ok(OrderConversations::Id),
        Some("recent") => Ok(OrderConversations::Recent),
        Some(_) => Err(ApiError::invalid(
            "invalid sort: use recent or do not send sort",
        )),
    }
}

enum PageCursor {
    Id(Page),
    Recent(Option<String>),
}

fn decode_recent_cursor(raw: &str) -> Result<Option<(i64, String)>, ApiError> {
    if raw.is_empty() {
        return Ok(None);
    }
    let invalid = || {
        ApiError::invalid("invalid cursor: use the `next_cursor` of the previous response")
            .with_details(json!({ "field": "cursor", "value": raw }))
    };
    let bytes = URL_SAFE_NO_PAD.decode(raw).map_err(|_| invalid())?;
    let text = String::from_utf8(bytes).map_err(|_| invalid())?;
    let (activity, id) = text.split_once(':').ok_or_else(invalid)?;
    let activity_at = activity.parse::<i64>().map_err(|_| invalid())?;
    let id = id.parse::<ConversationId>().map_err(|_| invalid())?;
    Ok(Some((activity_at, id.to_string())))
}

fn encode_recent_cursor(activity_at: i64, id: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{activity_at}:{id}"))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations", tag="conversations", operation_id="conversations_list", security(("bearer"=[])), params(("org_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query, description = "`next_cursor` of the previous page: last id without `sort`, or the opaque cursor of `sort=recent`"), ("external_peer"=Option<String>, Query), ("status"=Option<String>, Query), ("sort"=Option<String>, Query, description = "`recent` orders by last activity, newest first, with cursor pagination"), ("last_activity_before"=Option<i64>, Query), ("assignee"=Option<String>, Query), ("unassigned"=Option<bool>, Query), ("department"=Option<String>, Query), ("channel"=Option<String>, Query), ("q"=Option<String>, Query), ("unread"=Option<bool>, Query), ("queue"=Option<bool>, Query), ("line"=Option<String>, Query, description = "`company` lists company conversations, `personal` lists personal conversations; absent lists both"), ("line_owner"=Option<String>, Query, description = "`me` with `line=personal` lists only personal conversations owned by the caller")), responses((status=200, description="Conversations", body=ConversationPage), (status=400, description="Invalid parameter", body=crate::error::ErrorResponse)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<ConversationsQuery>,
) -> Result<Json<ConversationPage>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    let mut filter = query_filter(&q, &ident.actor_id())?;
    filter.visibility = visibility.restriction();
    filter.viewer = Some(ident.actor_id());
    filter.person = visibility.person.clone();
    let counted = counts_filter(&q, &filter);
    let order = query_order(&q)?;
    let (conversations, counts, page_cursor) = match order {
        OrderConversations::Id => {
            let p = PageQuery {
                limit: q.limit,
                cursor: q.cursor.clone(),
            }
            .page()?;
            let (conversations, counts) = e.store.conversations().list_filter_with_counts(
                org,
                &filter,
                p,
                &counted,
                &ident.actor_id(),
            )?;
            (conversations, counts, PageCursor::Id(p))
        }
        OrderConversations::Recent => {
            let limit = q.limit.unwrap_or(50);
            if !(1..=200).contains(&limit) {
                return Err(ApiError::invalid("limit must be between 1 and 200"));
            }
            let after = match q.cursor.as_deref() {
                Some(raw) => decode_recent_cursor(raw)?,
                None => None,
            };
            let (conversations, has_more, counts) =
                e.store.conversations().list_recents_with_counts(
                    org,
                    &filter,
                    after,
                    limit,
                    &counted,
                    &ident.actor_id(),
                )?;
            let cursor = if has_more {
                conversations.last().map(|last| {
                    encode_recent_cursor(
                        last.last_message_at.unwrap_or(last.created_at),
                        &last.id.to_string(),
                    )
                })
            } else {
                None
            };
            (conversations, counts, PageCursor::Recent(cursor))
        }
    };
    let complements = complements_of(&e, org, &ident.actor_id(), &conversations)?;
    let items: Vec<_> = conversations
        .iter()
        .map(|c| conversation_json(c, &complements))
        .collect();
    let next_cursor = match page_cursor {
        PageCursor::Id(p) => next_cursor(&items, p.limit, |v| {
            v["id"].as_str().unwrap_or_default().to_owned()
        }),
        PageCursor::Recent(cursor) => cursor,
    };
    Ok(Json(ConversationPage {
        items,
        next_cursor,
        counts: counts.into(),
    }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/department-counts", tag="conversations", operation_id="conversations_department_counts", security(("bearer"=[])), params(("org_id"=String, Path)), responses((status=200, description="Department counters", body=DepartmentCountsJson)))]
pub async fn department_counts(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
) -> Result<Json<DepartmentCountsJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    let restriction = visibility.restriction();
    let departments = e.store.conversations().department_counts(
        org,
        &ident.actor_id(),
        visibility.person.as_deref(),
        restriction.as_ref(),
    )?;
    let departments = departments
        .into_iter()
        .map(|count| DepartmentCountJson {
            department_id: count.department_id.to_string(),
            open: count.open,
            unread: count.unread,
            waiting: count.waiting,
            activity: count.activity,
        })
        .collect();
    Ok(Json(DepartmentCountsJson { departments }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/operation", tag="conversations", operation_id="conversations_operation", security(("bearer"=[])), params(("org_id"=String, Path)), responses((status=200, description="Operation snapshot: queue, AI, team and channels", body=OperationSnapshotJson), (status=404, description="Organization not found", body=crate::error::ErrorResponse)))]
pub async fn operation(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
) -> Result<Json<OperationSnapshotJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    e.store.orgs().get(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    let snapshot = e.store.conversations().operation(
        org,
        &ident.actor_id(),
        visibility.person.as_deref(),
        visibility.restriction().as_ref(),
    )?;
    Ok(Json(snapshot.into()))
}
#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}", tag="conversations", operation_id="conversations_show", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), responses((status=200, description="Conversation", body=Value)))]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}
#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages", tag="conversations", operation_id="conversations_messages_list", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Messages", body=ListJson<Value>)))]
pub async fn messages(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let p = q.page()?;
    let messages = e.store.messages().list(org, id, p)?;
    let ids: Vec<MessageId> = messages.iter().map(|message| message.id).collect();
    let authors = e.store.messages().authors(org, id, &ids)?;
    let author_ids: Vec<String> = authors
        .values()
        .filter_map(|author| author.clone())
        .collect();
    let actor_names = display_names(&e, org, &author_ids)?;
    let reactions = e.store.reactions().reactions_for(org, id, &ids)?;
    let caller_write = super::reactions::caller_can_write(&e, &ident);
    let reply_fields =
        super::replies::conversation_fields(&e, org, &conversation, &messages, caller_write)
            .await?;
    let media = e.media_signing_key.as_deref();
    let mut items = Vec::with_capacity(messages.len());
    for message in &messages {
        let attachments = message_attachments(&e, org, id, message, media)?;
        let author_id = authors.get(&message.id).and_then(|author| author.as_ref());
        let author_name = resolved_stored_name(
            message.author_name.as_deref(),
            author_id.map(String::as_str),
            &actor_names,
        );
        let mut value = message_json(message, author_id, author_name, &attachments);
        match reactions.get(&message.id) {
            Some(current) => {
                value["reactions"] =
                    serde_json::to_value(super::reactions::groups_json(&current.reactions))
                        .unwrap_or(Value::Array(Vec::new()));
                value["reactions_revision"] = json!(current.reactions_revision);
                value["can_react"] = json!(super::reactions::can_react_for(
                    current.can_react,
                    &conversation,
                    caller_write,
                ));
            }
            None => {
                value["reactions"] = json!([]);
                value["reactions_revision"] = json!(0);
                value["can_react"] = json!(false);
            }
        }
        super::replies::attach_reply_fields(&mut value, reply_fields.get(&message.id));
        items.push(value);
    }
    let next_cursor = next_cursor(&items, p.limit, |v| {
        v["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}
#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/turns", tag="conversations", operation_id="conversations_turns_list", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Turns", body=ListJson<Value>)))]
pub async fn turns(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let p = q.page()?;
    let items: Vec<_> = e
        .store
        .turns()
        .list(org, id, p)?
        .iter()
        .map(|t| {
            let (names, call) = super::tool_parts(&t.tools_json);
            json!({
                "id": t.id.to_string(),
                "org_id": t.org_id.to_string(),
                "conversation_id": t.conversation_id.to_string(),
                "state": t.state.as_text(),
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
            })
        })
        .collect();
    let next_cursor = next_cursor(&items, p.limit, |v| {
        v["id"].as_str().unwrap_or_default().to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reopen", tag="conversations", operation_id="conversations_reopen", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("If-Match"=String, Header)), responses((status=200, description="Conversation reopened", body=Value), (status=404, description="Conversation not found in the org", body=crate::error::ErrorResponse), (status=409, description="Conversation of a channel that does not reopen (`conversation_closed`) or a conversation without an assistant reopened to the AI (`conversation_without_assistant`)", body=crate::error::ErrorResponse), (status=412, description="Outdated version", body=crate::error::ErrorResponse)))]
pub async fn reopen(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let current = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &current)?;
    let version = super::if_match_version(&headers, "conversation")?;
    let conversation =
        e.store
            .conversations()
            .reopen_audited(org, id, version, ident.actor_id())?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/close", tag="conversations", operation_id="conversations_close", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("If-Match"=String, Header)), responses((status=200, description="Conversation closed", body=Value), (status=404, description="Conversation not found in the org", body=crate::error::ErrorResponse), (status=409, description="Conversation already closed", body=crate::error::ErrorResponse), (status=412, description="Outdated version", body=crate::error::ErrorResponse), (status=428, description="Faltou If-Match", body=crate::error::ErrorResponse)))]
pub async fn close(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let current = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &current)?;
    let version = super::if_match_version(&headers, "conversation")?;
    let conversation = e
        .store
        .conversations()
        .close_audited(org, id, version, ident.actor_id())?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = TransferBody)]
pub struct BodyTransfer {
    department_id: Option<String>,
    reason: Option<String>,
    #[schema(ignore = true)]
    #[serde(default, alias = "version")]
    expected_version: Option<u64>,
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/transfer", tag="conversations", operation_id="conversations_transfer", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body = BodyTransfer, responses((status=200, description="Conversation transferred to the department", body=Value), (status=400, description="Invalid body, empty reason or malformed department", body=crate::error::ErrorResponse), (status=404, description="Conversation or department outside the org", body=crate::error::ErrorResponse), (status=409, description="Conversation closed (`conversation_closed`): it does not transfer; nothing changes", body=crate::error::ErrorResponse)))]
pub async fn transfer(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    headers: axum::http::HeaderMap,
    body: Result<Json<BodyTransfer>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let current = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    if visibility.authority == Authority::Viewer {
        return Err(ApiError::forbidden("a viewer only reads"));
    }
    let member_line = match current.integration_id {
        Some(_)
            if current.personal_owner_id.is_none()
                && visibility.authority == Authority::Operator =>
        {
            e.store.conversations().member_line_access(
                org,
                current.id,
                visibility.actor_id.clone(),
            )?
        }
        _ => MemberLineAccess::NotMemberLine,
    };
    if current.personal_owner_id.is_some()
        || visibility.authority != Authority::Operator
        || !matches!(member_line, MemberLineAccess::NotMemberLine)
    {
        require_visible(&e, org, &visibility, &current)?;
    }
    let Json(data) = body.map_err(|_| {
        ApiError::invalid("invalid JSON body: use {\"department_id\": ..., \"reason\": ...}")
    })?;
    let reason = data
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .ok_or_else(|| ApiError::validation("reason", "provide the transfer reason"))?
        .to_owned();
    let department = match data
        .department_id
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(text) => Some(
            text.parse::<DepartmentId>()
                .map_err(|_| ApiError::validation("department_id", "provide a department id"))?,
        ),
        None => None,
    };
    let header_version = match headers.get(axum::http::header::IF_MATCH) {
        Some(_) => Some(super::if_match_version(&headers, "conversation")?),
        None => None,
    };
    let expected_version = match (data.expected_version, header_version) {
        (Some(body), Some(header)) if body != header => {
            return Err(ApiError::validation(
                "expected_version",
                "the body expected_version and the If-Match header differ",
            ));
        }
        (Some(body), _) => Some(body),
        (None, Some(header)) => Some(header),
        (None, None) => None,
    };
    let detail = json!({
        "reason": reason,
        "actor": "administrador",
        "department_id": department.map(|destination| destination.to_string()),
    })
    .to_string();
    let transferred = match expected_version {
        Some(expected) => e.store.conversations().transfer_audited_versioned(
            org,
            id,
            department,
            Some(ident.actor_id()),
            detail,
            expected,
        ),
        None => e.store.conversations().transfer_audited(
            org,
            id,
            department,
            Some(ident.actor_id()),
            detail,
        ),
    };
    let conversation = match transferred {
        Ok(conversation) => conversation,
        Err(StoreError::Domain(DomainError::VersionConflict {
            expected, current, ..
        })) => {
            let existing = e.store.conversations().get(org, id)?;
            let complements =
                complements_of(&e, org, &ident.actor_id(), std::slice::from_ref(&existing))?;
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "conversation_changed",
                "the conversation changed since the read",
            )
            .with_details(json!({
                "expected_version": expected,
                "current_version": current,
                "existing": conversation_json(&existing, &complements),
            })));
        }
        Err(error) => return Err(error.into()),
    };
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = HumanMessageBody)]
pub struct BodyHumanMessage {
    #[schema(min_length = 1, max_length = 16384)]
    text: String,
    #[serde(default)]
    attachment_ids: Vec<String>,
    #[schema(min_length = 1, max_length = 128)]
    client_message_id: String,
    #[schema(max_length = 100)]
    author_name: Option<String>,
    #[doc = " Message id of the same conversation that this message replies to."]
    #[schema(max_length = 64)]
    reply_to_message_id: Option<String>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = ConversationReadBody)]
pub struct BodyConversationRead {
    #[serde(default, alias = "message_id")]
    last_read_message_id: Option<String>,
}

fn cleaned_name_candidate(raw: &str) -> Option<String> {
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

pub(crate) fn display_name(
    e: &ServerState,
    org: OrgId,
    identity: &Identity,
) -> Result<String, ApiError> {
    if let Identity::External {
        name: Some(name), ..
    } = identity
        && let Some(clean) = cleaned_name_candidate(name)
    {
        return Ok(clean);
    }
    let actor_id = identity.actor_id();
    let names = e
        .store
        .actor_profiles()
        .names_for(org, std::slice::from_ref(&actor_id))?;
    if let Some(clean) = names
        .get(&actor_id)
        .and_then(|name| cleaned_name_candidate(name))
    {
        return Ok(clean);
    }
    let raw = match identity {
        Identity::Token { label, .. } => label.as_str(),
        Identity::External { subject, .. } => subject.as_str(),
    };
    Ok(clean_display_name(raw))
}

fn clean_display_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|character| !character.is_control())
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return crate::matrix_response::DEFAULT_ATTENDANT_NAME.to_owned();
    }
    trimmed.chars().take(LIMIT_AUTHOR_NAME).collect()
}

pub(super) async fn human_json(
    e: &ServerState,
    org: OrgId,
    human: &HumanMessage,
    repeated: bool,
    caller_write: bool,
) -> Result<Value, ApiError> {
    let conversation = e
        .store
        .conversations()
        .get(org, human.message.conversation_id)?;
    let complements = complements_of(
        e,
        org,
        &human.author_id,
        std::slice::from_ref(&conversation),
    )?;
    let attachments = message_attachments(
        e,
        org,
        human.message.conversation_id,
        &human.message,
        e.media_signing_key.as_deref(),
    )?;
    let actor_names = display_names(e, org, std::slice::from_ref(&human.author_id))?;
    let author_name = resolved_stored_name(
        human.message.author_name.as_deref(),
        Some(human.author_id.as_str()),
        &actor_names,
    );
    let mut message = message_json(
        &human.message,
        Some(&human.author_id),
        author_name,
        &attachments,
    );
    let reply_fields = super::replies::conversation_fields(
        e,
        org,
        &conversation,
        std::slice::from_ref(&human.message),
        caller_write,
    )
    .await?;
    super::replies::attach_reply_fields(&mut message, reply_fields.get(&human.message.id));
    Ok(json!({
        "message": message,
        "outbox": {
            "id": human.outbox.id.to_string(),
            "turn_id": human.outbox.turn_id.to_string(),
            "kind": human.outbox.kind,
            "state": human.outbox.state.as_text(),
            "created_at": human.outbox.created_at,
        },
        "conversation": conversation_json(&conversation, &complements),
        "transferred": human.transferred,
        "repeated": repeated,
        "reopened": human.reopened,
    }))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages", tag="conversations", operation_id="conversations_message_human", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body = BodyHumanMessage, responses((status=201, description="Human message stored and the agent paused; a closed conversation on an eligible channel reopens to the sender (`reopened: true`)", body=Value), (status=200, description="Identical repetition of `client_message_id`", body=Value), (status=400, description="Invalid body, empty text, malformed attachment id or malformed `reply_to_message_id`", body=crate::error::ErrorResponse), (status=404, description="Conversation not found in the org or reply target not in this conversation (`reply_target_not_found`)", body=crate::error::ErrorResponse), (status=409, description="Conversation closed and not reopenable (`conversation_closed`), repeated key with another content (`idempotency_conflict`), or reply not supported (`reply_not_supported`)", body=crate::error::ErrorResponse)))]
pub async fn post_message(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    body: Result<Json<BodyHumanMessage>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"text\": ..., \"client_message_id\": ..., \"attachment_ids\": [...]}",
        )
    })?;
    let text = data.text.trim().to_owned();
    if text.is_empty() {
        return Err(ApiError::validation("text", "provide the message text"));
    }
    if text.len() > LIMIT_HUMAN_TEXT_BYTES {
        return Err(ApiError::validation(
            "text",
            format!("provide at most {LIMIT_HUMAN_TEXT_BYTES} bytes"),
        ));
    }
    let client_message_id = data.client_message_id.trim().to_owned();
    if client_message_id.is_empty() || client_message_id.chars().count() > LIMIT_CLIENT_MESSAGE_ID {
        return Err(ApiError::validation(
            "client_message_id",
            format!("provide 1 to {LIMIT_CLIENT_MESSAGE_ID} characters"),
        ));
    }
    if data.attachment_ids.len() > LIMIT_ATTACHMENT_IDS {
        return Err(ApiError::validation(
            "attachment_ids",
            format!("provide at most {LIMIT_ATTACHMENT_IDS} attachments"),
        ));
    }
    let attachment_ids = data
        .attachment_ids
        .iter()
        .map(|text| {
            text.parse::<AttachmentId>()
                .map_err(|_| ApiError::validation("attachment_ids", "provide attachment ids"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let reply_id = super::replies::parse_reply_parameter(data.reply_to_message_id.as_deref())?;
    let reply_target =
        super::replies::validate_conversation_target(&e, org, &conversation, reply_id).await?;
    remember_own_name(&e, org, &ident)?;
    let name = match data.author_name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() => clean_display_name(name),
        _ => display_name(&e, org, &ident)?,
    };
    let personal_line = match conversation.integration_id {
        Some(integration) => e
            .store
            .channel_integration(org, integration)?
            .is_some_and(|channel| channel.owner_actor_id.is_some()),
        None => false,
    };
    let sent_text = if personal_line {
        text.clone()
    } else {
        crate::matrix_response::queued_text(&name, &text)
    };
    let outcome = e
        .store
        .messages()
        .register_response_human_message(
            org,
            id,
            NewHumanMessage {
                client_message_id: &client_message_id,
                raw_text: &text,
                sent_text: &sent_text,
                author_id: &ident.actor_id(),
                author_name: &name,
                attachment_ids: &attachment_ids,
            },
            reply_id,
        )
        .map_err(super::replies::map_reply_store_error)?;
    let (status, human, repeated) = match outcome {
        HumanMessageOutcome::Stored(human) => (StatusCode::CREATED, human, false),
        HumanMessageOutcome::Repeated(human) => (StatusCode::OK, human, true),
        HumanMessageOutcome::Conflict => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "idempotency_conflict",
                "this client_message_id was already used for another content",
            ));
        }
        HumanMessageOutcome::ConversationClosed => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "conversation_closed",
                format!("conversation `{id}` is closed: it does not take a human message"),
            ));
        }
        HumanMessageOutcome::ConversationMissing => {
            return Err(ApiError::not_found("conversation", &id.to_string()));
        }
    };
    if !repeated {
        super::replies::apply_created_thumbnail(&e, org, human.message.id, reply_target.as_ref())
            .await?;
    }
    let caller_write = super::reactions::caller_can_write(&e, &ident);
    let payload = human_json(&e, org, &human, repeated, caller_write).await?;
    Ok((status, Json(payload)).into_response())
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/takeover", tag="conversations", operation_id="conversations_takeover", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), responses((status=200, description="Conversation taken over: transferred and assigned to the actor", body=Value), (status=404, description="Conversation not found in the org", body=crate::error::ErrorResponse), (status=409, description="Conversation closed (`conversation_closed`)", body=crate::error::ErrorResponse)))]
pub async fn takeover(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let visible = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &visible)?;
    let conversation = e
        .store
        .conversations()
        .takeover_audited(org, id, ident.actor_id())?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/handback", tag="conversations", operation_id="conversations_handback", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), responses((status=200, description="Conversation handed back: open and without an assignee", body=Value), (status=404, description="Conversation not found in the org", body=crate::error::ErrorResponse), (status=409, description="Conversation closed (`conversation_closed`) or without an assistant (`conversation_without_assistant`)", body=crate::error::ErrorResponse)))]
pub async fn handback(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let visible = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &visible)?;
    let conversation = e
        .store
        .conversations()
        .handback_audited(org, id, ident.actor_id())?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/read", tag="conversations", operation_id="conversations_read", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body = BodyConversationRead, responses((status=200, description="Personal read marker stored (an empty body marks the whole conversation)", body=Value), (status=400, description="Malformed message id", body=crate::error::ErrorResponse), (status=404, description="Conversation or message not found in the org", body=crate::error::ErrorResponse)))]
pub async fn read(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    body: Option<Json<BodyConversationRead>>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let last_read_message_id = match body.and_then(|Json(data)| data.last_read_message_id) {
        Some(text) => Some(parse_path_id::<MessageId>(text.trim())?),
        None => None,
    };
    let read =
        e.store
            .conversations()
            .mark_read(org, id, ident.actor_id(), last_read_message_id)?;
    Ok(Json(json!({
        "conversation_id": read.conversation_id.to_string(),
        "actor_id": read.actor_id,
        "last_read_message_id": read.last_read_message_id.map(|id| id.to_string()),
        "updated_at": read.updated_at,
    })))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = ConversationAssignmentBody)]
pub struct BodyAssignment {
    #[serde(default)]
    actor_id: Option<String>,
}

fn current_assignee(
    e: &ServerState,
    org: OrgId,
    id: ConversationId,
) -> Result<Option<String>, ApiError> {
    let assignments = e
        .store
        .conversations()
        .assignments(org, std::slice::from_ref(&id))?;
    Ok(assignments
        .get(&id)
        .and_then(|assignment| assignment.assignee_id.clone()))
}

fn check_operator_assignment(
    assignee: &Option<String>,
    conversation: &poph_store::Conversation,
    visibility: &ActorVisibility,
    current: Option<String>,
) -> Result<(), ApiError> {
    match assignee {
        Some(target) if *target == visibility.actor_id => {
            let department = conversation.target_department.ok_or_else(|| {
                ApiError::forbidden(
                    "an operator self-assigns only a conversation of a department they belong to",
                )
            })?;
            if visibility.sees_department(Some(department)) {
                return Ok(());
            }
            Err(ApiError::forbidden(
                "an operator self-assigns only a conversation of a department they belong to",
            ))
        }
        Some(_) => Err(ApiError::forbidden(
            "an operator assigns a conversation only to themselves",
        )),
        None => match current.as_deref() {
            None => Ok(()),
            Some(assignee) if assignee == visibility.actor_id => Ok(()),
            Some(_) => Err(ApiError::forbidden(
                "an operator releases only a conversation assigned to themselves",
            )),
        },
    }
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/assign", tag="conversations", operation_id="conversations_assign", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body = BodyAssignment, responses((status=200, description="Conversation assigned or released", body=Value), (status=400, description="Invalid body or actor id", body=crate::error::ErrorResponse), (status=403, description="The identity may not assign this conversation", body=crate::error::ErrorResponse), (status=404, description="Conversation not found in the org or outside the actor visibility", body=crate::error::ErrorResponse), (status=409, description="Conversation closed (`conversation_closed`)", body=crate::error::ErrorResponse)))]
pub async fn assign(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ConversationPath>,
    body: Result<Json<BodyAssignment>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"actor_id\": \"user:...\"} or {\"actor_id\": null}",
        )
    })?;
    let assignee = match data.actor_id.as_deref().map(str::trim) {
        Some("") => {
            return Err(ApiError::validation(
                "actor_id",
                "provide an actor id or null",
            ));
        }
        Some(text) if text.chars().count() > super::members::LIMIT_ACTOR_ID => {
            return Err(ApiError::validation(
                "actor_id",
                format!(
                    "provide at most {} characters",
                    super::members::LIMIT_ACTOR_ID
                ),
            ));
        }
        Some(text) => Some(text.to_owned()),
        None => None,
    };
    match visibility.authority {
        Authority::Manager => {}
        Authority::Operator => {
            let current = current_assignee(&e, org, id)?;
            check_operator_assignment(&assignee, &conversation, &visibility, current)?;
        }
        Authority::Viewer => {
            return Err(ApiError::forbidden("a viewer only reads"));
        }
    }
    let conversation =
        e.store
            .conversations()
            .assign_audited(org, id, assignee, ident.actor_id())?;
    let complements = complements_of(
        &e,
        org,
        &ident.actor_id(),
        std::slice::from_ref(&conversation),
    )?;
    Ok(Json(conversation_json(&conversation, &complements)))
}
