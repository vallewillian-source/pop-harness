//! Internal chat between attendants: `channel = 'internal'` conversations, participants and their
//! messages.
//!
//! The conversation row lives in `conversations` so that `conversation_participants` and `messages`
//! keep their foreign keys, but it is not a customer conversation: it carries no integration, it is
//! stored `closed` so the customer message route refuses it with `conversation_closed`, and the
//! agent column required by the schema points at a reserved archived agent that never opens a turn.
//! A new message writes the `message.created` event with the participant list and a participant
//! change writes `conversation.updated`; no outbox item and no case are ever created.

use std::collections::HashMap;

use poph_types::{AgentId, AttachmentId, ConversationId, DomainError, MessageId, OrgId};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{AttachmentRecord, NewAttachmentFile, Page};
use crate::repos::agents::SLUG_RESERVED_AGENT;
use crate::repos::column_id;
use crate::repos::org_events::{
    EVENT_CONVERSATION_UPDATED, EVENT_MESSAGE_CREATED, max_seq_in, write as write_org_event,
};
use crate::repos::replies::{insert_outbound_conn, resolve_target_conn};

pub const CHANNEL_INTERNAL: &str = "internal";

pub const ROLE_CREATOR: &str = "creator";

pub const ROLE_MEMBER: &str = "member";

pub const NAME_ANCHOR_AGENT: &str = "Internal chat";

pub const DESCRIPTION_ANCHOR_AGENT: &str =
    "Reserved anchor for internal conversations: it never opens a turn and answers nothing.";

pub const LIMIT_PARTICIPANTS: usize = 100;

pub const LIMIT_PARTICIPANT_ID: usize = 200;

const COLUMNS: &str = "id, org_id, summary, status, created_at, updated_at, last_message_at";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalParticipant {
    pub actor_id: String,
    pub role: String,
    pub added_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalConversation {
    pub id: ConversationId,
    pub org_id: OrgId,
    pub title: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_message_at: Option<i64>,
    pub participants: Vec<InternalParticipant>,
}

impl InternalConversation {
    pub fn is_group(&self) -> bool {
        self.participants.len() > 2
    }

    pub fn creator(&self) -> Option<&str> {
        self.participants
            .iter()
            .find(|participant| participant.role == ROLE_CREATOR)
            .map(|participant| participant.actor_id.as_str())
    }

    pub fn has_participant(&self, actor: &str) -> bool {
        self.participants
            .iter()
            .any(|participant| participant.actor_id == actor)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalLastMessage {
    pub id: MessageId,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub text: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalConversationItem {
    pub conversation: InternalConversation,
    pub last_message: Option<InternalLastMessage>,
    pub unread: u64,
    pub event_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InternalMessage {
    pub id: MessageId,
    pub org_id: OrgId,
    pub conversation_id: ConversationId,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub text: String,
    pub created_at: i64,
    pub attachments: Vec<AttachmentRecord>,
}

#[derive(Debug, Clone)]
pub struct NewInternalConversation<'a> {
    pub title: Option<&'a str>,
    pub created_by: &'a str,
    pub participant_ids: &'a [String],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantRemoval {
    Removed,
    DirectConversation,
    Forbidden,
    Missing,
}

pub struct InternalChat<'a>(pub(crate) &'a Store);

impl InternalChat<'_> {
    pub fn create(
        &self,
        org: OrgId,
        fresh: NewInternalConversation<'_>,
    ) -> TransitionOutcome<InternalConversation> {
        let id = ConversationId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let title = fresh
            .title
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let mut participants = vec![fresh.created_by.to_owned()];
        for actor in fresh.participant_ids {
            let actor = actor.trim();
            if !actor.is_empty() && !participants.iter().any(|known| known == actor) {
                participants.push(actor.to_owned());
            }
        }
        let resolved = self.0.write(move |conn| {
            if participants.len() == 2 {
                if let Some(existing) = existing_direct(conn, &text_org, &participants)? {
                    return Ok(existing);
                }
            }
            let anchor = anchor_agent(conn, &text_org, now)?;
            conn.execute(
                "INSERT INTO conversations
                    (id, org_id, agent_id, integration_id, channel, external_peer, status,
                     target_department_id, summary, version, created_at, updated_at, last_message_at)
                 VALUES (?1, ?2, ?3, NULL, ?4, NULL, 'closed', NULL, ?5, 1, ?6, ?6, NULL)",
                params![
                    &text_id,
                    &text_org,
                    anchor,
                    CHANNEL_INTERNAL,
                    title.as_deref(),
                    now
                ],
            )
            .map_err(StoreError::from)?;
            for (position, actor) in participants.iter().enumerate() {
                let role = if position == 0 {
                    ROLE_CREATOR
                } else {
                    ROLE_MEMBER
                };
                conn.execute(
                    "INSERT INTO conversation_participants
                        (conversation_id, actor_id, role, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![&text_id, actor, role, now],
                )
                .map_err(StoreError::from)?;
            }
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "participants": &participants,
                "actor_id": participants.first(),
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &detail,
                now,
            )?;
            Ok(id)
        })?;
        self.get(org, resolved)
    }

    pub fn get(&self, org: OrgId, id: ConversationId) -> TransitionOutcome<InternalConversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            let found = conn
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM conversations
                          WHERE org_id = ?1 AND id = ?2 AND channel = ?3"
                    ),
                    params![text_org, text_id, CHANNEL_INTERNAL],
                    row_conversation,
                )
                .optional()
                .map_err(StoreError::from)?;
            match found {
                Some(mut conversation) => {
                    conversation.participants = participants_of(conn, &conversation.id)?;
                    Ok(Some(conversation))
                }
                None => Ok(None),
            }
        })?;
        super::require(found, "conversation", &id.to_string())
    }

    pub fn conversation_for(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: &str,
    ) -> TransitionOutcome<InternalConversation> {
        let conversation = self.get(org, id)?;
        if !conversation.has_participant(actor) {
            return Err(missing_conversation(&conversation.id));
        }
        Ok(conversation)
    }

    pub fn list_for(
        &self,
        org: OrgId,
        actor: &str,
        page: Page,
    ) -> TransitionOutcome<Vec<InternalConversationItem>> {
        let text_org = org.to_string();
        let actor = actor.to_owned();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let snapshot = conn.unchecked_transaction().map_err(StoreError::from)?;
            let event_seq = max_seq_in(&snapshot, &text_org)?;
            let mut statement = snapshot.prepare(&format!(
                "SELECT {COLUMNS} FROM conversations
                  WHERE org_id = ?1 AND channel = ?2
                    AND EXISTS (
                        SELECT 1 FROM conversation_participants participant
                         WHERE participant.conversation_id = conversations.id
                           AND participant.actor_id = ?3
                    )
                    AND (?4 IS NULL OR conversations.id > ?4)
                  ORDER BY conversations.id LIMIT ?5"
            ))?;
            let rows = statement.query_map(
                params![text_org, CHANNEL_INTERNAL, actor, after, limit],
                row_conversation,
            )?;
            let mut conversations = Vec::new();
            for row in rows {
                conversations.push(row?);
            }
            attach_participants(&snapshot, &mut conversations)?;
            let ids: Vec<String> = conversations
                .iter()
                .map(|conversation| conversation.id.to_string())
                .collect();
            let last_messages = last_messages_in(&snapshot, &text_org, &ids)?;
            let unread = unread_counts_in(&snapshot, &text_org, &actor, &ids)?;
            Ok(conversations
                .into_iter()
                .map(|conversation| {
                    let id = conversation.id.to_string();
                    InternalConversationItem {
                        last_message: last_messages.get(&id).cloned(),
                        unread: unread.get(&id).copied().unwrap_or(0),
                        event_seq,
                        conversation,
                    }
                })
                .collect())
        })
    }

    pub fn messages(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: &str,
        page: Page,
    ) -> TransitionOutcome<Vec<InternalMessage>> {
        self.conversation_for(org, id, actor)?;
        let text_org = org.to_string();
        let text_id = id.to_string();
        let after = page.after.map(|value| value.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT id, org_id, conversation_id, author_id, author_name, text, created_at
                   FROM messages
                  WHERE org_id = ?1 AND conversation_id = ?2
                    AND (?3 IS NULL OR id > ?3)
                  ORDER BY id LIMIT ?4",
            )?;
            let rows =
                statement.query_map(params![text_org, text_id, after, limit], row_message)?;
            let mut messages = Vec::new();
            for row in rows {
                messages.push(row?);
            }
            let ids: Vec<String> = messages
                .iter()
                .map(|message| message.id.to_string())
                .collect();
            let mut attachments = attachments_for_messages_in(conn, &text_org, &ids)?;
            for message in &mut messages {
                if let Some(found) = attachments.remove(&message.id.to_string()) {
                    message.attachments = found;
                }
            }
            Ok(messages)
        })
    }

    pub fn latest_author_names(
        &self,
        org: OrgId,
        actor_ids: &[String],
    ) -> TransitionOutcome<HashMap<String, String>> {
        if actor_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let list = serde_json::to_string(actor_ids).map_err(|error| {
            StoreError::Internal(format!("actor list does not serialize: {error}"))
        })?;
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT author_id, author_name
                   FROM messages
                  WHERE org_id = ?1
                    AND author_id IN (SELECT value FROM json_each(?2))
                    AND author_name IS NOT NULL
                    AND TRIM(author_name) <> ''
                  ORDER BY created_at DESC, id DESC",
            )?;
            let rows = statement.query_map(params![text_org, list], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut names: HashMap<String, String> = HashMap::new();
            for row in rows {
                let (actor_id, author_name) = row?;
                if names.contains_key(&actor_id) {
                    continue;
                }
                let name = author_name.trim();
                let raw = actor_id
                    .strip_prefix("user:")
                    .or_else(|| actor_id.strip_prefix("global:"))
                    .unwrap_or(actor_id.as_str());
                if name == actor_id.as_str() || name == raw {
                    continue;
                }
                names.insert(actor_id, name.to_owned());
            }
            Ok(names)
        })
    }

    pub fn post(
        &self,
        org: OrgId,
        id: ConversationId,
        author_id: &str,
        author_name: &str,
        text: &str,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<InternalMessage> {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "text",
                reason: "provide the message text".to_owned(),
            }));
        }
        let message_id = MessageId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let text_message = message_id.to_string();
        let author = author_id.to_owned();
        let name = author_name.to_owned();
        let stored = InternalMessage {
            id: message_id,
            org_id: org,
            conversation_id: id,
            author_id: Some(author.clone()),
            author_name: Some(name.clone()),
            text: text.clone(),
            created_at: now,
            attachments: Vec::new(),
        };
        self.0.write(move |conn| {
            let participants = membership(conn, &text_org, &text_id, &author)?;
            let target = match reply {
                Some(target) => Some(resolve_target_conn(
                    conn,
                    &text_org,
                    &text_id,
                    &target.to_string(),
                )?),
                None => None,
            };
            conn.execute(
                "INSERT INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at, origin, author_name, author_id)
                 VALUES (?1, ?2, ?3, 'out', 'system', ?4, '[]', NULL, NULL, ?5, 'human', ?6, ?7)",
                params![
                    &text_message,
                    &text_org,
                    &text_id,
                    &text,
                    now,
                    &name,
                    &author
                ],
            )
            .map_err(StoreError::from)?;
            if let Some(target) = target {
                insert_outbound_conn(conn, &text_org, &text_id, &text_message, &target, None, now)?;
            }
            conn.execute(
                "UPDATE conversations
                    SET last_message_at = ?3, updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now],
            )
            .map_err(StoreError::from)?;
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "message_id": &text_message,
                "author_id": &author,
                "author_name": &name,
                "participants": &participants,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_MESSAGE_CREATED,
                &detail,
                now,
            )?;
            Ok(())
        })?;
        Ok(stored)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post_file(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: &str,
        author_name: &str,
        caption: &str,
        file: NewAttachmentFile<'_>,
        stored_at: Option<i64>,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<InternalMessage> {
        let text = caption.trim().to_owned();
        let message_id = MessageId::generate();
        let attachment_id = AttachmentId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let text_message = message_id.to_string();
        let author = actor.to_owned();
        let name = author_name.to_owned();
        let attachment = AttachmentRecord {
            id: attachment_id,
            message_id,
            name: file.name.to_owned(),
            mime: file.mime.to_owned(),
            size_bytes: file.size_bytes,
            sha256: file.sha256.to_owned(),
            blob_path: file.blob_path.to_owned(),
            extraction_status: file.extraction_status.to_owned(),
            extracted_text: file.extracted_text.map(str::to_owned),
            stored_at,
            media_state: "ready".to_owned(),
            media_reason: None,
            kind: crate::model::media_kind_from_mime(file.mime).to_owned(),
            voice: false,
            forwarded: false,
            dangerous: false,
            duration_ms: None,
            extraction_reason: None,
            extraction_truncated: false,
            transcription_status: "none".to_owned(),
            transcription_text: None,
            transcription_language: None,
            transcription_model: None,
            transcription_cost_micros: None,
            download_origin: None,
            download_attempts: 0,
            download_next_attempt_at: None,
            lease_kind: None,
            lease_owner: None,
            lease_until: None,
            created_at: now,
            declared_size: None,
        };
        let attachments_json = serde_json::json!([attachment_id.to_string()]).to_string();
        let stored = InternalMessage {
            id: message_id,
            org_id: org,
            conversation_id: id,
            author_id: Some(author.clone()),
            author_name: Some(name.clone()),
            text: text.clone(),
            created_at: now,
            attachments: vec![attachment.clone()],
        };
        self.0.write(move |conn| {
            let participants = membership(conn, &text_org, &text_id, &author)?;
            let target = match reply {
                Some(target) => Some(resolve_target_conn(
                    conn,
                    &text_org,
                    &text_id,
                    &target.to_string(),
                )?),
                None => None,
            };
            conn.execute(
                "INSERT INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at, origin, author_name, author_id)
                 VALUES (?1, ?2, ?3, 'out', 'system', ?4, ?5, NULL, NULL, ?6, 'human', ?7, ?8)",
                params![
                    &text_message,
                    &text_org,
                    &text_id,
                    &text,
                    &attachments_json,
                    now,
                    &name,
                    &author
                ],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "INSERT INTO attachments
                    (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path,
                     extracted_text, extraction_status, created_at, stored_at, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    attachment.id.to_string(),
                    &text_org,
                    &text_message,
                    &attachment.name,
                    &attachment.mime,
                    attachment.size_bytes as i64,
                    &attachment.sha256,
                    &attachment.blob_path,
                    attachment.extracted_text.as_deref(),
                    &attachment.extraction_status,
                    now,
                    attachment.stored_at,
                    &attachment.kind
                ],
            )
            .map_err(StoreError::from)?;
            if let Some(target) = target {
                insert_outbound_conn(conn, &text_org, &text_id, &text_message, &target, None, now)?;
            }
            conn.execute(
                "UPDATE conversations
                    SET last_message_at = ?3, updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now],
            )
            .map_err(StoreError::from)?;
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "message_id": &text_message,
                "author_id": &author,
                "author_name": &name,
                "participants": &participants,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_MESSAGE_CREATED,
                &detail,
                now,
            )?;
            Ok(())
        })?;
        Ok(stored)
    }

    pub fn add_participants(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: &str,
        actor_ids: &[String],
    ) -> TransitionOutcome<InternalConversation> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let requester = actor.to_owned();
        let mut additions: Vec<String> = Vec::new();
        for actor in actor_ids {
            let actor = actor.trim();
            if !actor.is_empty() && !additions.iter().any(|known| known == actor) {
                additions.push(actor.to_owned());
            }
        }
        self.0.write(move |conn| {
            membership(conn, &text_org, &text_id, &requester)?;
            for addition in &additions {
                conn.execute(
                    "INSERT OR IGNORE INTO conversation_participants
                        (conversation_id, actor_id, role, added_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![&text_id, addition, ROLE_MEMBER, now],
                )
                .map_err(StoreError::from)?;
            }
            conn.execute(
                "UPDATE conversations SET updated_at = ?3 WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now],
            )
            .map_err(StoreError::from)?;
            let participants = actor_ids_of(conn, &text_id)?;
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "participants": participants,
                "actor_id": &requester,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &detail,
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn leave(&self, org: OrgId, id: ConversationId, actor: &str) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let actor = actor.to_owned();
        self.0.write(move |conn| {
            membership(conn, &text_org, &text_id, &actor)?;
            conn.execute(
                "DELETE FROM conversation_participants
                  WHERE conversation_id = ?1 AND actor_id = ?2",
                params![&text_id, &actor],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "UPDATE conversations SET updated_at = ?3 WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now],
            )
            .map_err(StoreError::from)?;
            let participants = actor_ids_of(conn, &text_id)?;
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "participants": participants,
                "actor_id": &actor,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &detail,
                now,
            )?;
            Ok(())
        })
    }

    pub fn remove_participant(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: &str,
        manager: bool,
        target: &str,
    ) -> TransitionOutcome<ParticipantRemoval> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let requester = actor.to_owned();
        let target = target.to_owned();
        self.0.write(move |conn| {
            match membership(conn, &text_org, &text_id, &requester) {
                Ok(_) => {}
                Err(StoreError::Domain(DomainError::NotFound { .. })) => {
                    return Ok(ParticipantRemoval::Missing);
                }
                Err(error) => return Err(error),
            }
            let participants = participants_of_text(conn, &text_id)?;
            if participants.len() <= 2 {
                return Ok(ParticipantRemoval::DirectConversation);
            }
            let creator = participants.iter().any(|participant| {
                participant.actor_id == requester && participant.role == ROLE_CREATOR
            });
            if !creator && !manager {
                return Ok(ParticipantRemoval::Forbidden);
            }
            if !participants
                .iter()
                .any(|participant| participant.actor_id == target)
            {
                return Ok(ParticipantRemoval::Missing);
            }
            conn.execute(
                "DELETE FROM conversation_participants
                  WHERE conversation_id = ?1 AND actor_id = ?2",
                params![&text_id, &target],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "UPDATE conversations SET updated_at = ?3 WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now],
            )
            .map_err(StoreError::from)?;
            let remaining = actor_ids_of(conn, &text_id)?;
            let detail = serde_json::json!({
                "conversation_id": &text_id,
                "channel": CHANNEL_INTERNAL,
                "participants": remaining,
                "actor_id": &requester,
                "removed_id": &target,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &detail,
                now,
            )?;
            Ok(ParticipantRemoval::Removed)
        })
    }
}

fn missing_conversation(id: &ConversationId) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "conversation",
        id: id.to_string(),
    })
}

fn existing_direct(
    conn: &Connection,
    org: &str,
    pair: &[String],
) -> TransitionOutcome<Option<ConversationId>> {
    let found = conn
        .query_row(
            "SELECT conversation.id FROM conversations conversation
              WHERE conversation.org_id = ?1 AND conversation.channel = ?2
                AND (
                    SELECT COUNT(*) FROM conversation_participants participant
                     WHERE participant.conversation_id = conversation.id
                ) = 2
                AND EXISTS (
                    SELECT 1 FROM conversation_participants participant
                     WHERE participant.conversation_id = conversation.id
                       AND participant.actor_id = ?3
                )
                AND EXISTS (
                    SELECT 1 FROM conversation_participants participant
                     WHERE participant.conversation_id = conversation.id
                       AND participant.actor_id = ?4
                )
              ORDER BY conversation.created_at, conversation.id
              LIMIT 1",
            params![org, CHANNEL_INTERNAL, pair[0], pair[1]],
            |row| column_id(row, 0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found)
}

fn anchor_agent(conn: &Connection, org: &str, now: i64) -> TransitionOutcome<String> {
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM agents WHERE org_id = ?1 AND slug = ?2",
            params![org, SLUG_RESERVED_AGENT],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some(existing) = existing {
        return Ok(existing);
    }
    let id = AgentId::generate().to_string();
    conn.execute(
        "INSERT INTO agents
            (id, org_id, name, slug, description, status, agent_type, category, provider, model,
             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'archived', 'custom', 'generic', 'internal', 'internal',
                 ?6, ?6)",
        params![
            &id,
            org,
            NAME_ANCHOR_AGENT,
            SLUG_RESERVED_AGENT,
            DESCRIPTION_ANCHOR_AGENT,
            now
        ],
    )
    .map_err(StoreError::from)?;
    Ok(id)
}

fn membership(
    conn: &Connection,
    org: &str,
    id: &str,
    actor: &str,
) -> TransitionOutcome<Vec<String>> {
    let channel: Option<String> = conn
        .query_row(
            "SELECT channel FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if channel.as_deref() != Some(CHANNEL_INTERNAL) {
        return Err(StoreError::Domain(DomainError::NotFound {
            entity: "conversation",
            id: id.to_owned(),
        }));
    }
    let participants = actor_ids_of(conn, id)?;
    if !participants.iter().any(|known| known == actor) {
        return Err(StoreError::Domain(DomainError::NotFound {
            entity: "conversation",
            id: id.to_owned(),
        }));
    }
    Ok(participants)
}

fn actor_ids_of(conn: &Connection, id: &str) -> TransitionOutcome<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT actor_id FROM conversation_participants
          WHERE conversation_id = ?1 ORDER BY added_at, actor_id",
    )?;
    let rows = statement.query_map(params![id], |row| row.get::<_, String>(0))?;
    let mut actors = Vec::new();
    for row in rows {
        actors.push(row?);
    }
    Ok(actors)
}

fn participants_of(
    conn: &Connection,
    id: &ConversationId,
) -> TransitionOutcome<Vec<InternalParticipant>> {
    participants_of_text(conn, &id.to_string())
}

fn participants_of_text(
    conn: &Connection,
    id: &str,
) -> TransitionOutcome<Vec<InternalParticipant>> {
    let mut statement = conn.prepare(
        "SELECT actor_id, role, added_at FROM conversation_participants
          WHERE conversation_id = ?1 ORDER BY added_at, actor_id",
    )?;
    let rows = statement.query_map(params![id], |row| {
        Ok(InternalParticipant {
            actor_id: row.get(0)?,
            role: row.get(1)?,
            added_at: row.get(2)?,
        })
    })?;
    let mut participants = Vec::new();
    for row in rows {
        participants.push(row?);
    }
    Ok(participants)
}

fn last_messages_in(
    conn: &Connection,
    org: &str,
    ids: &[String],
) -> TransitionOutcome<HashMap<String, InternalLastMessage>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let list = serde_json::to_string(ids).map_err(|error| {
        StoreError::Internal(format!("message list does not serialize: {error}"))
    })?;
    let mut statement = conn.prepare(
        "SELECT message.conversation_id, message.id, message.author_id, message.author_name,
                CASE
                    WHEN TRIM(message.text) <> '' THEN message.text
                    ELSE COALESCE(
                        (SELECT attachment.name
                           FROM attachments attachment
                          WHERE attachment.org_id = message.org_id
                            AND attachment.message_id = message.id
                          ORDER BY attachment.created_at, attachment.id
                          LIMIT 1),
                        message.text)
                END,
                message.created_at
           FROM messages message
           JOIN (
                SELECT conversation_id, MAX(id) AS newest
                  FROM messages
                 WHERE org_id = ?1
                   AND conversation_id IN (SELECT value FROM json_each(?2))
                 GROUP BY conversation_id
           ) newest_message
             ON newest_message.conversation_id = message.conversation_id
            AND newest_message.newest = message.id
          WHERE message.org_id = ?1",
    )?;
    let rows = statement.query_map(params![org, list], |row| {
        Ok((
            row.get::<_, String>(0)?,
            InternalLastMessage {
                id: column_id(row, 1)?,
                author_id: row.get(2)?,
                author_name: row.get(3)?,
                text: row.get(4)?,
                created_at: row.get(5)?,
            },
        ))
    })?;
    let mut messages = HashMap::new();
    for row in rows {
        let (conversation, message) = row?;
        messages.insert(conversation, message);
    }
    Ok(messages)
}

fn unread_counts_in(
    conn: &Connection,
    org: &str,
    actor: &str,
    ids: &[String],
) -> TransitionOutcome<HashMap<String, u64>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let list = serde_json::to_string(ids).map_err(|error| {
        StoreError::Internal(format!("unread list does not serialize: {error}"))
    })?;
    let mut statement = conn.prepare(
        "SELECT message.conversation_id, COUNT(*)
           FROM messages message
           LEFT JOIN conversation_reads marker
             ON marker.conversation_id = message.conversation_id
            AND marker.actor_id = ?3
          WHERE message.org_id = ?1
            AND message.conversation_id IN (SELECT value FROM json_each(?2))
            AND (message.author_id IS NULL OR message.author_id <> ?3)
            AND (
                marker.conversation_id IS NULL
                OR (marker.last_read_message_id IS NOT NULL
                    AND message.id > marker.last_read_message_id)
                OR (marker.last_read_message_id IS NULL
                    AND message.created_at > marker.updated_at)
            )
          GROUP BY message.conversation_id",
    )?;
    let rows = statement.query_map(params![org, list, actor], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts = HashMap::new();
    for row in rows {
        let (conversation, count) = row?;
        counts.insert(conversation, u64::try_from(count.max(0)).unwrap_or(0));
    }
    Ok(counts)
}

fn attach_participants(
    conn: &Connection,
    conversations: &mut [InternalConversation],
) -> TransitionOutcome<()> {
    if conversations.is_empty() {
        return Ok(());
    }
    let ids: Vec<String> = conversations
        .iter()
        .map(|conversation| conversation.id.to_string())
        .collect();
    let list = serde_json::to_string(&ids).map_err(|error| {
        StoreError::Internal(format!("participant list does not serialize: {error}"))
    })?;
    let mut statement = conn.prepare(
        "SELECT conversation_id, actor_id, role, added_at FROM conversation_participants
          WHERE conversation_id IN (SELECT value FROM json_each(?1))
          ORDER BY added_at, actor_id",
    )?;
    let rows = statement.query_map(params![list], |row| {
        Ok((
            row.get::<_, String>(0)?,
            InternalParticipant {
                actor_id: row.get(1)?,
                role: row.get(2)?,
                added_at: row.get(3)?,
            },
        ))
    })?;
    let mut by_conversation: HashMap<String, Vec<InternalParticipant>> = HashMap::new();
    for row in rows {
        let (id, participant) = row?;
        by_conversation.entry(id).or_default().push(participant);
    }
    for conversation in conversations.iter_mut() {
        if let Some(participants) = by_conversation.remove(&conversation.id.to_string()) {
            conversation.participants = participants;
        }
    }
    Ok(())
}

fn row_conversation(row: &Row<'_>) -> rusqlite::Result<InternalConversation> {
    Ok(InternalConversation {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        title: row.get(2)?,
        status: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        last_message_at: row.get(6)?,
        participants: Vec::new(),
    })
}

fn row_message(row: &Row<'_>) -> rusqlite::Result<InternalMessage> {
    Ok(InternalMessage {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        conversation_id: column_id(row, 2)?,
        author_id: row.get(3)?,
        author_name: row.get(4)?,
        text: row.get(5)?,
        created_at: row.get(6)?,
        attachments: Vec::new(),
    })
}

fn attachments_for_messages_in(
    conn: &Connection,
    org: &str,
    message_ids: &[String],
) -> TransitionOutcome<HashMap<String, Vec<AttachmentRecord>>> {
    if message_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let list = serde_json::to_string(message_ids).map_err(|error| {
        StoreError::Internal(format!("message list does not serialize: {error}"))
    })?;
    let mut statement = conn.prepare(&format!(
        "SELECT {columns}
           FROM attachments
          WHERE org_id = ?1
            AND message_id IN (SELECT value FROM json_each(?2))
          ORDER BY created_at, id",
        columns = crate::repos::messages::ATTACHMENT_COLUMNS
    ))?;
    let rows = statement.query_map(params![org, list], |row| {
        Ok((
            row.get::<_, String>(1)?,
            crate::repos::messages::attachment_row(row)?,
        ))
    })?;
    let mut grouped: HashMap<String, Vec<AttachmentRecord>> = HashMap::new();
    for row in rows {
        let (message_id, attachment) = row?;
        grouped.entry(message_id).or_default().push(attachment);
    }
    Ok(grouped)
}
