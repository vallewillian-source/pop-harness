use poph_types::{AttachmentId, AuditId, ConversationId, MessageId, OrgId, OutboxId, TurnId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    AttachmentRecord, ConversationLastMedia, ConversationLastMessage, ConversationStatus,
    Direction, HumanMessage, HumanMessageOutcome, HumanRecording, HumanResponse,
    HumanResponseWithFile, Message, NewChannelAttachment, NewHumanFile, NewHumanMessage,
    NewHumanResponse, NewMessage, NewOutboxItem, Origin, OutboxItem, Page, PendingMediaMetadata,
    Role,
};
use crate::repos::agents::RESERVED_AGENT_SLUGS;
use crate::repos::boxes::{COLUMNS_OUTPUT, new_output_item, output_row};
use crate::repos::conversations::{ReopenOutcome, ReopenSource, reopen_conversation_conn};
use crate::repos::org_events::{
    EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED, EVENT_MESSAGE_CREATED, MessageEvent,
    publish_conversation, publish_message, write as write_org_event,
};
use crate::repos::reactions::{
    NewChannelRef, conversation_chat, latest_chat_jid, write_channel_ref,
};
use crate::repos::replies::{ReplyDelivery, insert_outbound_conn, resolve_target_conn};
use crate::repos::{column_id, id_optional};

const COLUMNS: &str = "id, org_id, conversation_id, direction, role, text, attachments_json,
    external_id, turn_id, created_at, origin, author_name";

pub(crate) const ATTACHMENT_COLUMNS: &str = "id, message_id, name, mime, size_bytes, sha256, \
    blob_path, extraction_status, extracted_text, stored_at, media_state, media_reason, kind, \
    voice, forwarded, dangerous, duration_ms, extraction_reason, extraction_truncated, \
    transcription_status, transcription_text, transcription_language, transcription_model, \
    transcription_cost_micros, download_origin, download_attempts, download_next_attempt_at, \
    lease_kind, lease_owner, lease_until, created_at, declared_size";

pub struct Messages<'a>(pub(crate) &'a Store);

struct EventHuman<'a> {
    event_id: &'a str,
    text_raw: &'a str,
    audit_actor: &'a str,
    author_id: Option<&'a str>,
    author_name: &'a str,
}

enum HumanWrite {
    Stored(HumanRecording),
    Repeated(HumanRecording, String),
    Duplicate,
    Conflict,
    ConversationClosed,
    ConversationMissing,
}

struct HumanWriteRequest<'a> {
    fresh: EventHuman<'a>,
    output_kind: &'a str,
    content_json: String,
    attachments_json: String,
    attachment: Option<(AttachmentId, NewChannelAttachment)>,
    repeat: bool,
    repeat_file_sha256: Option<String>,
    reply: Option<MessageId>,
}

pub(crate) struct HumanMessageInsert<'a> {
    pub org: OrgId,
    pub conversation: ConversationId,
    pub message_id: MessageId,
    pub output_id: OutboxId,
    pub turn_id: TurnId,
    pub event: &'a str,
    pub raw_text: &'a str,
    pub audit_actor: &'a str,
    pub author_id: Option<&'a str>,
    pub author_name: &'a str,
    pub output_kind: &'a str,
    pub content_json: &'a str,
    pub attachments_json: &'a str,
    pub attachment: Option<(AttachmentId, &'a NewChannelAttachment)>,
    pub now: i64,
    pub situation: ConversationStatus,
    pub just_transferred: bool,
    pub reopened: bool,
}

struct AssistantOption {
    enabled: bool,
    personal: bool,
    previous_assignee: Option<String>,
    active_assistant: bool,
}

fn assistant_option(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<AssistantOption> {
    let found = conn
        .query_row(
            "SELECT c.assistant_after_first_message != 0,
                    c.personal_owner_id IS NOT NULL,
                    c.assignee_id,
                    EXISTS(SELECT 1 FROM agents a
                            WHERE a.org_id = c.org_id
                              AND a.id = c.agent_id
                              AND a.kind = 'customer'
                              AND a.status = 'active'
                              AND a.slug NOT IN (?3, ?4))
               FROM conversations c
              WHERE c.org_id = ?1 AND c.id = ?2",
            params![
                org,
                conversation,
                RESERVED_AGENT_SLUGS[0],
                RESERVED_AGENT_SLUGS[1]
            ],
            |row| {
                Ok(AssistantOption {
                    enabled: row.get(0)?,
                    personal: row.get(1)?,
                    previous_assignee: row.get(2)?,
                    active_assistant: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.unwrap_or(AssistantOption {
        enabled: false,
        personal: false,
        previous_assignee: None,
        active_assistant: false,
    }))
}

pub(crate) fn insert_human_message_conn(
    conn: &rusqlite::Connection,
    input: HumanMessageInsert<'_>,
) -> TransitionOutcome<HumanRecording> {
    let text_org = input.org.to_string();
    let text_conversation = input.conversation.to_string();
    let text_message = input.message_id.to_string();
    let text_output = input.output_id.to_string();
    let text_turn = input.turn_id.to_string();
    conn.execute(
        "INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, attachments_json,
             external_id, turn_id, created_at, origin, author_name, author_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            &text_message,
            &text_org,
            &text_conversation,
            Direction::Outbound.as_text(),
            Role::Assistant.as_text(),
            input.raw_text,
            input.attachments_json,
            input.event,
            &text_turn,
            input.now,
            Origin::Human.as_text(),
            input.author_name,
            input.author_id,
        ],
    )
    .map_err(StoreError::from)?;

    if let Some((attachment_id, attachment)) = input.attachment {
        conn.execute(
            "INSERT INTO attachments
                (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path,
                 extracted_text, extraction_status, created_at, stored_at, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                attachment_id.to_string(),
                &text_org,
                &text_message,
                &attachment.name,
                &attachment.mime,
                attachment.size_bytes as i64,
                &attachment.sha256,
                &attachment.blob_path,
                attachment.extracted_text.as_deref(),
                attachment.extraction_status,
                input.now,
                attachment.stored_at,
                crate::model::media_kind_from_mime(&attachment.mime)
            ],
        )
        .map_err(StoreError::from)?;
    }

    let new_output = NewOutboxItem {
        conversation_id: input.conversation,
        turn_id: input.turn_id,
        seq: 0,
        kind: input.output_kind.to_owned(),
        content_json: input.content_json.to_owned(),
    };
    conn.execute(
        "INSERT INTO outbox
            (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
             attempts, last_error, created_at, sent_at, message_id)
         VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, 'pending', 0, NULL, ?7, NULL, ?8)",
        params![
            &text_output,
            &text_org,
            &text_conversation,
            &text_turn,
            input.output_kind,
            input.content_json,
            input.now,
            &text_message
        ],
    )
    .map_err(StoreError::from)?;
    let output = new_output_item(input.output_id, input.org, new_output, input.now);
    let option = assistant_option(conn, &text_org, &text_conversation)?;
    let handback =
        option.enabled && !option.personal && option.active_assistant && !input.just_transferred;

    if input.just_transferred {
        conn.execute(
            "UPDATE conversations
                SET status = 'transferred',
                    assignee_id = COALESCE(?4, assignee_id),
                    assigned_at = CASE WHEN ?4 IS NULL THEN assigned_at ELSE ?3 END,
                    assistant_after_first_message = 0,
                    version = version + 1, last_message_at = ?3, updated_at = ?3
              WHERE org_id = ?1 AND id = ?2 AND status = 'open'",
            params![&text_org, &text_conversation, input.now, input.author_id],
        )
        .map_err(StoreError::from)?;
    } else if handback {
        conn.execute(
            "UPDATE conversations
                SET status = 'open',
                    assignee_id = NULL,
                    assigned_at = NULL,
                    assistant_after_first_message = 0,
                    version = version + 1, last_message_at = ?3, updated_at = ?3
              WHERE org_id = ?1 AND id = ?2",
            params![&text_org, &text_conversation, input.now],
        )
        .map_err(StoreError::from)?;
    } else {
        conn.execute(
            "UPDATE conversations
                SET assignee_id = COALESCE(?4, assignee_id),
                    assigned_at = CASE WHEN ?4 IS NULL THEN assigned_at
                                       ELSE COALESCE(assigned_at, ?3) END,
                    assistant_after_first_message = CASE WHEN ?5 THEN 0
                                                         ELSE assistant_after_first_message END,
                    last_message_at = ?3, updated_at = ?3
              WHERE org_id = ?1 AND id = ?2",
            params![
                &text_org,
                &text_conversation,
                input.now,
                input.author_id,
                option.enabled
            ],
        )
        .map_err(StoreError::from)?;
    }

    let detail = serde_json::json!({
        "transferred": input.just_transferred,
        "returned_to_assistant": handback,
        "message_id": &text_message,
    });
    let actor_kind = if input.author_id.is_some() {
        "human"
    } else {
        "matrix_user"
    };
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
             created_at)
         VALUES (?1, ?2, ?3, ?4, 'human_takeover', 'conversation', ?5, ?6, ?7)",
        params![
            AuditId::generate().to_string(),
            &text_org,
            actor_kind,
            input.audit_actor,
            &text_conversation,
            detail.to_string(),
            input.now
        ],
    )
    .map_err(StoreError::from)?;

    if let Some(author) = input.author_id {
        let message_payload = serde_json::json!({
            "conversation_id": &text_conversation,
            "message_id": &text_message,
            "direction": Direction::Outbound.as_text(),
            "origin": Origin::Human.as_text(),
            "author_id": author,
        });
        write_org_event(
            conn,
            &text_org,
            Some(&text_conversation),
            EVENT_MESSAGE_CREATED,
            &message_payload.to_string(),
            input.now,
        )?;
        let status = if handback {
            ConversationStatus::Open.as_text()
        } else if input.just_transferred || input.reopened {
            ConversationStatus::Transferred.as_text()
        } else {
            input.situation.as_text()
        };
        let assignee = if handback { None } else { Some(author) };
        let conversation_payload = serde_json::json!({
            "conversation_id": &text_conversation,
            "status": status,
            "assignee_id": assignee,
        });
        write_org_event(
            conn,
            &text_org,
            Some(&text_conversation),
            EVENT_CONVERSATION_UPDATED,
            &conversation_payload.to_string(),
            input.now,
        )?;
        if handback {
            let assignment_payload = serde_json::json!({
                "conversation_id": &text_conversation,
                "status": status,
                "assignee_id": Option::<&str>::None,
                "assigned_at": Option::<i64>::None,
                "actor_id": author,
                "previous_assignee_id": option.previous_assignee,
            });
            write_org_event(
                conn,
                &text_org,
                Some(&text_conversation),
                EVENT_ASSIGNMENT_CHANGED,
                &assignment_payload.to_string(),
                input.now,
            )?;
        }
    }

    Ok(HumanRecording {
        message: Message {
            id: input.message_id,
            org_id: input.org,
            conversation_id: input.conversation,
            direction: Direction::Outbound,
            role: Role::Assistant,
            origin: Origin::Human,
            author_name: Some(input.author_name.to_owned()),
            text: input.raw_text.to_owned(),
            attachments_json: input.attachments_json.to_owned(),
            external_id: Some(input.event.to_owned()),
            turn_id: Some(input.turn_id),
            created_at: input.now,
        },
        output,
        just_transferred: input.just_transferred,
        reopened: input.reopened,
    })
}

const CHANNELS_WITHOUT_ORG_EVENTS: [&str; 3] = ["internal", "assistant", "cli"];

pub(crate) fn publishes_org_events(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<bool> {
    let channel: Option<String> = conn
        .query_row(
            "SELECT channel FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(channel
        .as_deref()
        .is_some_and(|channel| !CHANNELS_WITHOUT_ORG_EVENTS.contains(&channel)))
}

impl Messages<'_> {
    pub fn write(&self, org: OrgId, fresh: NewMessage) -> TransitionOutcome<Message> {
        let now = self.0.now();
        let id = MessageId::generate();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let NewMessage {
                conversation_id,
                direction,
                role,
                origin,
                author_name,
                text,
                attachments_json,
                external_id,
                turn_id,
            } = fresh;
            let conversation = conversation_id.to_string();
            let turn_text = turn_id.map(|turn| turn.to_string());
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO messages
                        (id, org_id, conversation_id, direction, role, text, attachments_json,
                         external_id, turn_id, created_at, origin, author_name)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        id.to_string(),
                        &text_org,
                        &conversation,
                        direction.as_text(),
                        role.as_text(),
                        &text,
                        &attachments_json,
                        external_id.as_deref(),
                        turn_text.as_deref(),
                        now,
                        origin.as_text(),
                        author_name.as_deref()
                    ],
                )
                .map_err(StoreError::from)?;

            if inseriu == 0 {
                let existing = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS} FROM messages
                              WHERE conversation_id = ?1 AND external_id = ?2"
                        ),
                        params![&conversation, external_id.as_deref()],
                        row,
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return existing.ok_or_else(|| {
                    StoreError::Internal(
                        "the message insert was ignored, but the original was not found".to_owned(),
                    )
                });
            }

            let publish_events = publishes_org_events(conn, &text_org, &conversation)?;
            if publish_events {
                publish_message(
                    conn,
                    &text_org,
                    MessageEvent {
                        conversation: &conversation,
                        message: &id.to_string(),
                        direction: direction.as_text(),
                        role: role.as_text(),
                        origin: origin.as_text(),
                        author_id: None,
                    },
                    now,
                )?;
            }
            let reopened = reopen_for_message(
                conn,
                &ReopenWrite {
                    org: &text_org,
                    conversation: &conversation,
                    direction,
                    role,
                    origin,
                    turn_id: turn_text.as_deref(),
                    message_id: &id.to_string(),
                    now,
                },
            )?;
            if publish_events && !reopened {
                publish_conversation(conn, &text_org, &conversation, now)?;
            }

            Ok(Message {
                id,
                org_id: org,
                conversation_id,
                direction,
                role,
                origin,
                author_name,
                text,
                attachments_json,
                external_id,
                turn_id,
                created_at: now,
            })
        })
    }

    pub fn write_with_attachments(
        &self,
        org: OrgId,
        fresh: NewMessage,
        attachments: &[NewChannelAttachment],
    ) -> TransitionOutcome<Message> {
        Ok(self
            .write_with_attachments_inner(org, fresh, attachments)?
            .0)
    }

    pub fn write_with_attachments_reopened(
        &self,
        org: OrgId,
        fresh: NewMessage,
        attachments: &[NewChannelAttachment],
    ) -> TransitionOutcome<(Message, bool)> {
        self.write_with_attachments_inner(org, fresh, attachments)
    }

    fn write_with_attachments_inner(
        &self,
        org: OrgId,
        fresh: NewMessage,
        attachments: &[NewChannelAttachment],
    ) -> TransitionOutcome<(Message, bool)> {
        let now = self.0.now();
        let id = MessageId::generate();
        let text_org = org.to_string();
        let attachments = attachments.to_vec();
        self.0.write(move |conn| {
            let NewMessage {
                conversation_id,
                direction,
                role,
                origin,
                author_name,
                text,
                attachments_json,
                external_id,
                turn_id,
            } = fresh;
            let conversation = conversation_id.to_string();
            let turn_text = turn_id.map(|turn| turn.to_string());
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO messages
                        (id, org_id, conversation_id, direction, role, text, attachments_json,
                         external_id, turn_id, created_at, origin, author_name)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        id.to_string(),
                        &text_org,
                        &conversation,
                        direction.as_text(),
                        role.as_text(),
                        &text,
                        &attachments_json,
                        external_id.as_deref(),
                        turn_text.as_deref(),
                        now,
                        origin.as_text(),
                        author_name.as_deref()
                    ],
                )
                .map_err(StoreError::from)?;
            if inseriu == 0 {
                let existing = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS} FROM messages
                              WHERE conversation_id = ?1 AND external_id = ?2"
                        ),
                        params![&conversation, external_id.as_deref()],
                        row,
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return existing.map(|message| (message, false)).ok_or_else(|| {
                    StoreError::Internal(
                        "the message insert was ignored, but the original was not found".to_owned(),
                    )
                });
            }

            let mut ids: Vec<String> = Vec::with_capacity(attachments.len());
            for attachment in &attachments {
                let attachment_id = insert_channel_attachment(
                    conn,
                    &text_org,
                    &id.to_string(),
                    attachment,
                    external_id.as_deref(),
                    None,
                    now,
                )?;
                ids.push(attachment_id);
            }
            let attachments_json = if ids.is_empty() {
                "[]".to_owned()
            } else {
                serde_json::to_string(&ids).map_err(|error| {
                    StoreError::Internal(format!("attachment list does not serialize: {error}"))
                })?
            };
            conn.execute(
                "UPDATE messages SET attachments_json = ?2 WHERE id = ?1",
                params![id.to_string(), &attachments_json],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "UPDATE conversations SET last_message_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![&conversation, now],
            )
            .map_err(StoreError::from)?;

            let publish_events = publishes_org_events(conn, &text_org, &conversation)?;
            if publish_events {
                publish_message(
                    conn,
                    &text_org,
                    MessageEvent {
                        conversation: &conversation,
                        message: &id.to_string(),
                        direction: direction.as_text(),
                        role: role.as_text(),
                        origin: origin.as_text(),
                        author_id: None,
                    },
                    now,
                )?;
            }
            let reopened = reopen_for_message(
                conn,
                &ReopenWrite {
                    org: &text_org,
                    conversation: &conversation,
                    direction,
                    role,
                    origin,
                    turn_id: turn_text.as_deref(),
                    message_id: &id.to_string(),
                    now,
                },
            )?;
            if publish_events && !reopened {
                publish_conversation(conn, &text_org, &conversation, now)?;
            }

            Ok((
                Message {
                    id,
                    org_id: org,
                    conversation_id,
                    direction,
                    role,
                    origin,
                    author_name,
                    text,
                    attachments_json,
                    external_id,
                    turn_id,
                    created_at: now,
                },
                reopened,
            ))
        })
    }

    pub fn write_with_output(
        &self,
        org: OrgId,
        fresh: NewMessage,
        output: NewOutboxItem,
    ) -> TransitionOutcome<(Message, OutboxItem)> {
        let now = self.0.now();
        let id = MessageId::generate();
        let output_id = OutboxId::generate();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let NewMessage {
                conversation_id,
                direction,
                role,
                origin,
                author_name,
                text,
                attachments_json,
                external_id,
                turn_id,
            } = fresh;
            let NewOutboxItem {
                conversation_id: conversation_of_output,
                turn_id: output_turn,
                seq,
                kind,
                content_json,
            } = output;
            if conversation_of_output != conversation_id || turn_id != Some(output_turn) {
                return Err(StoreError::Internal(
                    "the reply and the outbox item must belong to the same conversation and the same turn"
                        .to_owned(),
                ));
            }
            let conversation = conversation_id.to_string();
            let text_turn = output_turn.to_string();
            let existing = conn
                .query_row(
                    &format!(
                        "SELECT {COLUMNS_OUTPUT}, message_id FROM outbox
                          WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3 AND seq = ?4"
                    ),
                    params![&text_org, &conversation, &text_turn, i64::from(seq)],
                    |row| Ok((output_row(row)?, row.get::<_, Option<String>>(12)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some((item, message_id)) = existing {
                let message = match message_id {
                    Some(message_id) => conn
                        .query_row(
                            &format!(
                                "SELECT {COLUMNS} FROM messages
                                  WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3"
                            ),
                            params![&text_org, &conversation, &message_id],
                            row,
                        )
                        .optional()
                        .map_err(StoreError::from)?,
                    None => None,
                };
                return message.map(|message| (message, item)).ok_or_else(|| {
                    StoreError::Internal(
                        "the outbox item already exists, but its message was not found".to_owned(),
                    )
                });
            }
            require_turn_in_conversation(conn, &text_org, &conversation, &text_turn)?;
            let message_inserted = conn
                .execute(
                    "INSERT OR IGNORE INTO messages
                        (id, org_id, conversation_id, direction, role, text, attachments_json,
                         external_id, turn_id, created_at, origin, author_name)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        id.to_string(),
                        &text_org,
                        &conversation,
                        direction.as_text(),
                        role.as_text(),
                        &text,
                        &attachments_json,
                        external_id.as_deref(),
                        turn_id.map(|turn| turn.to_string()),
                        now,
                        origin.as_text(),
                        author_name.as_deref()
                    ],
                )
                .map_err(StoreError::from)?;

            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO outbox
                        (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                         attempts, last_error, created_at, sent_at, message_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, ?8, NULL, ?9)",
                    params![
                        output_id.to_string(),
                        &text_org,
                        &conversation,
                        &text_turn,
                        i64::from(seq),
                        &kind,
                        &content_json,
                        now,
                        id.to_string()
                    ],
                )
                .map_err(StoreError::from)?;

            let item = if inseriu == 0 {
                conn.query_row(
                    &format!(
                        "SELECT {COLUMNS_OUTPUT} FROM outbox
                          WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3 AND seq = ?4"
                    ),
                    params![&text_org, &conversation, &text_turn, i64::from(seq)],
                    output_row,
                )
                .optional()
                .map_err(StoreError::from)?
                .ok_or_else(|| {
                    StoreError::Internal(
                        "outbox insert ignored, but the original was not found".to_owned(),
                    )
                })?
            } else {
                new_output_item(
                    output_id,
                    org,
                    NewOutboxItem {
                        conversation_id,
                        turn_id: output_turn,
                        seq,
                        kind,
                        content_json,
                    },
                    now,
                )
            };

            let mut attachments_json = attachments_json;
            if message_inserted == 1 && inseriu == 1 {
                let linked = link_outbox_file_attachments(
                    conn,
                    &text_org,
                    &conversation,
                    &text_turn,
                    &id.to_string(),
                    now,
                )?;
                if !linked.is_empty() {
                    let mut ids: Vec<String> =
                        serde_json::from_str(&attachments_json).unwrap_or_default();
                    ids.extend(linked);
                    attachments_json = serde_json::to_string(&ids).map_err(|error| {
                        StoreError::Internal(format!(
                            "attachment list does not serialize: {error}"
                        ))
                    })?;
                    conn.execute(
                        "UPDATE messages SET attachments_json = ?2 WHERE id = ?1",
                        params![id.to_string(), &attachments_json],
                    )
                    .map_err(StoreError::from)?;
                }
            }

            let publish_events = message_inserted == 1
                && inseriu == 1
                && publishes_org_events(conn, &text_org, &conversation)?;
            if publish_events {
                publish_message(
                    conn,
                    &text_org,
                    MessageEvent {
                        conversation: &conversation,
                        message: &id.to_string(),
                        direction: direction.as_text(),
                        role: role.as_text(),
                        origin: origin.as_text(),
                        author_id: None,
                    },
                    now,
                )?;
            }
            let reopened = if message_inserted == 1 {
                reopen_for_message(
                    conn,
                    &ReopenWrite {
                        org: &text_org,
                        conversation: &conversation,
                        direction,
                        role,
                        origin,
                        turn_id: Some(&text_turn),
                        message_id: &id.to_string(),
                        now,
                    },
                )?
            } else {
                false
            };
            if publish_events && !reopened {
                publish_conversation(conn, &text_org, &conversation, now)?;
            }

            if inseriu == 1 {
                conn.execute(
                    "UPDATE outbox SET message_id = ?4
                      WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3
                        AND message_id IS NULL",
                    params![&text_org, &conversation, &text_turn, id.to_string()],
                )
                .map_err(StoreError::from)?;
                attach_turn_refs(conn, &text_org, &text_turn, &conversation, &id.to_string(), now)?;
            }

            Ok((
                Message {
                    id,
                    org_id: org,
                    conversation_id,
                    direction,
                    role,
                    origin,
                    author_name,
                    text,
                    attachments_json,
                    external_id,
                    turn_id,
                    created_at: now,
                },
                item,
            ))
        })
    }

    pub fn record_effect_file(
        &self,
        org: OrgId,
        fresh: NewMessage,
        attachment: NewChannelAttachment,
        output: Option<NewOutboxItem>,
    ) -> TransitionOutcome<(Message, Option<OutboxItem>, bool)> {
        let now = self.0.now();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let NewMessage {
                conversation_id,
                direction,
                role,
                origin,
                author_name,
                text,
                attachments_json: _,
                external_id,
                turn_id,
            } = fresh;
            let Some(external_id) = external_id
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
            else {
                return Err(StoreError::Domain(poph_types::DomainError::Validation {
                    field: "external_id",
                    reason: "the effect file delivery needs its identifier".to_owned(),
                }));
            };
            let conversation = conversation_id.to_string();
            let existing = conn
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM messages
                          WHERE org_id = ?1 AND conversation_id = ?2 AND external_id = ?3"
                    ),
                    params![&text_org, &conversation, &external_id],
                    row,
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some(message) = existing {
                let item = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_OUTPUT} FROM outbox
                              WHERE org_id = ?1 AND conversation_id = ?2 AND message_id = ?3
                              ORDER BY created_at, id LIMIT 1"
                        ),
                        params![&text_org, &conversation, message.id.to_string()],
                        output_row,
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return Ok((message, item, false));
            }
            let message_id = MessageId::generate();
            let text_message = message_id.to_string();
            conn.execute(
                "INSERT INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at, origin, author_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', ?7, ?8, ?9, ?10, ?11)",
                params![
                    &text_message,
                    &text_org,
                    &conversation,
                    direction.as_text(),
                    role.as_text(),
                    &text,
                    &external_id,
                    turn_id.map(|value| value.to_string()),
                    now,
                    origin.as_text(),
                    author_name.as_deref()
                ],
            )
            .map_err(StoreError::from)?;
            let attachment_id = insert_channel_attachment(
                conn,
                &text_org,
                &text_message,
                &attachment,
                None,
                None,
                now,
            )?;
            let attachments_json = serde_json::json!([&attachment_id]).to_string();
            conn.execute(
                "UPDATE messages SET attachments_json = ?2 WHERE org_id = ?1 AND id = ?3",
                params![&text_org, &attachments_json, &text_message],
            )
            .map_err(StoreError::from)?;
            let outbox = match output {
                Some(output) => {
                    if output.conversation_id != conversation_id {
                        return Err(StoreError::Internal(
                            "the effect file message and the outbox item must belong to the same conversation"
                                .to_owned(),
                        ));
                    }
                    let output_id = OutboxId::generate();
                    conn.execute(
                        "INSERT INTO outbox
                            (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                             attempts, last_error, created_at, sent_at, message_id)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, ?8, NULL, ?9)",
                        params![
                            output_id.to_string(),
                            &text_org,
                            &conversation,
                            output.turn_id.to_string(),
                            i64::from(output.seq),
                            &output.kind,
                            &output.content_json,
                            now,
                            &text_message
                        ],
                    )
                    .map_err(StoreError::from)?;
                    Some(new_output_item(output_id, org, output, now))
                }
                None => None,
            };
            conn.execute(
                "UPDATE conversations SET last_message_at = ?3, updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &conversation, now],
            )
            .map_err(StoreError::from)?;
            let publish_events = publishes_org_events(conn, &text_org, &conversation)?;
            if publish_events {
                publish_message(
                    conn,
                    &text_org,
                    MessageEvent {
                        conversation: &conversation,
                        message: &text_message,
                        direction: direction.as_text(),
                        role: role.as_text(),
                        origin: origin.as_text(),
                        author_id: None,
                    },
                    now,
                )?;
                publish_conversation(conn, &text_org, &conversation, now)?;
            }
            Ok((
                Message {
                    id: message_id,
                    org_id: org,
                    conversation_id,
                    direction,
                    role,
                    origin,
                    author_name,
                    text,
                    attachments_json,
                    external_id: Some(external_id),
                    turn_id,
                    created_at: now,
                },
                outbox,
                true,
            ))
        })
    }

    pub fn register_response_human(
        &self,
        org: OrgId,
        conversation: ConversationId,
        fresh: NewHumanResponse<'_>,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<HumanResponse> {
        let payload = serde_json::json!({ "text": fresh.sent_text }).to_string();
        let outcome = self.write_response_human(
            org,
            conversation,
            HumanWriteRequest {
                fresh: EventHuman {
                    event_id: fresh.event_id,
                    text_raw: fresh.raw_text,
                    audit_actor: fresh.author_id,
                    author_id: None,
                    author_name: fresh.author_name,
                },
                output_kind: "text",
                content_json: payload,
                attachments_json: "[]".to_owned(),
                attachment: None,
                repeat: false,
                repeat_file_sha256: None,
                reply,
            },
        )?;
        Ok(match outcome {
            HumanWrite::Stored(recording) => HumanResponse::Stored(Box::new(recording)),
            HumanWrite::Duplicate | HumanWrite::Conflict | HumanWrite::Repeated(..) => {
                HumanResponse::Duplicate
            }
            HumanWrite::ConversationClosed => HumanResponse::ConversationClosed,
            HumanWrite::ConversationMissing => HumanResponse::ConversationMissing,
        })
    }

    pub fn record_human_response_with_file(
        &self,
        org: OrgId,
        conversation: ConversationId,
        fresh: HumanResponseWithFile<'_>,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<HumanResponse> {
        let file = fresh.file;
        let attachment_id = AttachmentId::generate();
        let payload = serde_json::json!({
            "blob_ref": file.blob_path,
            "file_id": attachment_id.to_string(),
            "name": file.name,
            "mime": file.mime,
            "size_bytes": file.size_bytes,
            "sha256": file.sha256,
            "caption": file.caption,
        })
        .to_string();
        let attachments_json = serde_json::json!([attachment_id.to_string()]).to_string();
        let attachment = NewChannelAttachment {
            name: file.name.to_owned(),
            mime: file.mime.to_owned(),
            size_bytes: file.size_bytes,
            sha256: file.sha256.to_owned(),
            blob_path: file.blob_path.to_owned(),
            extracted_text: None,
            extraction_status: file.extraction_status,
            stored_at: None,
        };
        let outcome = self.write_response_human(
            org,
            conversation,
            HumanWriteRequest {
                fresh: EventHuman {
                    event_id: fresh.event_id,
                    text_raw: "",
                    audit_actor: fresh.author_id,
                    author_id: None,
                    author_name: fresh.author_name,
                },
                output_kind: "file",
                content_json: payload,
                attachments_json,
                attachment: Some((attachment_id, attachment)),
                repeat: false,
                repeat_file_sha256: None,
                reply,
            },
        )?;
        Ok(match outcome {
            HumanWrite::Stored(recording) => HumanResponse::Stored(Box::new(recording)),
            HumanWrite::Duplicate | HumanWrite::Conflict | HumanWrite::Repeated(..) => {
                HumanResponse::Duplicate
            }
            HumanWrite::ConversationClosed => HumanResponse::ConversationClosed,
            HumanWrite::ConversationMissing => HumanResponse::ConversationMissing,
        })
    }

    pub fn record_human_file(
        &self,
        org: OrgId,
        conversation: ConversationId,
        fresh: NewHumanFile<'_>,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<HumanMessageOutcome> {
        let file = fresh.file;
        let attachment_id = AttachmentId::generate();
        let payload = serde_json::json!({
            "blob_ref": file.blob_path,
            "file_id": attachment_id.to_string(),
            "name": file.name,
            "mime": file.mime,
            "size_bytes": file.size_bytes,
            "sha256": file.sha256,
            "caption": fresh.caption,
        })
        .to_string();
        let attachments_json = serde_json::json!([attachment_id.to_string()]).to_string();
        let attachment = NewChannelAttachment {
            name: file.name.to_owned(),
            mime: file.mime.to_owned(),
            size_bytes: file.size_bytes,
            sha256: file.sha256.to_owned(),
            blob_path: file.blob_path.to_owned(),
            extracted_text: file.extracted_text.map(str::to_owned),
            extraction_status: file.extraction_status,
            stored_at: fresh.stored_at,
        };
        let outcome = self.write_response_human(
            org,
            conversation,
            HumanWriteRequest {
                fresh: EventHuman {
                    event_id: fresh.client_message_id,
                    text_raw: fresh.caption,
                    audit_actor: fresh.author_id,
                    author_id: Some(fresh.author_id),
                    author_name: fresh.author_name,
                },
                output_kind: "file",
                content_json: payload,
                attachments_json,
                attachment: Some((attachment_id, attachment)),
                repeat: true,
                repeat_file_sha256: Some(file.sha256.to_owned()),
                reply,
            },
        )?;
        Ok(match outcome {
            HumanWrite::Stored(recording) => HumanMessageOutcome::Stored(Box::new(human_message(
                recording,
                fresh.author_id.to_owned(),
            ))),
            HumanWrite::Repeated(recording, author_id) => {
                HumanMessageOutcome::Repeated(Box::new(human_message(recording, author_id)))
            }
            HumanWrite::Conflict => HumanMessageOutcome::Conflict,
            HumanWrite::ConversationClosed => HumanMessageOutcome::ConversationClosed,
            HumanWrite::ConversationMissing => HumanMessageOutcome::ConversationMissing,
            HumanWrite::Duplicate => HumanMessageOutcome::Conflict,
        })
    }

    pub fn register_response_human_message(
        &self,
        org: OrgId,
        conversation: ConversationId,
        fresh: NewHumanMessage<'_>,
        reply: Option<MessageId>,
    ) -> TransitionOutcome<HumanMessageOutcome> {
        let payload = serde_json::json!({ "text": fresh.sent_text }).to_string();
        let attachments_json = serde_json::json!(
            fresh
                .attachment_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
        )
        .to_string();
        let outcome = self.write_response_human(
            org,
            conversation,
            HumanWriteRequest {
                fresh: EventHuman {
                    event_id: fresh.client_message_id,
                    text_raw: fresh.raw_text,
                    audit_actor: fresh.author_id,
                    author_id: Some(fresh.author_id),
                    author_name: fresh.author_name,
                },
                output_kind: "text",
                content_json: payload,
                attachments_json,
                attachment: None,
                repeat: true,
                repeat_file_sha256: None,
                reply,
            },
        )?;
        Ok(match outcome {
            HumanWrite::Stored(recording) => HumanMessageOutcome::Stored(Box::new(human_message(
                recording,
                fresh.author_id.to_owned(),
            ))),
            HumanWrite::Repeated(recording, author_id) => {
                HumanMessageOutcome::Repeated(Box::new(human_message(recording, author_id)))
            }
            HumanWrite::Conflict => HumanMessageOutcome::Conflict,
            HumanWrite::ConversationClosed => HumanMessageOutcome::ConversationClosed,
            HumanWrite::ConversationMissing => HumanMessageOutcome::ConversationMissing,
            HumanWrite::Duplicate => HumanMessageOutcome::Conflict,
        })
    }

    fn write_response_human(
        &self,
        org: OrgId,
        conversation: ConversationId,
        request: HumanWriteRequest<'_>,
    ) -> TransitionOutcome<HumanWrite> {
        let HumanWriteRequest {
            fresh,
            output_kind,
            content_json,
            attachments_json,
            attachment,
            repeat,
            repeat_file_sha256,
            reply,
        } = request;
        let now = self.0.now();
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let event = fresh.event_id.to_owned();
        let raw = fresh.text_raw.to_owned();
        let audit_actor = fresh.audit_actor.to_owned();
        let author_id = fresh.author_id.map(str::to_owned);
        let name = fresh.author_name.to_owned();
        let output_kind = output_kind.to_owned();
        let id = MessageId::generate();
        let output_id = OutboxId::generate();
        let turn = TurnId::generate();
        self.0.write(move |conn| {
            let situation: Option<(String, String)> = conn
                .query_row(
                    "SELECT status, channel FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![&text_org, &text_conversation],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((situation, channel)) = situation else {
                return Ok(HumanWrite::ConversationMissing);
            };
            let existing = conn
                .query_row(
                    &format!(
                        "SELECT {COLUMNS} FROM messages
                          WHERE org_id = ?1 AND conversation_id = ?2 AND external_id = ?3"
                    ),
                    params![&text_org, &text_conversation, &event],
                    row,
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some(existing) = existing {
                if !repeat {
                    return Ok(HumanWrite::Duplicate);
                }
                let same_content = match repeat_file_sha256.as_deref() {
                    Some(expected_sha256) => {
                        let stored_sha256: Option<String> = conn
                            .query_row(
                                "SELECT sha256 FROM attachments
                                  WHERE org_id = ?1 AND message_id = ?2
                                  ORDER BY created_at, id LIMIT 1",
                                params![&text_org, existing.id.to_string()],
                                |row| row.get(0),
                            )
                            .optional()
                            .map_err(StoreError::from)?;
                        existing.text == raw && stored_sha256.as_deref() == Some(expected_sha256)
                    }
                    None => existing.text == raw && existing.attachments_json == attachments_json,
                };
                let existing_reply: Option<Option<String>> = conn
                    .query_row(
                        "SELECT quoted_message_id FROM message_replies
                          WHERE org_id = ?1 AND message_id = ?2",
                        params![&text_org, existing.id.to_string()],
                        |row| row.get::<_, Option<String>>(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let same_reply = match (existing_reply, reply) {
                    (None, None) => true,
                    (Some(Some(stored)), Some(requested)) => stored == requested.to_string(),
                    _ => false,
                };
                if !same_content || !same_reply {
                    return Ok(HumanWrite::Conflict);
                }
                let stored_author: Option<String> = conn
                    .query_row(
                        "SELECT author_id FROM messages WHERE id = ?1",
                        params![existing.id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)?;
                let stored_turn = existing.turn_id.ok_or_else(|| {
                    StoreError::Internal(
                        "a repeated human message has no turn to read the outbox from".to_owned(),
                    )
                })?;
                let outbox = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_OUTPUT} FROM outbox WHERE turn_id = ?1 AND seq = 0"
                        ),
                        params![stored_turn.to_string()],
                        output_row,
                    )
                    .optional()
                    .map_err(StoreError::from)?
                    .ok_or_else(|| {
                        StoreError::Internal(
                            "a repeated human message has no outbox item".to_owned(),
                        )
                    })?;
                let recording = HumanRecording {
                    message: existing,
                    output: outbox,
                    just_transferred: false,
                    reopened: false,
                };
                return Ok(HumanWrite::Repeated(
                    recording,
                    stored_author.unwrap_or_default(),
                ));
            }
            let resolved_target = match reply {
                Some(target) => Some(resolve_target_conn(
                    conn,
                    &text_org,
                    &text_conversation,
                    &target.to_string(),
                )?),
                None => None,
            };
            let situation = ConversationStatus::from_text(&situation)?;
            let mut reopened = false;
            if situation == ConversationStatus::Closed {
                let Some(actor) = author_id.as_deref() else {
                    return Ok(HumanWrite::ConversationClosed);
                };
                let message_id = id.to_string();
                let outcome = reopen_conversation_conn(
                    conn,
                    &text_org,
                    &text_conversation,
                    ReopenSource::Human {
                        actor,
                        message_id: Some(&message_id),
                    },
                    now,
                    false,
                )?;
                match outcome {
                    ReopenOutcome::Reopened { .. } => reopened = true,
                    ReopenOutcome::NotReopened => {
                        return Ok(HumanWrite::ConversationClosed);
                    }
                }
            }
            let just_transferred = situation == ConversationStatus::Open;
            let recording = insert_human_message_conn(
                conn,
                HumanMessageInsert {
                    org,
                    conversation,
                    message_id: id,
                    output_id,
                    turn_id: turn,
                    event: &event,
                    raw_text: &raw,
                    audit_actor: &audit_actor,
                    author_id: author_id.as_deref(),
                    author_name: &name,
                    output_kind: &output_kind,
                    content_json: &content_json,
                    attachments_json: &attachments_json,
                    attachment: attachment.as_ref().map(|(id, item)| (*id, item)),
                    now,
                    situation,
                    just_transferred,
                    reopened,
                },
            )?;
            if let Some(target) = resolved_target {
                let delivery = if channel == crate::repos::internal_chat::CHANNEL_INTERNAL {
                    None
                } else {
                    Some(ReplyDelivery::Pending)
                };
                insert_outbound_conn(
                    conn,
                    &text_org,
                    &text_conversation,
                    &recording.message.id.to_string(),
                    &target,
                    delivery,
                    now,
                )?;
            }
            Ok(HumanWrite::Stored(recording))
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        conversation: ConversationId,
        page: Page,
    ) -> TransitionOutcome<Vec<Message>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM messages
                  WHERE org_id = ?1 AND conversation_id = ?2 AND (?3 IS NULL OR id > ?3)
                  ORDER BY id LIMIT ?4"
            ))?;
            let rows =
                statement.query_map(params![text_org, text_conversation, after, limit], row)?;
            let mut messages = Vec::new();
            for row in rows {
                messages.push(row?);
            }
            Ok(messages)
        })
    }

    pub fn last_set(
        &self,
        org: OrgId,
        conversation: ConversationId,
        limit: u32,
    ) -> TransitionOutcome<Vec<Message>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let limit = i64::from(limit.clamp(1, 1000));
        let mut messages = self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM messages
                  WHERE org_id = ?1 AND conversation_id = ?2
                  ORDER BY id DESC LIMIT ?3"
            ))?;
            let rows = statement.query_map(params![text_org, text_conversation, limit], row)?;
            let mut messages = Vec::new();
            for row in rows {
                messages.push(row?);
            }
            Ok(messages)
        })?;
        messages.reverse();
        Ok(messages)
    }

    pub fn last_by_conversation(
        &self,
        org: OrgId,
        ids: &[ConversationId],
    ) -> TransitionOutcome<std::collections::HashMap<ConversationId, ConversationLastMessage>> {
        self.0
            .read(move |conn| last_by_conversation_in(conn, org, ids))
    }

    pub fn get(
        &self,
        org: OrgId,
        conversation: ConversationId,
        id: MessageId,
    ) -> TransitionOutcome<Message> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM messages
                      WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3"
                ),
                params![text_org, text_conversation, text_id],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(found, "message", &id.to_string())
    }

    pub fn attachment_of_conversation(
        &self,
        org: OrgId,
        conversation: ConversationId,
        attachment: AttachmentId,
    ) -> TransitionOutcome<Option<AttachmentRecord>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_attachment = attachment.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {ATTACHMENT_COLUMNS}
                       FROM attachments
                      WHERE org_id = ?1 AND id = ?3
                        AND message_id IN (SELECT id FROM messages
                                            WHERE org_id = ?1 AND conversation_id = ?2)"
                ),
                params![text_org, text_conversation, text_attachment],
                attachment_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn had_messages_before(
        &self,
        org: OrgId,
        conversation: ConversationId,
        cutoff: i64,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM messages
                                 WHERE org_id = ?1 AND conversation_id = ?2 AND created_at < ?3)",
                params![text_org, text_conversation, cutoff],
                |row| row.get::<_, bool>(0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn last_rowid(&self) -> TransitionOutcome<Option<(u64, MessageId)>> {
        self.0.read(|conn| {
            let row: Option<(i64, String)> = conn
                .query_row(
                    "SELECT rowid, id FROM messages ORDER BY rowid DESC LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            match row {
                None => Ok(None),
                Some((rowid, id)) => {
                    let id: MessageId = id.parse().map_err(|_| {
                        StoreError::Domain(poph_types::DomainError::Validation {
                            field: "messages.id",
                            reason: "invalid message id in the database".to_owned(),
                        })
                    })?;
                    Ok(Some((u64::try_from(rowid).unwrap_or(0), id)))
                }
            }
        })
    }

    pub fn count_rows(&self, org: OrgId, conversation: ConversationId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT count(*) FROM messages WHERE org_id = ?1 AND conversation_id = ?2",
                params![text_org, text_conversation],
                |row| row.get::<_, i64>(0),
            )
            .map(|total| total.max(0) as u64)
            .map_err(StoreError::from)
        })
    }

    pub fn authors(
        &self,
        org: OrgId,
        conversation: ConversationId,
        ids: &[MessageId],
    ) -> TransitionOutcome<std::collections::HashMap<MessageId, Option<String>>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let values: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        let placeholders = (3..=values.len() + 2)
            .map(|position| format!("?{position}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT id, author_id FROM messages
              WHERE org_id = ?1 AND conversation_id = ?2 AND id IN ({placeholders})"
        );
        let mut parameters: Vec<rusqlite::types::Value> = vec![
            rusqlite::types::Value::Text(text_org),
            rusqlite::types::Value::Text(text_conversation),
        ];
        parameters.extend(values.into_iter().map(rusqlite::types::Value::Text));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&sql)?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
                    Ok((
                        column_id::<MessageId>(row, 0)?,
                        row.get::<_, Option<String>>(1)?,
                    ))
                })?;
            let mut authors = std::collections::HashMap::new();
            for row in rows {
                let (id, author) = row?;
                authors.insert(id, author);
            }
            Ok(authors)
        })
    }

    pub fn since(&self, after: u64, limit: u32) -> TransitionOutcome<Vec<MessageSince>> {
        let after = i64::try_from(after).unwrap_or(i64::MAX);
        let limit = i64::from(limit.clamp(1, LIMIT_SINCE));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT rowid, id, org_id, conversation_id, direction, role, origin, author_name,
                        text, attachments_json, external_id, created_at
                   FROM messages
                  WHERE rowid > ?1 AND role IN ('user', 'assistant')
                  ORDER BY rowid
                  LIMIT ?2",
            )?;
            let rows = statement.query_map(params![after, limit], since_row)?;
            let mut messages = Vec::new();
            for row in rows {
                messages.push(row?);
            }
            Ok(messages)
        })
    }

    pub fn mark_attachment_stored(
        &self,
        org: OrgId,
        id: AttachmentId,
        at: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE attachments SET stored_at = ?3 WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, at],
            )
            .map_err(StoreError::from)?;
            Ok(())
        })
    }

    pub fn pending_attachment_uploads(
        &self,
        limit: u32,
    ) -> TransitionOutcome<Vec<PendingAttachmentUpload>> {
        let limit = i64::from(limit.min(1000));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT org_id, id, sha256, mime, blob_path
                   FROM attachments
                  WHERE stored_at IS NULL
                    AND media_state = 'ready'
                    AND sha256 <> ''
                    AND blob_path <> ''
                  ORDER BY created_at, id
                  LIMIT ?1",
            )?;
            let rows = statement.query_map(params![limit], |row| {
                Ok((
                    column_id(row, 0)?,
                    column_id(row, 1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            let mut pending = Vec::new();
            for row in rows {
                pending.push(row?);
            }
            Ok(pending)
        })
    }

    pub fn attachment_hashes(
        &self,
        org: OrgId,
    ) -> TransitionOutcome<std::collections::HashSet<String>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT DISTINCT sha256 FROM attachments
                  WHERE org_id = ?1 AND sha256 <> ''",
            )?;
            let rows = statement.query_map(params![text_org], |row| row.get::<_, String>(0))?;
            let mut hashes = std::collections::HashSet::new();
            for row in rows {
                hashes.insert(row?);
            }
            Ok(hashes)
        })
    }
}

pub const LIMIT_SINCE: u32 = 1000;

pub type PendingAttachmentUpload = (OrgId, AttachmentId, String, String, String);

fn human_message(recording: HumanRecording, author_id: String) -> HumanMessage {
    let reopened = recording.reopened;
    HumanMessage {
        message: recording.message,
        author_id,
        outbox: recording.output,
        transferred: recording.just_transferred,
        reopened,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageSince {
    pub rowid: u64,
    pub id: MessageId,
    pub org_id: OrgId,
    pub conversation_id: ConversationId,
    pub direction: Direction,
    pub role: Role,
    pub origin: Origin,
    pub author_name: Option<String>,
    pub text: String,
    pub attachments_json: String,
    pub external_id: Option<String>,
    pub created_at: i64,
}

fn since_row(row: &Row<'_>) -> rusqlite::Result<MessageSince> {
    let direction = match row.get::<_, String>(4)?.as_str() {
        "in" => Direction::Inbound,
        "out" => Direction::Outbound,
        another => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                format!("unknown direction: `{another}`").into(),
            ));
        }
    };
    let role = Role::from_text(&row.get::<_, String>(5)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let origin = Origin::from_text(&row.get::<_, String>(6)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(MessageSince {
        rowid: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
        id: column_id(row, 1)?,
        org_id: column_id(row, 2)?,
        conversation_id: column_id(row, 3)?,
        direction,
        role,
        origin,
        author_name: row.get(7)?,
        text: row.get(8)?,
        attachments_json: row.get(9)?,
        external_id: row.get(10)?,
        created_at: row.get(11)?,
    })
}

pub(crate) fn last_by_conversation_in(
    conn: &rusqlite::Connection,
    org: OrgId,
    ids: &[ConversationId],
) -> TransitionOutcome<std::collections::HashMap<ConversationId, ConversationLastMessage>> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let text_org = org.to_string();
    let values: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    let placeholders = (2..=values.len() + 1)
        .map(|position| format!("?{position}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT m.conversation_id, m.text, m.created_at, m.direction, m.role, m.origin,
                m.author_name, m.author_id, m.id
           FROM messages m
           JOIN (
                SELECT conversation_id, MAX(id) AS newest
                  FROM messages
                 WHERE org_id = ?1 AND conversation_id IN ({placeholders})
                 GROUP BY conversation_id
           ) last ON last.conversation_id = m.conversation_id AND last.newest = m.id
          WHERE m.org_id = ?1"
    );
    let mut parameters: Vec<rusqlite::types::Value> =
        vec![rusqlite::types::Value::Text(text_org.clone())];
    parameters.extend(values.into_iter().map(rusqlite::types::Value::Text));
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
        let direction = match row.get::<_, String>(3)?.as_str() {
            "in" => Direction::Inbound,
            "out" => Direction::Outbound,
            another => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    3,
                    rusqlite::types::Type::Text,
                    format!("unknown direction: `{another}`").into(),
                ));
            }
        };
        let role = Role::from_text(&row.get::<_, String>(4)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        let origin = Origin::from_text(&row.get::<_, String>(5)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                5,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        Ok((
            row.get::<_, String>(8)?,
            ConversationLastMessage {
                conversation_id: column_id(row, 0)?,
                text: row.get(1)?,
                created_at: row.get(2)?,
                direction,
                role,
                origin,
                author_name: row.get(6)?,
                author_id: row.get(7)?,
                media: None,
            },
        ))
    })?;
    let mut latest = std::collections::HashMap::new();
    let mut message_conversations = Vec::new();
    for row in rows {
        let (message_id, message) = row?;
        message_conversations.push((message_id, message.conversation_id));
        latest.insert(message.conversation_id, message);
    }
    let message_ids: Vec<String> = message_conversations
        .iter()
        .map(|(message_id, _)| message_id.clone())
        .collect();
    if !message_ids.is_empty() {
        let list = serde_json::to_string(&message_ids).map_err(|error| {
            StoreError::Internal(format!("message list does not serialize: {error}"))
        })?;
        let mut statement = conn.prepare(
            "SELECT a.message_id, a.kind, a.duration_ms, a.name, a.transcription_text, a.mime
               FROM attachments a
              WHERE a.org_id = ?1
                AND a.message_id IN (SELECT value FROM json_each(?2))
                AND a.id = (SELECT b.id FROM attachments b
                             WHERE b.org_id = a.org_id AND b.message_id = a.message_id
                             ORDER BY b.created_at, b.id LIMIT 1)",
        )?;
        let rows = statement.query_map(params![&text_org, &list], |row| {
            let stored: String = row.get(1)?;
            let mime: String = row.get(5)?;
            Ok((
                row.get::<_, String>(0)?,
                ConversationLastMedia {
                    kind: crate::model::effective_media_kind(&stored, &mime),
                    duration_ms: row.get(2)?,
                    name: row.get(3)?,
                    transcription: row.get(4)?,
                },
            ))
        })?;
        let mut media_by_message = std::collections::HashMap::new();
        for row in rows {
            let (message_id, media) = row?;
            media_by_message.insert(message_id, media);
        }
        for (message_id, conversation_id) in message_conversations {
            if let Some(media) = media_by_message.remove(&message_id)
                && let Some(message) = latest.get_mut(&conversation_id)
            {
                message.media = Some(media);
            }
        }
    }
    Ok(latest)
}

pub(crate) fn row(row: &Row<'_>) -> rusqlite::Result<Message> {
    let direction = match row.get::<_, String>(3)?.as_str() {
        "in" => Direction::Inbound,
        "out" => Direction::Outbound,
        another => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                format!("unknown direction: `{another}`").into(),
            ));
        }
    };
    let role = Role::from_text(&row.get::<_, String>(4)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(error))
    })?;
    let origin = Origin::from_text(&row.get::<_, String>(10)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(10, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(Message {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        conversation_id: column_id(row, 2)?,
        direction,
        role,
        origin,
        author_name: row.get(11)?,
        text: row.get(5)?,
        attachments_json: row.get(6)?,
        external_id: row.get(7)?,
        turn_id: id_optional::<TurnId>(row, 8)?,
        created_at: row.get(9)?,
    })
}

pub(crate) fn attachment_row(row: &Row<'_>) -> rusqlite::Result<AttachmentRecord> {
    let mime: String = row.get(3)?;
    let stored_kind: String = row.get(12)?;
    let kind = crate::model::effective_media_kind(&stored_kind, &mime);
    Ok(AttachmentRecord {
        id: column_id(row, 0)?,
        message_id: column_id(row, 1)?,
        name: row.get(2)?,
        mime,
        size_bytes: row.get::<_, i64>(4)?.max(0) as u64,
        sha256: row.get(5)?,
        blob_path: row.get(6)?,
        extraction_status: row.get(7)?,
        extracted_text: row.get(8)?,
        stored_at: row.get(9)?,
        media_state: row.get(10)?,
        media_reason: row.get(11)?,
        kind,
        voice: row.get(13)?,
        forwarded: row.get(14)?,
        dangerous: row.get(15)?,
        duration_ms: row.get(16)?,
        extraction_reason: row.get(17)?,
        extraction_truncated: row.get(18)?,
        transcription_status: row.get(19)?,
        transcription_text: row.get(20)?,
        transcription_language: row.get(21)?,
        transcription_model: row.get(22)?,
        transcription_cost_micros: row.get(23)?,
        download_origin: row.get(24)?,
        download_attempts: row.get(25)?,
        download_next_attempt_at: row.get(26)?,
        lease_kind: row.get(27)?,
        lease_owner: row.get(28)?,
        lease_until: row.get(29)?,
        created_at: row.get(30)?,
        declared_size: row
            .get::<_, Option<i64>>(31)?
            .map(|value| value.max(0) as u64),
    })
}

pub(crate) fn insert_channel_attachment(
    conn: &rusqlite::Connection,
    org: &str,
    message_id: &str,
    attachment: &NewChannelAttachment,
    download_origin: Option<&str>,
    metadata: Option<&PendingMediaMetadata>,
    now: i64,
) -> TransitionOutcome<String> {
    if attachment.sha256.is_empty() && attachment.blob_path.is_empty() {
        let kind = metadata
            .map(|metadata| metadata.kind.as_str())
            .unwrap_or_else(|| crate::model::media_kind_from_mime(&attachment.mime));
        insert_attachment_row(
            conn,
            AttachmentInsert {
                org,
                message_id,
                name: &attachment.name,
                mime: &attachment.mime,
                size_bytes: 0,
                sha256: "",
                blob_path: "",
                extracted_text: None,
                extraction_status: attachment.extraction_status,
                stored_at: None,
                media_state: "pending",
                kind,
                transcription_status: crate::model::TRANSCRIPTION_STATUS_NONE,
                download_origin,
                declared_size: metadata.and_then(|metadata| metadata.declared_size),
                voice: metadata.is_some_and(|metadata| metadata.voice),
                forwarded: metadata.is_some_and(|metadata| metadata.forwarded),
                duration_ms: metadata.and_then(|metadata| metadata.duration_ms),
                now,
            },
        )
    } else {
        let kind = crate::model::media_kind_from_mime(&attachment.mime);
        insert_attachment_row(
            conn,
            AttachmentInsert {
                org,
                message_id,
                name: &attachment.name,
                mime: &attachment.mime,
                size_bytes: attachment.size_bytes,
                sha256: &attachment.sha256,
                blob_path: &attachment.blob_path,
                extracted_text: attachment.extracted_text.as_deref(),
                extraction_status: attachment.extraction_status,
                stored_at: attachment.stored_at,
                media_state: "ready",
                kind,
                transcription_status: if kind == crate::model::MEDIA_KIND_AUDIO {
                    crate::model::TRANSCRIPTION_STATUS_PENDING
                } else {
                    crate::model::TRANSCRIPTION_STATUS_NONE
                },
                download_origin: None,
                declared_size: None,
                voice: false,
                forwarded: false,
                duration_ms: None,
                now,
            },
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_pending_attachment(
    conn: &rusqlite::Connection,
    org: &str,
    message_id: &str,
    name: &str,
    mime: &str,
    download_origin: Option<&str>,
    metadata: Option<&PendingMediaMetadata>,
    now: i64,
) -> TransitionOutcome<String> {
    let kind = metadata
        .map(|metadata| metadata.kind.as_str())
        .unwrap_or_else(|| crate::model::media_kind_from_mime(mime));
    insert_attachment_row(
        conn,
        AttachmentInsert {
            org,
            message_id,
            name,
            mime,
            size_bytes: 0,
            sha256: "",
            blob_path: "",
            extracted_text: None,
            extraction_status: "pending",
            stored_at: None,
            media_state: "pending",
            kind,
            transcription_status: crate::model::TRANSCRIPTION_STATUS_NONE,
            download_origin,
            declared_size: metadata.and_then(|metadata| metadata.declared_size),
            voice: metadata.is_some_and(|metadata| metadata.voice),
            forwarded: metadata.is_some_and(|metadata| metadata.forwarded),
            duration_ms: metadata.and_then(|metadata| metadata.duration_ms),
            now,
        },
    )
}

#[allow(clippy::too_many_arguments)]
struct AttachmentInsert<'a> {
    org: &'a str,
    message_id: &'a str,
    name: &'a str,
    mime: &'a str,
    size_bytes: u64,
    sha256: &'a str,
    blob_path: &'a str,
    extracted_text: Option<&'a str>,
    extraction_status: &'a str,
    stored_at: Option<i64>,
    media_state: &'a str,
    kind: &'a str,
    transcription_status: &'a str,
    download_origin: Option<&'a str>,
    declared_size: Option<u64>,
    voice: bool,
    forwarded: bool,
    duration_ms: Option<i64>,
    now: i64,
}

fn insert_attachment_row(
    conn: &rusqlite::Connection,
    insert: AttachmentInsert<'_>,
) -> TransitionOutcome<String> {
    let attachment_id = AttachmentId::generate().to_string();
    conn.execute(
        "INSERT INTO attachments
            (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path,
             extracted_text, extraction_status, created_at, stored_at,
             media_state, kind, transcription_status, download_origin,
             declared_size, voice, forwarded, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        params![
            &attachment_id,
            insert.org,
            insert.message_id,
            insert.name,
            insert.mime,
            i64::try_from(insert.size_bytes).unwrap_or(i64::MAX),
            insert.sha256,
            insert.blob_path,
            insert.extracted_text,
            insert.extraction_status,
            insert.now,
            insert.stored_at,
            insert.media_state,
            insert.kind,
            insert.transcription_status,
            insert.download_origin,
            insert
                .declared_size
                .map(|value| i64::try_from(value).unwrap_or(i64::MAX)),
            insert.voice,
            insert.forwarded,
            insert.duration_ms
        ],
    )
    .map_err(StoreError::from)?;
    Ok(attachment_id)
}

pub(crate) struct ReopenWrite<'a> {
    pub org: &'a str,
    pub conversation: &'a str,
    pub direction: Direction,
    pub role: Role,
    pub origin: Origin,
    pub turn_id: Option<&'a str>,
    pub message_id: &'a str,
    pub now: i64,
}

pub(crate) fn reopen_for_message(
    conn: &rusqlite::Connection,
    write: &ReopenWrite<'_>,
) -> TransitionOutcome<bool> {
    let outcome = match (write.direction, write.role, write.origin) {
        (Direction::Inbound, Role::User, _) => reopen_conversation_conn(
            conn,
            write.org,
            write.conversation,
            ReopenSource::Customer {
                message_id: Some(write.message_id),
            },
            write.now,
            true,
        )?,
        (Direction::Outbound, Role::Assistant, Origin::Agent) => {
            let agent: Option<String> = conn
                .query_row(
                    "SELECT agent_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![write.org, write.conversation],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(agent) = agent else {
                return Ok(false);
            };
            let same_turn_close = match write.turn_id {
                Some(turn) => {
                    closed_by_same_turn(conn, write.org, write.conversation, &agent, turn)?
                }
                None => false,
            };
            if same_turn_close {
                return Ok(false);
            }
            reopen_conversation_conn(
                conn,
                write.org,
                write.conversation,
                ReopenSource::Agent {
                    agent: &agent,
                    turn_id: write.turn_id,
                    message_id: Some(write.message_id),
                },
                write.now,
                true,
            )?
        }
        _ => return Ok(false),
    };
    Ok(matches!(outcome, ReopenOutcome::Reopened { .. }))
}

fn closed_by_same_turn(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    agent: &str,
    turn_id: &str,
) -> TransitionOutcome<bool> {
    let started_at: Option<i64> = conn
        .query_row(
            "SELECT started_at FROM turns
              WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3",
            params![org, conversation, turn_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(started_at) = started_at else {
        return Ok(false);
    };
    let closes: i64 = conn
        .query_row(
            "SELECT count(*) FROM audit_log
              WHERE org_id = ?1 AND entity = 'conversation' AND entity_id = ?2
                AND action = 'close' AND actor_kind = 'system' AND actor_id = ?3
                AND created_at >= ?4",
            params![org, conversation, agent, started_at],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    Ok(closes > 0)
}

fn link_outbox_file_attachments(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    turn: &str,
    message: &str,
    now: i64,
) -> TransitionOutcome<Vec<String>> {
    let rows = {
        let mut statement = conn.prepare(
            "SELECT payload_json FROM outbox
              WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3
                AND kind = 'file' AND message_id IS NULL
              ORDER BY created_at, id",
        )?;
        let rows = statement.query_map(params![org, conversation, turn], |row| {
            row.get::<_, String>(0)
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut ids = Vec::with_capacity(rows.len());
    for payload in rows {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&payload) else {
            continue;
        };
        let Some(name) = value.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(mime) = value.get("mime").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(sha256) = value.get("sha256").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(blob_path) = value.get("blob_ref").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(size_bytes) = value.get("size_bytes").and_then(serde_json::Value::as_u64) else {
            continue;
        };
        let attachment_id = AttachmentId::generate().to_string();
        conn.execute(
            "INSERT INTO attachments
                (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path,
                 extracted_text, extraction_status, created_at, stored_at, kind)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, 'skipped', ?9, NULL, ?10)",
            params![
                &attachment_id,
                org,
                message,
                name,
                mime,
                i64::try_from(size_bytes).unwrap_or(i64::MAX),
                sha256,
                blob_path,
                now,
                crate::model::media_kind_from_mime(mime)
            ],
        )
        .map_err(StoreError::from)?;
        ids.push(attachment_id);
    }
    Ok(ids)
}

fn require_turn_in_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    turn: &str,
) -> TransitionOutcome<()> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM turns
              WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3",
            params![org, conversation, turn],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    match found {
        Some(_) => Ok(()),
        None => Err(StoreError::Domain(poph_types::DomainError::NotFound {
            entity: "turn",
            id: turn.to_owned(),
        })),
    }
}

fn attach_turn_refs(
    conn: &rusqlite::Connection,
    org: &str,
    turn: &str,
    conversation: &str,
    message: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let Some(chat) = conversation_chat(conn, org, conversation)? else {
        return Ok(());
    };
    let rows = {
        let mut statement = conn.prepare(
            "SELECT seq, external_message_id FROM outbox
              WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3
                AND external_message_id IS NOT NULL AND external_message_id <> ''
              ORDER BY seq",
        )?;
        let rows = statement.query_map(params![org, conversation, turn], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let (alias, remote) = latest_chat_jid(conn, org, &chat.integration_id, &chat.chat_key)?;
    for (seq, external_id) in rows {
        write_channel_ref(
            conn,
            NewChannelRef {
                org,
                integration_id: &chat.integration_id,
                chat_key: &chat.chat_key,
                chat_alias: alias.as_deref(),
                external_id: &external_id,
                conversation_id: conversation,
                message_id: message,
                remote_jid: remote.as_deref(),
                from_me: true,
                participant: None,
                part_seq: u32::try_from(seq.max(0)).unwrap_or(0),
                now,
            },
        )?;
    }
    Ok(())
}
