use poph_types::{
    AuditId, ConversationId, DepartmentId, InboxId, IntegrationId, OrgId, OutboxId, TurnId,
};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    AttachmentRecord, ChannelIntegration, DeviceMedia, Direction, InboxItem, Message,
    NewChannelInboxItem, NewDeviceMessage, NewInboxItem, NewInboxItemWithMessage, NewOutboxItem,
    Origin, OutboxItem, OutboxState, PendingMediaMetadata, Received, ReceivedFromDevice,
    ReceivedWithMessage, Role,
};
use crate::repos::conversations::{
    AUTO_REOPEN_CHANNELS, ReopenOutcome, ReopenSource, reopen_conversation_conn, write_name_client,
};
use crate::repos::messages::Messages;
use crate::repos::org_events::{MessageEvent, publish_conversation, publish_message};
use crate::repos::reactions::{
    NewChannelRef, channel_event_meta, conversation_chat, latest_chat_jid, write_channel_ref,
};
use crate::repos::replies::insert_inbound_conn;
use crate::repos::{
    InboundContact, InboundReply, column_id, ensure_no_assistant_anchor, record_inbound,
};
use poph_types::MessageId;

const COLUMNS_ENTRY: &str = "id, org_id, integration_id, external_message_id, payload_json,
    received_at, processed_at, attempts, last_error";

pub(crate) const COLUMNS_OUTPUT: &str =
    "id, org_id, conversation_id, turn_id, seq, kind, payload_json, state, attempts, last_error,
     created_at, sent_at";

pub const AWAITING_CONFIRMATION_PREFIX: &str = "awaiting WhatsApp confirmation until ";

pub fn awaiting_confirmation_marker(deadline_ms: i64) -> String {
    format!("{AWAITING_CONFIRMATION_PREFIX}{deadline_ms}")
}

pub fn awaiting_confirmation_deadline(last_error: Option<&str>) -> Option<i64> {
    last_error
        .and_then(|text| text.strip_prefix(AWAITING_CONFIRMATION_PREFIX))
        .and_then(|value| value.trim().parse::<i64>().ok())
}

pub fn awaits_confirmation(last_error: Option<&str>) -> bool {
    last_error.is_some_and(|text| text.starts_with(AWAITING_CONFIRMATION_PREFIX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxLane {
    Text,
    Media,
}

pub(crate) fn new_output_item(
    id: OutboxId,
    org: OrgId,
    fresh: NewOutboxItem,
    created_at: i64,
) -> OutboxItem {
    OutboxItem {
        id,
        org_id: org,
        conversation_id: fresh.conversation_id,
        turn_id: fresh.turn_id,
        seq: fresh.seq,
        kind: fresh.kind,
        content_json: fresh.content_json,
        state: OutboxState::Pending,
        attempts: 0,
        last_error: None,
        created_at,
        sent_at: None,
    }
}

pub struct Inbox<'a>(pub(crate) &'a Store);

impl Inbox<'_> {
    pub fn receive(
        &self,
        org: OrgId,
        fresh: NewInboxItem,
    ) -> TransitionOutcome<(Received, InboxItem)> {
        let id = InboxId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let NewInboxItem {
            integration_id,
            external_id,
            event_json,
        } = fresh;
        let text_integration = integration_id.to_string();
        self.0.write(move |conn| {
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO inbox
                        (id, org_id, integration_id, external_message_id, payload_json,
                         received_at, processed_at, attempts, last_error)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, NULL)",
                    params![
                        id.to_string(),
                        &text_org,
                        &text_integration,
                        &external_id,
                        &event_json,
                        now
                    ],
                )
                .map_err(StoreError::from)?;

            if inseriu == 0 {
                let existing = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_ENTRY} FROM inbox
                              WHERE integration_id = ?1 AND external_message_id = ?2"
                        ),
                        params![&text_integration, &external_id],
                        entry_row,
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return match existing {
                    Some(item) => Ok((Received::Duplicate, item)),
                    None => Err(StoreError::Internal(
                        "inbox insert ignored, but the original was not found".to_owned(),
                    )),
                };
            }

            Ok((
                Received::New,
                InboxItem {
                    id,
                    org_id: org,
                    integration_id,
                    external_id,
                    event_json,
                    received_at: now,
                    processed_at: None,
                    attempts: 0,
                    last_error: None,
                },
            ))
        })
    }

    pub fn mark_processed(
        &self,
        org: OrgId,
        id: InboxId,
        error: Option<&str>,
    ) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let error = error.map(str::to_owned);
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE inbox
                    SET processed_at = ?3, attempts = attempts + 1, last_error = ?4
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, now, error],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn receive_with_message(
        &self,
        org: OrgId,
        fresh: NewInboxItemWithMessage,
    ) -> TransitionOutcome<ReceivedWithMessage> {
        self.receive_with_message_and_reply(org, fresh, None)
    }

    pub fn receive_with_message_and_reply(
        &self,
        org: OrgId,
        fresh: NewInboxItemWithMessage,
        reply: Option<InboundReply>,
    ) -> TransitionOutcome<ReceivedWithMessage> {
        let id = InboxId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let NewInboxItemWithMessage {
            integration_id,
            external_id,
            event_json,
            conversation_id,
            message_id,
            text,
            attachments_json,
        } = fresh;
        let text_integration = integration_id.to_string();
        let text_conversation = conversation_id.to_string();
        self.0.write(move |conn| {
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO inbox
                        (id, org_id, integration_id, external_message_id, payload_json,
                         received_at, processed_at, attempts, last_error)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 0, NULL)",
                    params![
                        id.to_string(),
                        &text_org,
                        &text_integration,
                        &external_id,
                        &event_json,
                        now
                    ],
                )
                .map_err(StoreError::from)?;

            conn.execute(
                "INSERT OR IGNORE INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at)
                 VALUES (?1, ?2, ?3, 'in', ?4, ?5, ?6, ?7, NULL, ?8)",
                params![
                    message_id.to_string(),
                    &text_org,
                    &text_conversation,
                    Role::User.as_text(),
                    &text,
                    &attachments_json,
                    &external_id,
                    now
                ],
            )
            .map_err(StoreError::from)?;

            let message = conn
                .query_row(
                    "SELECT id, org_id, conversation_id, direction, role, text, attachments_json,
                            external_id, turn_id, created_at, origin, author_name
                       FROM messages
                      WHERE org_id = ?1 AND conversation_id = ?2 AND external_id = ?3",
                    params![&text_org, &text_conversation, &external_id],
                    crate::repos::messages::row,
                )
                .optional()
                .map_err(StoreError::from)?
                .ok_or_else(|| {
                    StoreError::Internal(
                        "newly written message not found in the same transaction".to_owned(),
                    )
                })?;

            if inseriu == 0 {
                let existing = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_ENTRY} FROM inbox
                              WHERE integration_id = ?1 AND external_message_id = ?2"
                        ),
                        params![&text_integration, &external_id],
                        entry_row,
                    )
                    .optional()
                    .map_err(StoreError::from)?
                    .ok_or_else(|| {
                        StoreError::Internal(
                            "inbox insert ignored, but the original was not found".to_owned(),
                        )
                    })?;
                return Ok(ReceivedWithMessage {
                    situation: Received::Duplicate,
                    item: existing,
                    message,
                });
            }

            store_inbound_reply(
                conn,
                &text_org,
                &text_conversation,
                &message_id.to_string(),
                reply.as_ref(),
                now,
            );

            publish_message(
                conn,
                &text_org,
                MessageEvent {
                    conversation: &text_conversation,
                    message: &message.id.to_string(),
                    direction: message.direction.as_text(),
                    role: message.role.as_text(),
                    origin: message.origin.as_text(),
                    author_id: None,
                },
                now,
            )?;

            Ok(ReceivedWithMessage {
                situation: Received::New,
                item: InboxItem {
                    id,
                    org_id: org,
                    integration_id,
                    external_id,
                    event_json,
                    received_at: now,
                    processed_at: None,
                    attempts: 0,
                    last_error: None,
                },
                message,
            })
        })
    }

    pub fn count_pending(&self, org: OrgId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM inbox WHERE org_id = ?1 AND processed_at IS NULL",
                params![text_org],
                |row| row.get::<_, i64>(0),
            )
            .map(|total| total.max(0) as u64)
            .map_err(StoreError::from)
        })
    }

    pub fn list_pending(&self, org: OrgId, limit: u32) -> TransitionOutcome<Vec<InboxItem>> {
        self.list(org, limit, true)
    }

    pub fn list_opens(&self, org: OrgId, limit: u32) -> TransitionOutcome<Vec<InboxItem>> {
        self.list(org, limit, false)
    }

    fn list(&self, org: OrgId, limit: u32, so_vencidos: bool) -> TransitionOutcome<Vec<InboxItem>> {
        let text_org = org.to_string();
        let limit = i64::from(limit.clamp(1, 1000));
        let now = self.0.now();
        let filter_by = i64::from(so_vencidos);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_ENTRY} FROM inbox
                  WHERE org_id = ?1 AND processed_at IS NULL
                    AND (?3 = 0 OR next_attempt_at IS NULL OR next_attempt_at <= ?4)
                  ORDER BY received_at, id LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![text_org, limit, filter_by, now], entry_row)?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row?);
            }
            Ok(items)
        })
    }

    pub fn adiar(
        &self,
        org: OrgId,
        ids: &[InboxId],
        next_at: i64,
        error: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let texts: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let error = error.to_owned();
        self.0.write(move |conn| {
            for text_id in &texts {
                conn.execute(
                    "UPDATE inbox
                        SET attempts = attempts + 1, next_attempt_at = ?3, last_error = ?4
                      WHERE org_id = ?1 AND id = ?2 AND processed_at IS NULL",
                    params![text_org, text_id, next_at, error],
                )
                .map_err(StoreError::from)?;
            }
            Ok(())
        })
    }

    pub fn postpone(
        &self,
        org: OrgId,
        ids: &[InboxId],
        next_at: i64,
        error: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let texts: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let error = error.to_owned();
        self.0.write(move |conn| {
            for text_id in &texts {
                conn.execute(
                    "UPDATE inbox
                        SET next_attempt_at = ?3, last_error = ?4
                      WHERE org_id = ?1 AND id = ?2 AND processed_at IS NULL",
                    params![text_org, text_id, next_at, error],
                )
                .map_err(StoreError::from)?;
            }
            Ok(())
        })
    }

    pub fn attempts(&self, org: OrgId, ids: &[InboxId]) -> TransitionOutcome<Vec<u32>> {
        let mut total = Vec::with_capacity(ids.len());
        for id in ids {
            total.push(self.get(org, *id)?.attempts);
        }
        Ok(total)
    }

    pub fn get(&self, org: OrgId, id: InboxId) -> TransitionOutcome<InboxItem> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS_ENTRY} FROM inbox WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                entry_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "inbox item", &id.to_string())
    }
}

pub struct Outbox<'a>(pub(crate) &'a Store);

impl Outbox<'_> {
    pub fn count_turn(&self, org: OrgId, turn: TurnId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        let text_turn = turn.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM outbox WHERE org_id = ?1 AND turn_id = ?2",
                params![text_org, text_turn],
                |row| row.get::<_, i64>(0),
            )
            .map(|total| total.max(0) as u64)
            .map_err(StoreError::from)
        })
    }

    pub fn enqueue(
        &self,
        org: OrgId,
        fresh: NewOutboxItem,
    ) -> TransitionOutcome<(bool, OutboxItem)> {
        let id = OutboxId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let NewOutboxItem {
            conversation_id,
            turn_id,
            seq,
            kind,
            content_json,
        } = fresh;
        let text_turn = turn_id.to_string();
        self.0.write(move |conn| {
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO outbox
                        (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                         attempts, last_error, created_at, sent_at, message_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, ?8, NULL, NULL)",
                    params![
                        id.to_string(),
                        &text_org,
                        conversation_id.to_string(),
                        &text_turn,
                        i64::from(seq),
                        kind,
                        &content_json,
                        now
                    ],
                )
                .map_err(StoreError::from)?;

            if inseriu == 0 {
                let existing = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_OUTPUT} FROM outbox WHERE turn_id = ?1 AND seq = ?2"
                        ),
                        params![&text_turn, i64::from(seq)],
                        output_row,
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                return match existing {
                    Some(item) => Ok((false, item)),
                    None => Err(StoreError::Internal(
                        "outbox insert ignored, but the original was not found".to_owned(),
                    )),
                };
            }

            Ok((
                true,
                new_output_item(
                    id,
                    org,
                    NewOutboxItem {
                        conversation_id,
                        turn_id,
                        seq,
                        kind,
                        content_json,
                    },
                    now,
                ),
            ))
        })
    }

    pub fn change_state(
        &self,
        org: OrgId,
        id: OutboxId,
        state: OutboxState,
        error: Option<&str>,
    ) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let error = error.map(str::to_owned);
        let sent = matches!(state, OutboxState::Sent).then_some(now);
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE outbox
                    SET state = ?3, attempts = attempts + 1, last_error = ?4,
                        sent_at = COALESCE(?5, sent_at)
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, state.as_text(), error, sent],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn start_send(&self, org: OrgId, id: OutboxId) -> TransitionOutcome<u32> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            let attempts = conn
                .query_row(
                    "UPDATE outbox
                        SET state = 'sending', attempts = attempts + 1, last_error = NULL
                      WHERE org_id = ?1 AND id = ?2 AND state IN ('pending', 'sending')
                      RETURNING attempts",
                    params![text_org, text_id],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(StoreError::from)?
                .ok_or_else(|| {
                    StoreError::Internal(format!(
                        "outbox item `{text_id}` was not waiting to be sent"
                    ))
                })?;
            Ok(attempts.max(0) as u32)
        })
    }

    pub fn confirm_send(&self, org: OrgId, id: OutboxId) -> TransitionOutcome<()> {
        self.confirm_send_with_id(org, id, None)
    }

    pub fn confirm_send_with_id(
        &self,
        org: OrgId,
        id: OutboxId,
        external_id: Option<&str>,
    ) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let external_id = external_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE outbox
                    SET state = 'sent', sent_at = ?3, last_error = NULL,
                        external_message_id = COALESCE(?4, external_message_id)
                  WHERE org_id = ?1 AND id = ?2",
                params![&text_org, &text_id, now, external_id.as_deref()],
            )
            .map_err(StoreError::from)?;
            link_confirmed_outbox(conn, &text_org, &text_id, external_id.as_deref(), now)
        })
    }

    pub fn fail_send(
        &self,
        org: OrgId,
        id: OutboxId,
        reason: &str,
        definitivo: bool,
    ) -> TransitionOutcome<()> {
        let state = if definitivo {
            OutboxState::Failed
        } else {
            OutboxState::Sending
        };
        let text_org = org.to_string();
        let text_id = id.to_string();
        let reason = reason.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE outbox SET state = ?3, last_error = ?4 WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, state.as_text(), reason],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn count_by_state(&self, org: OrgId, state: OutboxState) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM outbox WHERE org_id = ?1 AND state = ?2",
                params![text_org, state.as_text()],
                |row| row.get::<_, i64>(0),
            )
            .map(|total| total.max(0) as u64)
            .map_err(StoreError::from)
        })
    }

    pub fn list_pending(&self, org: OrgId, limit: u32) -> TransitionOutcome<Vec<OutboxItem>> {
        self.list_pending_matching(org, "kind IN ('text', 'file', 'presence')", limit)
    }

    pub fn list_pending_lane(
        &self,
        org: OrgId,
        lane: OutboxLane,
        limit: u32,
    ) -> TransitionOutcome<Vec<OutboxItem>> {
        match lane {
            OutboxLane::Text => {
                self.list_pending_matching(org, "kind IN ('text', 'presence')", limit)
            }
            OutboxLane::Media => self.list_pending_matching(org, "kind = 'file'", limit),
        }
    }

    fn list_pending_matching(
        &self,
        org: OrgId,
        kind_filter: &'static str,
        limit: u32,
    ) -> TransitionOutcome<Vec<OutboxItem>> {
        let text_org = org.to_string();
        let limit = i64::from(limit.clamp(1, 1000));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_OUTPUT} FROM outbox
                  WHERE org_id = ?1 AND state IN ('pending', 'sending')
                    AND {kind_filter}
                  ORDER BY created_at, rowid LIMIT ?2"
            ))?;
            let rows = statement.query_map(params![text_org, limit], output_row)?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row?);
            }
            Ok(items)
        })
    }

    pub fn blocked_by_earlier(&self, org: OrgId, id: OutboxId) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM outbox e, outbox o
                     WHERE o.org_id = ?1 AND o.id = ?2
                       AND e.org_id = o.org_id
                       AND e.conversation_id = o.conversation_id
                       AND e.id <> o.id
                       AND e.state IN ('pending', 'sending')
                       AND (e.created_at < o.created_at
                            OR (e.created_at = o.created_at AND e.rowid < o.rowid))
                 )",
                params![text_org, text_id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn mark_awaiting_confirmation(
        &self,
        org: OrgId,
        id: OutboxId,
        deadline_ms: i64,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let marker = awaiting_confirmation_marker(deadline_ms);
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE outbox SET last_error = ?3
                  WHERE org_id = ?1 AND id = ?2 AND state = 'sending'",
                params![text_org, text_id, marker],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn fail_unconfirmed(
        &self,
        org: OrgId,
        id: OutboxId,
        reason: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let reason = reason.to_owned();
        let marker_filter = format!("{AWAITING_CONFIRMATION_PREFIX}%");
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE outbox SET state = 'failed', last_error = ?3
                  WHERE org_id = ?1 AND id = ?2 AND state = 'sending' AND last_error LIKE ?4",
                params![text_org, text_id, reason, marker_filter],
            )
            .map(|changed| changed > 0)
            .map_err(StoreError::from)
        })
    }

    pub fn external_id(&self, org: OrgId, id: OutboxId) -> TransitionOutcome<Option<String>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT external_message_id FROM outbox WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map(|value| value.flatten())
            .map_err(StoreError::from)
        })
    }

    pub fn sent_with_external_id(
        &self,
        org: OrgId,
        integration: IntegrationId,
        external_id: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let external_id = external_id.trim().to_owned();
        self.0.read(move |conn| {
            let finding: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM outbox o
                       JOIN conversations c
                         ON c.org_id = o.org_id AND c.id = o.conversation_id
                      WHERE o.org_id = ?1 AND c.integration_id = ?2
                        AND o.external_message_id = ?3
                      LIMIT 1",
                    params![text_org, text_integration, external_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            Ok(finding.is_some())
        })
    }

    pub fn list_files_of_conversation(
        &self,
        org: OrgId,
        conversation: ConversationId,
        limit: u32,
    ) -> TransitionOutcome<Vec<OutboxItem>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let limit = i64::from(limit.clamp(1, 1000));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_OUTPUT} FROM outbox
                  WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'file'
                  ORDER BY created_at, id LIMIT ?3"
            ))?;
            let rows =
                statement.query_map(params![text_org, text_conversation, limit], output_row)?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row?);
            }
            Ok(items)
        })
    }

    pub fn get(&self, org: OrgId, id: OutboxId) -> TransitionOutcome<OutboxItem> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let located = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS_OUTPUT} FROM outbox WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                output_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(located, "outbox item", &id.to_string())
    }

    pub fn citation_message_id(
        &self,
        org: OrgId,
        id: OutboxId,
    ) -> TransitionOutcome<Option<MessageId>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            let found: Option<(Option<String>, bool)> = conn
                .query_row(
                    "SELECT COALESCE(
                                o.message_id,
                                (SELECT m.id FROM messages m
                                  WHERE m.org_id = o.org_id
                                    AND m.conversation_id = o.conversation_id
                                    AND m.turn_id = o.turn_id
                                    AND m.direction = 'out'
                                  ORDER BY m.created_at, m.id
                                  LIMIT 1)
                            ),
                            NOT EXISTS (
                                SELECT 1 FROM outbox earlier
                                 WHERE earlier.org_id = o.org_id
                                   AND earlier.conversation_id = o.conversation_id
                                   AND earlier.turn_id = o.turn_id
                                   AND earlier.id <> o.id
                                   AND (earlier.seq < o.seq
                                        OR (earlier.seq = o.seq
                                            AND (earlier.created_at < o.created_at
                                                 OR (earlier.created_at = o.created_at
                                                     AND earlier.rowid < o.rowid))))
                            )
                       FROM outbox o
                      WHERE o.org_id = ?1 AND o.id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, bool>(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((message_id, first)) = found else {
                return Ok(None);
            };
            if !first {
                return Ok(None);
            }
            let Some(message_id) = message_id.filter(|value| !value.trim().is_empty()) else {
                return Ok(None);
            };
            message_id.parse::<MessageId>().map(Some).map_err(|error| {
                StoreError::Internal(format!("invalid message id in the outbox: {error:?}"))
            })
        })
    }
}

fn link_confirmed_outbox(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    external_id: Option<&str>,
    now: i64,
) -> TransitionOutcome<()> {
    let Some(external_id) = external_id else {
        return Ok(());
    };
    let stored = conn
        .query_row(
            "SELECT message_id, conversation_id, seq, turn_id FROM outbox
              WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((stored_message, conversation, seq, turn)) = stored else {
        return Ok(());
    };
    let needs_link = stored_message.is_none();
    let message = match stored_message {
        Some(message) => Some(message),
        None => message_of_turn(conn, org, &conversation, &turn)?,
    };
    let Some(message) = message else {
        return Ok(());
    };
    if needs_link {
        conn.execute(
            "UPDATE outbox SET message_id = ?3
              WHERE org_id = ?1 AND id = ?2 AND message_id IS NULL",
            params![org, id, &message],
        )
        .map_err(StoreError::from)?;
    }
    let Some(chat) = conversation_chat(conn, org, &conversation)? else {
        return Ok(());
    };
    let (alias, remote) = latest_chat_jid(conn, org, &chat.integration_id, &chat.chat_key)?;
    write_channel_ref(
        conn,
        NewChannelRef {
            org,
            integration_id: &chat.integration_id,
            chat_key: &chat.chat_key,
            chat_alias: alias.as_deref(),
            external_id,
            conversation_id: &conversation,
            message_id: &message,
            remote_jid: remote.as_deref(),
            from_me: true,
            participant: None,
            part_seq: u32::try_from(seq.max(0)).unwrap_or(0),
            now,
        },
    )?;
    Ok(())
}

fn confirm_awaiting_outbox_in(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    external_id: &str,
    now: i64,
) -> TransitionOutcome<bool> {
    let external_id = external_id.trim();
    if external_id.is_empty() {
        return Ok(false);
    }
    let marker_filter = format!("{AWAITING_CONFIRMATION_PREFIX}%");
    let changed = conn
        .execute(
            "UPDATE outbox
                SET state = 'sent', sent_at = ?3, last_error = NULL,
                    external_message_id = COALESCE(?4, external_message_id)
              WHERE org_id = ?1 AND id = ?2 AND state = 'sending' AND last_error LIKE ?5",
            params![org, id, now, external_id, marker_filter],
        )
        .map_err(StoreError::from)?;
    if changed == 0 {
        return Ok(false);
    }
    link_confirmed_outbox(conn, org, id, Some(external_id), now)?;
    Ok(true)
}

fn entry_row(row: &Row<'_>) -> rusqlite::Result<InboxItem> {
    Ok(InboxItem {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        integration_id: column_id::<IntegrationId>(row, 2)?,
        external_id: row.get(3)?,
        event_json: row.get(4)?,
        received_at: row.get(5)?,
        processed_at: row.get(6)?,
        attempts: row.get::<_, u32>(7)?,
        last_error: row.get(8)?,
    })
}

pub(crate) fn output_row(row: &Row<'_>) -> rusqlite::Result<OutboxItem> {
    Ok(OutboxItem {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        conversation_id: column_id::<ConversationId>(row, 2)?,
        turn_id: column_id::<TurnId>(row, 3)?,
        seq: row.get::<_, u32>(4)?,
        kind: row.get(5)?,
        content_json: row.get(6)?,
        state: OutboxState::from_text(&row.get::<_, String>(7)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                7,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        attempts: row.get(8)?,
        last_error: row.get(9)?,
        created_at: row.get(10)?,
        sent_at: row.get(11)?,
    })
}

impl Inbox<'_> {
    pub fn last_channel_received_at(
        &self,
        integration: IntegrationId,
    ) -> TransitionOutcome<Option<i64>> {
        let text_integration = integration.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT MAX(received_at) FROM inbox WHERE integration_id = ?1",
                params![&text_integration],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn delivery_received(
        &self,
        integration: poph_types::IntegrationId,
        external_id: &str,
    ) -> TransitionOutcome<Option<ReceivedWithMessage>> {
        let text_integration = integration.to_string();
        let external_id = external_id.to_owned();
        self.0.read(move |conn| {
            let item = conn
                .query_row(
                    &format!(
                        "SELECT {COLUMNS_ENTRY} FROM inbox
                          WHERE integration_id = ?1 AND external_message_id = ?2"
                    ),
                    params![&text_integration, &external_id],
                    entry_row,
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(item) = item else {
                return Ok(None);
            };
            let Some(message) = delivery_message(conn, &text_integration, &external_id)? else {
                return Ok(None);
            };
            Ok(Some(ReceivedWithMessage {
                situation: Received::Duplicate,
                item,
                message,
            }))
        })
    }

    pub fn receive_from_channel(
        &self,
        org: OrgId,
        fresh: NewChannelInboxItem,
    ) -> TransitionOutcome<ReceivedWithMessage> {
        self.receive_from_channel_with_media(org, fresh, None)
    }

    pub fn receive_from_channel_with_media(
        &self,
        org: OrgId,
        fresh: NewChannelInboxItem,
        media_metadata: Option<PendingMediaMetadata>,
    ) -> TransitionOutcome<ReceivedWithMessage> {
        if let Some(metadata) = media_metadata.as_ref() {
            validate_pending_metadata(metadata)?;
        }
        let id_entry = InboxId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let NewChannelInboxItem {
            integration_id,
            channel,
            external_id,
            peer,
            event_json,
            text,
            attachments,
            customer_name: name_client,
        } = fresh;
        let text_integration = integration_id.to_string();
        let reply = reply_from_event_json(&event_json);
        self.0.write(move |conn| {
            let integration =
                inbox_integration_in(conn, &text_org, &text_integration, integration_id)?;
            let processed_at = if integration.has_assistant {
                None
            } else {
                Some(now)
            };
            let inseriu = conn
                .execute(
                    "INSERT OR IGNORE INTO inbox
                        (id, org_id, integration_id, external_message_id, payload_json,
                         received_at, processed_at, attempts, last_error)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, NULL)",
                    params![
                        id_entry.to_string(),
                        &text_org,
                        &text_integration,
                        &external_id,
                        &event_json,
                        now,
                        processed_at
                    ],
                )
                .map_err(StoreError::from)?;

            if inseriu == 0 {
                let item = conn
                    .query_row(
                        &format!(
                            "SELECT {COLUMNS_ENTRY} FROM inbox
                              WHERE integration_id = ?1 AND external_message_id = ?2"
                        ),
                        params![&text_integration, &external_id],
                        entry_row,
                    )
                    .map_err(StoreError::from)?;
                let message =
                    delivery_message(conn, &text_integration, &external_id)?.ok_or_else(|| {
                        StoreError::Internal(
                            "inbox already recorded without the matching message".to_owned(),
                        )
                    })?;
                return Ok(ReceivedWithMessage {
                    situation: Received::Duplicate,
                    item,
                    message,
                });
            }

            let message_id = poph_types::MessageId::generate().to_string();
            let (conversation_id, _resolution) = conversation_from_contact(
                conn,
                &text_org,
                &text_integration,
                &integration,
                &channel,
                &peer,
                now,
                ReopenSource::Customer {
                    message_id: Some(&message_id),
                },
            )?;

            if let Some(name) = name_client.as_deref() {
                write_name_without_dropping(conn, &text_org, &conversation_id, name, now);
            }
            conn.execute(
                "INSERT INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at)
                 VALUES (?1, ?2, ?3, 'in', ?4, ?5, '[]', ?6, NULL, ?7)",
                params![
                    &message_id,
                    &text_org,
                    &conversation_id,
                    Role::User.as_text(),
                    &text,
                    &external_id,
                    now
                ],
            )
            .map_err(StoreError::from)?;

            let turn_payload =
                payload_of_channel_entry(&conversation_id, &message_id, &event_json)?;
            conn.execute(
                "UPDATE inbox SET payload_json = ?2 WHERE id = ?1",
                params![id_entry.to_string(), turn_payload],
            )
            .map_err(StoreError::from)?;

            let mut attachment_ids: Vec<String> = Vec::with_capacity(attachments.len());
            for (index, attachment) in attachments.iter().enumerate() {
                let metadata = if index == 0 {
                    media_metadata.as_ref()
                } else {
                    None
                };
                let attachment_id = crate::repos::messages::insert_channel_attachment(
                    conn,
                    &text_org,
                    &message_id,
                    attachment,
                    Some(&external_id),
                    metadata,
                    now,
                )?;
                attachment_ids.push(attachment_id);
            }
            let attachments_json = serde_json::to_string(&attachment_ids).map_err(|error| {
                StoreError::Internal(format!("attachment list does not serialize: {error}"))
            })?;
            conn.execute(
                "UPDATE messages SET attachments_json = ?2 WHERE id = ?1",
                params![&message_id, attachments_json],
            )
            .map_err(StoreError::from)?;
            let meta = channel_event_meta(&channel, &event_json);
            if channel == "whatsapp" {
                write_channel_ref(
                    conn,
                    NewChannelRef {
                        org: &text_org,
                        integration_id: &text_integration,
                        chat_key: &peer,
                        chat_alias: meta.chat_alias.as_deref(),
                        external_id: &external_id,
                        conversation_id: &conversation_id,
                        message_id: &message_id,
                        remote_jid: meta.remote_jid.as_deref(),
                        from_me: meta.from_me,
                        participant: meta.participant.as_deref(),
                        part_seq: 0,
                        now,
                    },
                )?;
            }
            store_inbound_reply(
                conn,
                &text_org,
                &conversation_id,
                &message_id,
                reply.as_ref(),
                now,
            );
            conn.execute(
                "UPDATE conversations SET last_message_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![&conversation_id, now],
            )
            .map_err(StoreError::from)?;

            publish_message(
                conn,
                &text_org,
                MessageEvent {
                    conversation: &conversation_id,
                    message: &message_id,
                    direction: Direction::Inbound.as_text(),
                    role: Role::User.as_text(),
                    origin: Origin::Agent.as_text(),
                    author_id: None,
                },
                now,
            )?;
            publish_conversation(conn, &text_org, &conversation_id, now)?;

            if channel_has_contacts(&channel, &integration)
                && !meta.from_me
                && !excluded_contact_peer(meta.remote_jid.as_deref(), &peer)
            {
                let fields = contact_event_fields(&event_json, now);
                let alias_source = fields.chat_alias.as_deref().or(meta.chat_alias.as_deref());
                let line_phone = channel_line_phone(conn, &text_org, &text_integration);
                let (phone, alias) = inbound_peer_identity(&peer, alias_source);
                if !same_line_number(phone.as_deref(), line_phone.as_deref()) {
                    record_inbound_without_dropping(
                        conn,
                        InboundContact {
                            org_id: org,
                            integration_id,
                            external_key: &peer,
                            phone: phone.as_deref(),
                            alias: alias.as_deref(),
                            profile_name: name_client.as_deref(),
                            line_phone: line_phone.as_deref(),
                            observed_at: fields.observed_at,
                        },
                    )?;
                }
            }

            let message = conn
                .query_row(
                    "SELECT id, org_id, conversation_id, direction, role, text, attachments_json,
                            external_id, turn_id, created_at, origin, author_name
                       FROM messages WHERE id = ?1",
                    params![&message_id],
                    crate::repos::messages::row,
                )
                .map_err(StoreError::from)?;

            Ok(ReceivedWithMessage {
                situation: Received::New,
                item: InboxItem {
                    id: id_entry,
                    org_id: org,
                    integration_id,
                    external_id,
                    event_json,
                    received_at: now,
                    processed_at,
                    attempts: 0,
                    last_error: None,
                },
                message,
            })
        })
    }

    pub fn receive_from_device(
        &self,
        org: OrgId,
        fresh: NewDeviceMessage,
    ) -> TransitionOutcome<ReceivedFromDevice> {
        self.receive_from_device_with_media(org, fresh, None)
    }

    pub fn receive_from_device_with_media(
        &self,
        org: OrgId,
        fresh: NewDeviceMessage,
        media_metadata: Option<PendingMediaMetadata>,
    ) -> TransitionOutcome<ReceivedFromDevice> {
        self.receive_from_device_with_media_and_reply(org, fresh, media_metadata, None)
    }

    pub fn receive_from_device_with_media_and_reply(
        &self,
        org: OrgId,
        fresh: NewDeviceMessage,
        media_metadata: Option<PendingMediaMetadata>,
        reply: Option<InboundReply>,
    ) -> TransitionOutcome<ReceivedFromDevice> {
        if let Some(metadata) = media_metadata.as_ref() {
            validate_pending_metadata(metadata)?;
        }
        let now = self.0.now();
        let NewDeviceMessage {
            integration_id,
            channel,
            peer,
            external_id,
            text,
            media,
            occurred_at,
        } = fresh;
        let text_org = org.to_string();
        let text_integration = integration_id.to_string();
        self.0.write(move |conn| {
            let message_id = poph_types::MessageId::generate().to_string();
            if let Some(conversation) = confirmed_outbox_conversation(
                conn,
                &text_org,
                &text_integration,
                external_id.trim(),
            )? {
                tracing::debug!(
                    target: "poph_store",
                    org = %text_org,
                    conversation = %conversation,
                    "echo of our own sending discarded"
                );
                return device_unrecorded_result(
                    org,
                    &conversation,
                    &message_id,
                    &external_id,
                    &text,
                    now,
                    Unrecorded::Echo,
                );
            }
            let already_stored: Option<(String, String)> = conn
                .query_row(
                    "SELECT m.id, m.conversation_id
                       FROM messages m
                       JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
                      WHERE m.org_id = ?1 AND m.external_id = ?2 AND c.integration_id = ?3
                      LIMIT 1",
                    params![&text_org, &external_id, &text_integration],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some((message_id, conversation_id)) = already_stored {
                let message = conn
                    .query_row(
                        "SELECT id, org_id, conversation_id, direction, role, text,
                                attachments_json, external_id, turn_id, created_at, origin,
                                author_name
                           FROM messages WHERE id = ?1",
                        params![&message_id],
                        crate::repos::messages::row,
                    )
                    .map_err(StoreError::from)?;
                return Ok(ReceivedFromDevice {
                    situation: Received::Duplicate,
                    conversation: conversation_of_text(&conversation_id)?,
                    message,
                    just_transferred: false,
                    echo: false,
                    deferred: false,
                    stale: false,
                });
            }

            match unresolved_send_guard(
                conn,
                &text_org,
                &text_integration,
                &peer,
                &text,
                media.as_ref(),
                occurred_at,
            )? {
                PendingGuard::None => {}
                PendingGuard::Echo {
                    conversation,
                    confirmed,
                } => {
                    if let Some(outbox_id) = confirmed.as_deref() {
                        confirm_awaiting_outbox_in(
                            conn,
                            &text_org,
                            outbox_id,
                            external_id.trim(),
                            now,
                        )?;
                    }
                    tracing::debug!(
                        target: "poph_store",
                        org = %text_org,
                        conversation = %conversation,
                        "device message treated as echo of an unresolved sending; nothing recorded"
                    );
                    return device_unrecorded_result(
                        org,
                        &conversation,
                        &message_id,
                        &external_id,
                        &text,
                        now,
                        Unrecorded::Echo,
                    );
                }
                PendingGuard::Deferred(conversation) => {
                    tracing::debug!(
                        target: "poph_store",
                        org = %text_org,
                        conversation = %conversation,
                        "device media awaits the sending receipt; nothing recorded yet"
                    );
                    return device_unrecorded_result(
                        org,
                        &conversation,
                        &message_id,
                        &external_id,
                        &text,
                        now,
                        Unrecorded::Deferred,
                    );
                }
            }

            let integration =
                inbox_integration_in(conn, &text_org, &text_integration, integration_id)?;
            let agent = if integration.has_assistant {
                integration.agent_id.to_string()
            } else {
                ensure_no_assistant_anchor(conn, &text_org, now)?
            };
            let member_owner = if integration.has_assistant {
                None
            } else {
                active_member_owner(conn, &text_org, integration.owner_actor_id.as_deref())?
            };
            let active = find_active_conversation(
                conn,
                &text_org,
                &text_integration,
                &peer,
            )?;
            let closed = if active.is_none() {
                find_closed_conversation(conn, &text_org, &text_integration, &peer)?
            } else {
                None
            };
            let existing_id = active
                .as_ref()
                .map(|active| active.id.clone())
                .or_else(|| closed.as_ref().map(|closed| closed.id.clone()));
            let stale = match existing_id.as_deref() {
                Some(conversation) => {
                    device_message_is_stale(conn, &text_org, conversation, occurred_at)?
                }
                None => false,
            };

            if stale {
                let conversation = existing_id.expect("stale requires an existing conversation");
                insert_device_message_row(
                    conn,
                    &text_org,
                    &conversation,
                    &message_id,
                    &external_id,
                    &text,
                    media.as_ref(),
                    media_metadata.as_ref(),
                    now,
                )?;
                if channel == "whatsapp" {
                    write_device_channel_ref(
                        conn,
                        &text_org,
                        &text_integration,
                        &peer,
                        &external_id,
                        &conversation,
                        &message_id,
                        now,
                    )?;
                }
                store_inbound_reply(
                    conn,
                    &text_org,
                    &conversation,
                    &message_id,
                    reply.as_ref(),
                    now,
                );
                conn.execute(
                    "UPDATE conversations SET last_message_at = ?3, updated_at = ?3
                      WHERE org_id = ?1 AND id = ?2",
                    params![&text_org, &conversation, now],
                )
                .map_err(StoreError::from)?;
                insert_audit(
                    conn,
                    &text_org,
                    "device_message",
                    &conversation,
                    &serde_json::json!({
                        "message_id": message_id,
                        "stale": true,
                    }),
                    now,
                )?;
                publish_message(
                    conn,
                    &text_org,
                    MessageEvent {
                        conversation: &conversation,
                        message: &message_id,
                        direction: Direction::Outbound.as_text(),
                        role: Role::Assistant.as_text(),
                        origin: Origin::Device.as_text(),
                        author_id: None,
                    },
                    now,
                )?;
                publish_conversation(conn, &text_org, &conversation, now)?;
                let message = conn
                    .query_row(
                        "SELECT id, org_id, conversation_id, direction, role, text,
                                attachments_json, external_id, turn_id, created_at, origin,
                                author_name
                           FROM messages WHERE id = ?1",
                        params![&message_id],
                        crate::repos::messages::row,
                    )
                    .map_err(StoreError::from)?;
                return Ok(ReceivedFromDevice {
                    situation: Received::New,
                    conversation: conversation_of_text(&conversation)?,
                    message,
                    just_transferred: false,
                    echo: false,
                    deferred: false,
                    stale: true,
                });
            }

            let mut just_transferred = false;
            let mut detail_transferred = false;
            let conversation = if let Some(current) = active {
                let conversation = current.id.clone();
                let mut final_status = current.status.clone();
                let mut version_increment = 0i64;
                if current.status == "open" {
                    final_status = "transferred".to_owned();
                    version_increment = 1;
                    just_transferred = true;
                    detail_transferred = true;
                }
                let mut final_assignee = current.assignee_id.clone();
                if !integration.has_assistant
                    && let Some(owner) = member_owner.as_deref()
                {
                    final_assignee = Some(owner.to_owned());
                }
                let mut final_department = current.target_department_id.clone();
                if integration.has_assistant
                    && final_status == "transferred"
                    && final_assignee.is_none()
                    && final_department.is_none()
                {
                    final_department =
                        agent_destination_department(conn, &text_org, &current.agent_id)?;
                }
                let final_assigned_at = if final_status != "transferred" || final_assignee.is_none()
                {
                    None
                } else if current.status == "open" {
                    if final_assignee == current.assignee_id {
                        current.assigned_at.or(Some(now))
                    } else {
                        Some(now)
                    }
                } else if final_assignee == current.assignee_id {
                    current.assigned_at
                } else {
                    current.assigned_at.or(Some(now))
                };
                insert_device_message_row(
                    conn,
                    &text_org,
                    &conversation,
                    &message_id,
                    &external_id,
                    &text,
                    media.as_ref(),
                    media_metadata.as_ref(),
                    now,
                )?;
                if channel == "whatsapp" {
                    write_device_channel_ref(
                        conn,
                        &text_org,
                        &text_integration,
                        &peer,
                        &external_id,
                        &conversation,
                        &message_id,
                        now,
                    )?;
                }
                conn.execute(
                    "UPDATE conversations
                        SET status = ?3, assignee_id = ?4, assigned_at = ?5,
                            target_department_id = ?6, version = version + ?7,
                            last_message_at = ?8, updated_at = ?8
                      WHERE org_id = ?1 AND id = ?2",
                    params![
                        &text_org,
                        &conversation,
                        &final_status,
                        final_assignee.as_deref(),
                        final_assigned_at,
                        final_department.as_deref(),
                        version_increment,
                        now,
                    ],
                )
                .map_err(StoreError::from)?;
                conversation
            } else if let Some(ClosedConversation {
                id: closed_id,
                agent_id: closed_agent,
                channel: closed_channel,
            }) = closed
                && closed_agent == agent
                && AUTO_REOPEN_CHANNELS.contains(&closed_channel.as_str())
            {
                let outcome = reopen_conversation_conn(
                    conn,
                    &text_org,
                    &closed_id,
                    ReopenSource::Device {
                        message_id: Some(&message_id),
                    },
                    now,
                    false,
                )?;
                match outcome {
                    ReopenOutcome::Reopened { .. } => {
                        just_transferred = true;
                        let assignee: Option<String> = conn
                            .query_row(
                                "SELECT assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                                params![&text_org, &closed_id],
                                |row| row.get(0),
                            )
                            .map_err(StoreError::from)?;
                        let department: Option<String> = conn
                            .query_row(
                                "SELECT target_department_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                                params![&text_org, &closed_id],
                                |row| row.get(0),
                            )
                            .map_err(StoreError::from)?;
                        if integration.has_assistant && assignee.is_none() && department.is_none() {
                            let agent_id: String = conn
                                .query_row(
                                    "SELECT agent_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                                    params![&text_org, &closed_id],
                                    |row| row.get(0),
                                )
                                .map_err(StoreError::from)?;
                            if let Some(filled) =
                                agent_destination_department(conn, &text_org, &agent_id)?
                            {
                                conn.execute(
                                    "UPDATE conversations SET target_department_id = ?3
                                      WHERE org_id = ?1 AND id = ?2",
                                    params![&text_org, &closed_id, filled],
                                )
                                .map_err(StoreError::from)?;
                            }
                        }
                        insert_device_message_row(
                            conn,
                            &text_org,
                            &closed_id,
                            &message_id,
                            &external_id,
                            &text,
                            media.as_ref(),
                            media_metadata.as_ref(),
                            now,
                        )?;
                        if channel == "whatsapp" {
                            write_device_channel_ref(
                                conn,
                                &text_org,
                                &text_integration,
                                &peer,
                                &external_id,
                                &closed_id,
                                &message_id,
                                now,
                            )?;
                        }
                        conn.execute(
                            "UPDATE conversations SET last_message_at = ?3, updated_at = ?3
                              WHERE org_id = ?1 AND id = ?2",
                            params![&text_org, &closed_id, now],
                        )
                        .map_err(StoreError::from)?;
                        closed_id
                    }
                    ReopenOutcome::NotReopened => {
                        create_device_conversation(
                            conn,
                            &text_org,
                            &text_integration,
                            &integration,
                            &agent,
                            member_owner.as_deref(),
                            &channel,
                            &peer,
                            &message_id,
                            &external_id,
                            &text,
                            media.as_ref(),
                            media_metadata.as_ref(),
                            now,
                        )?
                    }
                }
            } else {
                create_device_conversation(
                    conn,
                    &text_org,
                    &text_integration,
                    &integration,
                    &agent,
                    member_owner.as_deref(),
                    &channel,
                    &peer,
                    &message_id,
                    &external_id,
                    &text,
                    media.as_ref(),
                    media_metadata.as_ref(),
                    now,
                )?
            };

            store_inbound_reply(
                conn,
                &text_org,
                &conversation,
                &message_id,
                reply.as_ref(),
                now,
            );
            insert_audit(
                conn,
                &text_org,
                "device_takeover",
                &conversation,
                &serde_json::json!({
                    "transferred": detail_transferred,
                    "message_id": message_id,
                }),
                now,
            )?;
            publish_message(
                conn,
                &text_org,
                MessageEvent {
                    conversation: &conversation,
                    message: &message_id,
                    direction: Direction::Outbound.as_text(),
                    role: Role::Assistant.as_text(),
                    origin: Origin::Device.as_text(),
                    author_id: None,
                },
                now,
            )?;
            publish_conversation(conn, &text_org, &conversation, now)?;

            let message = conn
                .query_row(
                    "SELECT id, org_id, conversation_id, direction, role, text, attachments_json,
                            external_id, turn_id, created_at, origin, author_name
                       FROM messages WHERE id = ?1",
                    params![&message_id],
                    crate::repos::messages::row,
                )
                .map_err(StoreError::from)?;

            Ok(ReceivedFromDevice {
                situation: Received::New,
                conversation: conversation_of_text(&conversation)?,
                message,
                just_transferred,
                echo: false,
                deferred: false,
                stale: false,
            })
        })
    }
}

fn message_of_turn(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    turn: &str,
) -> TransitionOutcome<Option<String>> {
    let mut statement = conn.prepare(
        "SELECT id FROM messages
          WHERE org_id = ?1 AND conversation_id = ?2 AND turn_id = ?3
            AND direction = 'out' AND origin IN ('agent', 'human')",
    )?;
    let rows = statement.query_map(params![org, conversation, turn], |row| {
        row.get::<_, String>(0)
    })?;
    let mut found = Vec::new();
    for row in rows {
        found.push(row?);
    }
    Ok((found.len() == 1).then(|| found.remove(0)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContactResolution {
    Existing,
    Reopened,
    Created,
    Echo,
}

fn inbox_integration_in(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    integration_id: IntegrationId,
) -> TransitionOutcome<ChannelIntegration> {
    crate::admin_integrations::channel_integration_in(conn, org, integration, integration_id)?
        .ok_or_else(|| {
            StoreError::Domain(poph_types::DomainError::NotFound {
                entity: "integration",
                id: integration.to_owned(),
            })
        })
}

pub(crate) fn active_member_owner(
    conn: &rusqlite::Connection,
    org: &str,
    owner_actor_id: Option<&str>,
) -> TransitionOutcome<Option<String>> {
    let Some(actor) = owner_actor_id else {
        return Ok(None);
    };
    let inactive: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM actor_offboarding_state
              WHERE org_id = ?1 AND actor_id = ?2 AND inactive_at IS NOT NULL",
            params![org, actor],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok((inactive.is_none()).then(|| actor.to_owned()))
}

#[allow(clippy::too_many_arguments)]
fn conversation_from_contact(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    channel_integration: &ChannelIntegration,
    channel: &str,
    peer: &str,
    now: i64,
    source: ReopenSource<'_>,
) -> TransitionOutcome<(String, ContactResolution)> {
    let agent = if channel_integration.has_assistant {
        channel_integration.agent_id.to_string()
    } else {
        ensure_no_assistant_anchor(conn, org, now)?
    };
    let member_owner = if channel_integration.has_assistant {
        None
    } else {
        active_member_owner(conn, org, channel_integration.owner_actor_id.as_deref())?
    };
    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND status IN ('open', 'transferred')
              ORDER BY updated_at DESC, id LIMIT 1",
            params![org, integration, peer],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some(id) = existing {
        return Ok((id, ContactResolution::Existing));
    }
    let closed: Option<(String, String, String)> = conn
        .query_row(
            "SELECT id, agent_id, channel FROM conversations INDEXED BY ix_conversations_org_peer_id
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND status = 'closed'
              ORDER BY updated_at DESC, id LIMIT 1",
            params![org, integration, peer],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((candidate, candidate_agent, candidate_channel)) = closed {
        if matches!(source, ReopenSource::Device { .. })
            && has_pending_or_sending_outbox(conn, org, &candidate)?
        {
            return Ok((candidate, ContactResolution::Echo));
        }
        if candidate_agent == agent && AUTO_REOPEN_CHANNELS.contains(&candidate_channel.as_str()) {
            match reopen_conversation_conn(conn, org, &candidate, source, now, false)? {
                ReopenOutcome::Reopened { .. } => {
                    return Ok((candidate, ContactResolution::Reopened));
                }
                ReopenOutcome::NotReopened => {}
            }
        }
    }
    let id = ConversationId::generate().to_string();
    if channel_integration.has_assistant {
        conn.execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 target_department_id, summary, version, created_at, updated_at,
                 last_message_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open',
                 (SELECT default_department_id FROM agents
                   WHERE org_id = ?2 AND id = ?3),
                 NULL, 1, ?7, ?7, NULL)",
            params![&id, org, &agent, integration, channel, peer, now],
        )
        .map_err(StoreError::from)?;
    } else if let Some(owner) = member_owner.as_deref() {
        conn.execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 target_department_id, summary, version, created_at, updated_at,
                 last_message_at, assignee_id, assigned_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'transferred', NULL, NULL, 1, ?7, ?7, NULL, ?8, ?7)",
            params![&id, org, &agent, integration, channel, peer, now, owner],
        )
        .map_err(StoreError::from)?;
    } else {
        let target_department = active_department(conn, org, channel_integration.department_id)?;
        conn.execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 target_department_id, summary, version, created_at, updated_at,
                 last_message_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'transferred', ?7, NULL, 1, ?8, ?8, NULL)",
            params![
                &id,
                org,
                &agent,
                integration,
                channel,
                peer,
                target_department.map(|id| id.to_string()),
                now
            ],
        )
        .map_err(StoreError::from)?;
    }
    super::cases::create_case_for_conversation(conn, org, &id, &agent, channel, Some(peer), now)?;
    Ok((id, ContactResolution::Created))
}

fn active_department(
    conn: &rusqlite::Connection,
    org: &str,
    department: Option<DepartmentId>,
) -> TransitionOutcome<Option<DepartmentId>> {
    let Some(department) = department else {
        return Ok(None);
    };
    let active: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM departments
                            WHERE org_id = ?1 AND id = ?2 AND status = 'active')",
            params![org, department.to_string()],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    Ok(active.then_some(department))
}

fn has_pending_or_sending_outbox(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM outbox
                        WHERE org_id = ?1 AND conversation_id = ?2
                          AND state IN ('pending', 'sending'))",
        params![org, conversation],
        |row| row.get::<_, bool>(0),
    )
    .map_err(StoreError::from)
}

fn conversation_of_text(value: &str) -> TransitionOutcome<ConversationId> {
    value
        .parse()
        .map_err(|_| StoreError::Internal("conversation recorded without a valid id".to_owned()))
}

fn confirmed_outbox_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    external_id: &str,
) -> TransitionOutcome<Option<String>> {
    let external_id = external_id.trim();
    if external_id.is_empty() {
        return Ok(None);
    }
    conn.query_row(
        "SELECT o.conversation_id FROM outbox o
           JOIN conversations c ON c.org_id = o.org_id AND c.id = o.conversation_id
          WHERE o.org_id = ?1 AND c.integration_id = ?2
            AND o.external_message_id = ?3
          ORDER BY o.created_at, o.id LIMIT 1",
        params![org, integration, external_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(StoreError::from)
}

enum PendingGuard {
    None,
    Echo {
        conversation: String,
        confirmed: Option<String>,
    },
    Deferred(String),
}

fn find_active_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    peer: &str,
) -> TransitionOutcome<Option<ActiveConversation>> {
    conn.query_row(
        "SELECT id, status, assignee_id, assigned_at, target_department_id, agent_id
           FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
            AND status IN ('open', 'transferred')
          ORDER BY updated_at DESC, id LIMIT 1",
        params![org, integration, peer],
        |row| {
            Ok(ActiveConversation {
                id: row.get(0)?,
                status: row.get(1)?,
                assignee_id: row.get(2)?,
                assigned_at: row.get(3)?,
                target_department_id: row.get(4)?,
                agent_id: row.get(5)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::from)
}

fn find_closed_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    peer: &str,
) -> TransitionOutcome<Option<ClosedConversation>> {
    conn.query_row(
        "SELECT id, agent_id, channel FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
            AND status = 'closed'
          ORDER BY updated_at DESC, id LIMIT 1",
        params![org, integration, peer],
        |row| {
            Ok(ClosedConversation {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                channel: row.get(2)?,
            })
        },
    )
    .optional()
    .map_err(StoreError::from)
}

struct ActiveConversation {
    id: String,
    status: String,
    assignee_id: Option<String>,
    assigned_at: Option<i64>,
    target_department_id: Option<String>,
    agent_id: String,
}

struct ClosedConversation {
    id: String,
    agent_id: String,
    channel: String,
}

pub(crate) fn agent_destination_department(
    conn: &rusqlite::Connection,
    org: &str,
    agent_id: &str,
) -> TransitionOutcome<Option<String>> {
    let row: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT human_handoff_department_id, default_department_id FROM agents
              WHERE org_id = ?1 AND id = ?2",
            params![org, agent_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((handoff, default)) = row else {
        return Ok(None);
    };
    for candidate in [handoff, default].into_iter().flatten() {
        let active: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM departments
                                WHERE org_id = ?1 AND id = ?2 AND status = 'active')",
                params![org, candidate],
                |row| row.get(0),
            )
            .map_err(StoreError::from)?;
        if active {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn create_device_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    channel_integration: &ChannelIntegration,
    agent: &str,
    member_owner: Option<&str>,
    channel: &str,
    peer: &str,
    message_id: &str,
    external_id: &str,
    text: &str,
    media: Option<&DeviceMedia>,
    media_metadata: Option<&PendingMediaMetadata>,
    now: i64,
) -> TransitionOutcome<String> {
    let id = ConversationId::generate().to_string();
    let (assignee, assigned_at, department) = if channel_integration.has_assistant {
        (None, None, agent_destination_department(conn, org, agent)?)
    } else if let Some(owner) = member_owner {
        (Some(owner.to_owned()), Some(now), None)
    } else {
        (
            None,
            None,
            active_department(conn, org, channel_integration.department_id)?
                .map(|id| id.to_string()),
        )
    };
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status,
             target_department_id, summary, version, created_at, updated_at,
             last_message_at, assignee_id, assigned_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'transferred', ?7, NULL, 1, ?8, ?8, ?8, ?9, ?10)",
        params![
            &id,
            org,
            agent,
            integration,
            channel,
            peer,
            department.as_deref(),
            now,
            assignee.as_deref(),
            assigned_at,
        ],
    )
    .map_err(StoreError::from)?;
    super::cases::create_case_for_conversation(conn, org, &id, agent, channel, Some(peer), now)?;
    insert_device_message_row(
        conn,
        org,
        &id,
        message_id,
        external_id,
        text,
        media,
        media_metadata,
        now,
    )?;
    if channel == "whatsapp" {
        write_device_channel_ref(
            conn,
            org,
            integration,
            peer,
            external_id,
            &id,
            message_id,
            now,
        )?;
    }
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn insert_device_message_row(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
    external_id: &str,
    text: &str,
    media: Option<&DeviceMedia>,
    media_metadata: Option<&PendingMediaMetadata>,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, attachments_json,
             external_id, turn_id, created_at, origin, author_name)
         VALUES (?1, ?2, ?3, 'out', ?4, ?5, '[]', ?6, NULL, ?7, ?8, NULL)",
        params![
            message_id,
            org,
            conversation,
            Role::Assistant.as_text(),
            text,
            external_id,
            now,
            Origin::Device.as_text(),
        ],
    )
    .map_err(StoreError::from)?;
    if let Some(media) = media {
        let name = media
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default_media_name(&media.mime));
        let implicit = PendingMediaMetadata {
            kind: crate::model::media_kind_from_mime(&media.mime).to_owned(),
            voice: false,
            forwarded: false,
            duration_ms: None,
            declared_size: media.declared_size,
        };
        let metadata = media_metadata.unwrap_or(&implicit);
        let attachment_id = crate::repos::messages::insert_pending_attachment(
            conn,
            org,
            message_id,
            &name,
            &media.mime,
            Some(external_id),
            Some(metadata),
            now,
        )?;
        let attachments_json = serde_json::json!([attachment_id]).to_string();
        conn.execute(
            "UPDATE messages SET attachments_json = ?2 WHERE id = ?1",
            params![message_id, attachments_json],
        )
        .map_err(StoreError::from)?;
    }
    Ok(())
}

fn validate_pending_metadata(metadata: &PendingMediaMetadata) -> TransitionOutcome<()> {
    if !matches!(
        metadata.kind.as_str(),
        "image" | "audio" | "video" | "sticker" | "document"
    ) {
        return Err(StoreError::Domain(poph_types::DomainError::Validation {
            field: "kind",
            reason: "value outside the allowed media kinds list".to_owned(),
        }));
    }
    if metadata.duration_ms.is_some_and(|duration| duration < 0) {
        return Err(StoreError::Domain(poph_types::DomainError::Validation {
            field: "duration_ms",
            reason: "the duration cannot be negative".to_owned(),
        }));
    }
    Ok(())
}

fn default_media_name(mime: &str) -> String {
    let base = mime
        .split(';')
        .next()
        .unwrap_or(mime)
        .trim()
        .to_ascii_lowercase();
    let extension = match base.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "audio/ogg" => "ogg",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/aac" => "aac",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        "audio/webm" => "webm",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "application/pdf" => "pdf",
        _ => {
            let family = base.split('/').next().unwrap_or("file");
            return format!("{family}.bin");
        }
    };
    format!("media.{extension}")
}

#[allow(clippy::too_many_arguments)]
fn write_device_channel_ref(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    peer: &str,
    external_id: &str,
    conversation: &str,
    message_id: &str,
    now: i64,
) -> TransitionOutcome<()> {
    write_channel_ref(
        conn,
        NewChannelRef {
            org,
            integration_id: integration,
            chat_key: peer,
            chat_alias: None,
            external_id,
            conversation_id: conversation,
            message_id,
            remote_jid: None,
            from_me: true,
            participant: None,
            part_seq: 0,
            now,
        },
    )?;
    Ok(())
}

fn insert_audit(
    conn: &rusqlite::Connection,
    org: &str,
    action: &str,
    conversation: &str,
    detail: &serde_json::Value,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
             created_at)
         VALUES (?1, ?2, 'system', NULL, ?3, 'conversation', ?4, ?5, ?6)",
        params![
            AuditId::generate().to_string(),
            org,
            action,
            conversation,
            detail.to_string(),
            now,
        ],
    )
    .map_err(StoreError::from)?;
    Ok(())
}

fn device_message_is_stale(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    occurred_at: i64,
) -> TransitionOutcome<bool> {
    let admin_after: bool = conn
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM audit_log
                 WHERE org_id = ?1 AND entity = 'conversation' AND entity_id = ?2
                   AND created_at > ?3
                   AND ((action = 'handback' AND actor_kind IN ('admin_token', 'human'))
                        OR (action IN ('close', 'reopen') AND actor_kind = 'admin_token'))
            )",
            params![org, conversation, occurred_at.saturating_add(999)],
            |row| row.get(0),
        )
        .map_err(StoreError::from)?;
    if admin_after {
        return Ok(true);
    }
    let integration: Option<String> = conn
        .query_row(
            "SELECT integration_id FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
        .flatten();
    let mut statement = conn
        .prepare(
            "SELECT m.id FROM messages m
               LEFT JOIN inbox i
                 ON i.org_id = m.org_id
                AND i.integration_id = ?3
                AND i.external_message_id = m.external_id
              WHERE m.org_id = ?1 AND m.conversation_id = ?2
                AND m.direction = 'in' AND m.role = 'user'
                AND COALESCE(
                    CAST(json_extract(i.payload_json, '$.channel.occurred_at') AS INTEGER),
                    m.created_at
                ) > ?4",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(
            params![
                org,
                conversation,
                integration.as_deref().unwrap_or(""),
                occurred_at
            ],
            |row| row.get::<_, String>(0),
        )
        .map_err(StoreError::from)?;
    for row in rows {
        let message_id = row.map_err(StoreError::from)?;
        if agent_answered_message(conn, org, conversation, &message_id)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn agent_answered_message(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM messages r
              JOIN turns t ON t.org_id = r.org_id AND t.id = r.turn_id
                          AND t.conversation_id = r.conversation_id
             WHERE r.org_id = ?1 AND r.conversation_id = ?2
               AND r.direction = 'out' AND r.origin = 'agent' AND r.turn_id IS NOT NULL
               AND EXISTS (
                   SELECT 1 FROM json_each(t.messages_json) j WHERE j.value = ?3
               )
        )",
        params![org, conversation, message_id],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn unresolved_send_guard(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    peer: &str,
    text: &str,
    media: Option<&DeviceMedia>,
    occurred_at: i64,
) -> TransitionOutcome<PendingGuard> {
    let mut deferred: Option<String> = None;
    let active: Option<String> = conn
        .query_row(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND status IN ('open', 'transferred')
              ORDER BY updated_at DESC, id LIMIT 1",
            params![org, integration, peer],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let closed: Option<String> = if active.is_none() {
        conn.query_row(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                AND status = 'closed'
              ORDER BY updated_at DESC, id LIMIT 1",
            params![org, integration, peer],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
    } else {
        None
    };
    if let Some(closed_id) = closed.as_deref()
        && has_pending_or_sending_outbox(conn, org, closed_id)?
    {
        let confirmed = scan_outbox_for_echo(
            conn,
            org,
            integration,
            Some(closed_id),
            text,
            media,
            occurred_at,
        )?
        .0
        .and_then(|matched| matched.confirmed);
        return Ok(PendingGuard::Echo {
            conversation: closed_id.to_owned(),
            confirmed,
        });
    }
    let scope: Option<Option<&str>> = if peer.ends_with("@lid") {
        Some(None)
    } else if let Some(active_id) = active.as_deref() {
        Some(Some(active_id))
    } else {
        closed.as_deref().map(Some)
    };
    if let Some(scope_conversation) = scope {
        let (echo, maybe_deferred) = scan_outbox_for_echo(
            conn,
            org,
            integration,
            scope_conversation,
            text,
            media,
            occurred_at,
        )?;
        if let Some(echo) = echo {
            return Ok(PendingGuard::Echo {
                conversation: echo.conversation,
                confirmed: echo.confirmed,
            });
        }
        deferred = maybe_deferred;
    }
    if media.is_none()
        && let Some(conversation) = notify_whatsapp_echo(conn, org, integration, text, occurred_at)?
    {
        return Ok(PendingGuard::Echo {
            conversation,
            confirmed: None,
        });
    }
    Ok(match deferred {
        Some(conversation) => PendingGuard::Deferred(conversation),
        None => PendingGuard::None,
    })
}

struct EchoMatch {
    conversation: String,
    confirmed: Option<String>,
}

fn scan_outbox_for_echo(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    conversation: Option<&str>,
    text: &str,
    media: Option<&DeviceMedia>,
    occurred_at: i64,
) -> TransitionOutcome<(Option<EchoMatch>, Option<String>)> {
    let mut statement = conn
        .prepare(
            "SELECT o.conversation_id, o.kind, o.payload_json, o.state, o.attempts,
                    o.created_at, o.sent_at, o.external_message_id, o.id, o.last_error
               FROM outbox o
               JOIN conversations c ON c.org_id = o.org_id AND c.id = o.conversation_id
              WHERE o.org_id = ?1 AND c.integration_id = ?2
                AND (?3 IS NULL OR o.conversation_id = ?3)",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, integration, conversation], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, Option<String>>(9)?,
            ))
        })
        .map_err(StoreError::from)?;
    let target = text.trim();
    let mut deferred: Option<String> = None;
    for row in rows {
        let (
            row_conversation,
            kind,
            payload,
            state,
            attempts,
            created_at,
            sent_at,
            external_id,
            row_id,
            last_error,
        ) = row.map_err(StoreError::from)?;
        if !outbox_in_guard_scope(
            &state,
            attempts,
            created_at,
            sent_at,
            external_id.as_deref(),
            occurred_at,
        ) {
            continue;
        }
        let awaiting = awaits_confirmation(last_error.as_deref());
        match kind.as_str() {
            "text" if media.is_none() && !target.is_empty() => {
                let sent = serde_json::from_str::<serde_json::Value>(&payload)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_owned)
                    });
                if let Some(sent) = sent
                    && !sent.trim().is_empty()
                    && poph_types::to_whatsapp(&sent).trim() == target
                {
                    return Ok((
                        Some(EchoMatch {
                            conversation: row_conversation,
                            confirmed: awaiting.then_some(row_id),
                        }),
                        None,
                    ));
                }
            }
            "file" => {
                let Some(media) = media else {
                    continue;
                };
                let Some(outgoing) = outbox_media(&payload) else {
                    continue;
                };
                match media_guard(&outgoing, media) {
                    MediaMatch::Echo => {
                        return Ok((
                            Some(EchoMatch {
                                conversation: row_conversation,
                                confirmed: awaiting.then_some(row_id),
                            }),
                            None,
                        ));
                    }
                    MediaMatch::Deferred => {
                        if awaiting {
                            return Ok((
                                Some(EchoMatch {
                                    conversation: row_conversation,
                                    confirmed: Some(row_id),
                                }),
                                None,
                            ));
                        }
                        if matches!(state.as_str(), "pending" | "sending") {
                            if deferred.is_none() {
                                deferred = Some(row_conversation);
                            }
                        } else {
                            return Ok((
                                Some(EchoMatch {
                                    conversation: row_conversation,
                                    confirmed: None,
                                }),
                                None,
                            ));
                        }
                    }
                    MediaMatch::None => {}
                }
            }
            _ => {}
        }
    }
    Ok((None, deferred))
}

fn outbox_in_guard_scope(
    state: &str,
    attempts: i64,
    created_at: i64,
    sent_at: Option<i64>,
    external_id: Option<&str>,
    occurred_at: i64,
) -> bool {
    if matches!(state, "pending" | "sending") {
        return true;
    }
    if !send_window(occurred_at, created_at, sent_at) {
        return false;
    }
    match state {
        "sent" => external_id.is_none() || attempts > 1,
        "failed" => attempts > 1,
        _ => false,
    }
}

fn send_window(occurred_at: i64, created_at: i64, sent_at: Option<i64>) -> bool {
    let start = created_at.saturating_sub(60_000);
    let end = sent_at.unwrap_or(created_at).saturating_add(3_600_000);
    occurred_at >= start && occurred_at <= end
}

fn notify_whatsapp_echo(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    text: &str,
    occurred_at: i64,
) -> TransitionOutcome<Option<String>> {
    let target = text.trim();
    if target.is_empty() {
        return Ok(None);
    }
    let mut statement = conn
        .prepare(
            "SELECT c.id, f.payload_json, f.created_at, f.sent_at
               FROM flow_effects f
               JOIN cases k ON k.org_id = f.org_id AND k.id = f.case_id
               JOIN conversations c ON c.org_id = k.org_id AND c.id = k.conversation_id
              WHERE f.org_id = ?1 AND c.integration_id = ?2
                AND f.kind = 'notify_whatsapp'
                AND f.state IN ('sending', 'sent', 'failed')",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, integration], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })
        .map_err(StoreError::from)?;
    for row in rows {
        let (conversation, payload, created_at, sent_at) = row.map_err(StoreError::from)?;
        if !send_window(occurred_at, created_at, sent_at) {
            continue;
        }
        let message = serde_json::from_str::<serde_json::Value>(&payload)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            });
        if let Some(message) = message
            && !message.trim().is_empty()
            && poph_types::to_whatsapp(&message).trim() == target
        {
            return Ok(Some(conversation));
        }
    }
    Ok(None)
}

struct OutboxMedia {
    mime: String,
    caption: Option<String>,
    name: Option<String>,
    size_bytes: Option<u64>,
}

fn outbox_media(payload: &str) -> Option<OutboxMedia> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let mime = value
        .get("mime")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|mime| !mime.is_empty())?
        .to_owned();
    let caption = value
        .get("caption")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|caption| !caption.trim().is_empty());
    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|name| !name.trim().is_empty());
    let size_bytes = value.get("size_bytes").and_then(serde_json::Value::as_u64);
    Some(OutboxMedia {
        mime,
        caption,
        name,
        size_bytes,
    })
}

enum MediaMatch {
    None,
    Echo,
    Deferred,
}

fn media_guard(outgoing: &OutboxMedia, incoming: &DeviceMedia) -> MediaMatch {
    if !mime_compatible(&outgoing.mime, &incoming.mime) {
        return MediaMatch::None;
    }
    let incoming_caption = incoming
        .caption
        .as_deref()
        .map(str::trim)
        .filter(|caption| !caption.is_empty())
        .map(str::to_owned);
    match (outgoing.caption.as_deref(), incoming_caption) {
        (Some(raw), Some(actual)) if caption_matches(raw, &actual) => MediaMatch::Echo,
        (None, None) => {
            if uncaptioned_identity(outgoing, incoming) {
                MediaMatch::Echo
            } else {
                MediaMatch::Deferred
            }
        }
        _ => MediaMatch::None,
    }
}

fn caption_matches(raw: &str, actual: &str) -> bool {
    let raw = raw.trim();
    if raw.is_empty() {
        return false;
    }
    raw == actual || poph_types::truncate_caption(raw).trim() == actual
}

fn mime_compatible(outgoing: &str, incoming: &str) -> bool {
    let outgoing = outgoing.trim().to_ascii_lowercase();
    let incoming = incoming.trim().to_ascii_lowercase();
    if outgoing.is_empty() || incoming.is_empty() {
        return false;
    }
    if outgoing.starts_with("image/") {
        return incoming.starts_with("image/");
    }
    if outgoing.starts_with("audio/") {
        return incoming.starts_with("audio/");
    }
    if outgoing.starts_with("video/") {
        return incoming.starts_with("video/");
    }
    outgoing == incoming
}

fn uncaptioned_identity(outgoing: &OutboxMedia, incoming: &DeviceMedia) -> bool {
    let name_matches = match (outgoing.name.as_deref(), incoming.name.as_deref()) {
        (Some(left), Some(right)) => {
            let left = left.trim();
            let right = right.trim();
            !left.is_empty() && left == right
        }
        _ => false,
    };
    let size_matches = matches!(
        (outgoing.size_bytes, incoming.declared_size),
        (Some(left), Some(right)) if left > 0 && left == right
    );
    name_matches && size_matches
}

enum Unrecorded {
    Echo,
    Deferred,
}

#[allow(clippy::too_many_arguments)]
fn device_unrecorded_result(
    org: OrgId,
    conversation: &str,
    message_id: &str,
    external_id: &str,
    text: &str,
    now: i64,
    disposition: Unrecorded,
) -> TransitionOutcome<ReceivedFromDevice> {
    let conversation_id = conversation_of_text(conversation)?;
    Ok(ReceivedFromDevice {
        situation: Received::Duplicate,
        conversation: conversation_id,
        message: Message {
            id: message_id.parse().map_err(|_| {
                StoreError::Internal("message recorded without a valid id".to_owned())
            })?,
            org_id: org,
            conversation_id,
            direction: Direction::Outbound,
            role: Role::Assistant,
            origin: Origin::Device,
            author_name: None,
            text: text.to_owned(),
            attachments_json: "[]".to_owned(),
            external_id: Some(external_id.to_owned()),
            turn_id: None,
            created_at: now,
        },
        just_transferred: false,
        echo: matches!(disposition, Unrecorded::Echo),
        deferred: matches!(disposition, Unrecorded::Deferred),
        stale: false,
    })
}

fn write_name_without_dropping(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    name: &str,
    now: i64,
) {
    if let Err(error) = conn.execute_batch("SAVEPOINT client_name") {
        let code = error_code_name(&StoreError::Sqlite(error));
        tracing::warn!(target: "poph_store", org, conversation, code, "could not open the client name savepoint; the message continues");
        return;
    }
    match write_name_client(conn, org, conversation, name, now) {
        Ok(_) => {
            if let Err(error) = conn.execute_batch("RELEASE client_name") {
                let code = error_code_name(&StoreError::Sqlite(error));
                tracing::warn!(target: "poph_store", org, conversation, code, "could not release the client name savepoint; the message continues");
            }
        }
        Err(error) => {
            let code = error_code_name(&error);
            let _ = conn.execute_batch("ROLLBACK TO client_name; RELEASE client_name");
            tracing::warn!(target: "poph_store", org, conversation, code, "could not record the client name; the message continues");
        }
    }
}

fn reply_from_event_json(event_json: &str) -> Option<InboundReply> {
    let event: poph_types::InboundEvent = serde_json::from_str(event_json).ok()?;
    event.reply.as_ref().map(InboundReply::from_wire)
}

fn store_inbound_reply(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    message_id: &str,
    reply: Option<&InboundReply>,
    now: i64,
) {
    let Some(reply) = reply else {
        return;
    };
    if let Err(error) = insert_inbound_conn(conn, org, conversation, message_id, reply, now) {
        let code = error_code_name(&error);
        tracing::warn!(
            target: "poph_store",
            org,
            conversation,
            code,
            "could not record the inbound reply; the message continues"
        );
    }
}

fn error_code_name(error: &StoreError) -> &'static str {
    match error {
        StoreError::Domain(_) => "domain",
        StoreError::Sqlite(_) => "database",
        StoreError::WriterClosed => "writer_closed",
        _ => "armazenamento",
    }
}

fn channel_has_contacts(channel: &str, integration: &ChannelIntegration) -> bool {
    channel == "whatsapp" && integration.kind.trim().eq_ignore_ascii_case("whatsapp")
}

fn channel_line_phone(conn: &rusqlite::Connection, org: &str, integration: &str) -> Option<String> {
    conn.query_row(
        "SELECT CASE WHEN json_valid(config_json)
                          AND json_type(config_json, '$.phone') = 'text'
                     THEN trim(json_extract(config_json, '$.phone')) END
           FROM integrations WHERE org_id = ?1 AND id = ?2",
        params![org, integration],
        |row| row.get::<_, Option<String>>(0),
    )
    .optional()
    .ok()
    .flatten()
    .flatten()
    .filter(|value| !value.is_empty())
}

fn inbound_peer_identity(peer: &str, chat_alias: Option<&str>) -> (Option<String>, Option<String>) {
    let trimmed = peer.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    let lid = chat_alias
        .map(str::trim)
        .filter(|alias| alias.ends_with("@lid"))
        .map(str::to_owned)
        .or_else(|| trimmed.ends_with("@lid").then(|| trimmed.to_owned()));
    if trimmed.chars().all(|character| character.is_ascii_digit()) {
        (Some(trimmed.to_owned()), lid)
    } else {
        (None, lid)
    }
}

fn same_line_number(phone: Option<&str>, line_phone: Option<&str>) -> bool {
    let (Some(phone), Some(line_phone)) = (phone, line_phone) else {
        return false;
    };
    let phone: String = phone.chars().filter(char::is_ascii_digit).collect();
    let line_phone: String = line_phone.chars().filter(char::is_ascii_digit).collect();
    !phone.is_empty() && phone == line_phone
}

fn excluded_contact_jid(jid: &str) -> bool {
    let lower = jid.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower == "status@broadcast"
        || lower == "0@s.whatsapp.net"
        || lower.ends_with("@g.us")
        || lower.ends_with("@broadcast")
        || lower.ends_with("@newsletter")
}

fn excluded_contact_peer(remote_jid: Option<&str>, peer: &str) -> bool {
    remote_jid.is_some_and(excluded_contact_jid) || excluded_contact_jid(peer)
}

struct ContactEventFields {
    observed_at: i64,
    chat_alias: Option<String>,
}

fn contact_event_fields(event_json: &str, fallback_now: i64) -> ContactEventFields {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(event_json) else {
        return ContactEventFields {
            observed_at: fallback_now,
            chat_alias: None,
        };
    };
    let observed_at = value
        .get("occurred_at")
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(fallback_now);
    let chat_alias = value
        .get("metadata")
        .and_then(|metadata| metadata.get("chat_alias"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|alias| alias.ends_with("@lid"))
        .map(str::to_owned);
    ContactEventFields {
        observed_at,
        chat_alias,
    }
}

fn record_inbound_without_dropping(
    conn: &rusqlite::Connection,
    inbound: InboundContact<'_>,
) -> TransitionOutcome<()> {
    let org = inbound.org_id.to_string();
    let integration = inbound.integration_id.to_string();
    if let Err(error) = conn.execute_batch("SAVEPOINT inbound_contact") {
        let code = error_code_name(&StoreError::Sqlite(error));
        tracing::warn!(target: "poph_store", %org, %integration, code, "could not open the inbound contact savepoint; the message continues");
        return Ok(());
    }
    match record_inbound(conn, inbound) {
        Ok(_) => {
            if let Err(error) = conn.execute_batch("RELEASE inbound_contact") {
                let code = error_code_name(&StoreError::Sqlite(error));
                tracing::warn!(target: "poph_store", %org, %integration, code, "could not release the inbound contact savepoint; the message transaction did not survive");
                return Err(StoreError::Internal(
                    "the inbound contact savepoint could not be released".to_owned(),
                ));
            }
            Ok(())
        }
        Err(error) => {
            let code = error_code_name(&error);
            if let Err(rollback_error) =
                conn.execute_batch("ROLLBACK TO inbound_contact; RELEASE inbound_contact")
            {
                let rollback_code = error_code_name(&StoreError::Sqlite(rollback_error));
                tracing::warn!(target: "poph_store", %org, %integration, code, rollback_code, "could not roll back the inbound contact savepoint; the message transaction did not survive");
                return Err(StoreError::Internal(
                    "the inbound contact savepoint could not be rolled back".to_owned(),
                ));
            }
            tracing::warn!(target: "poph_store", %org, %integration, code, "could not record the inbound contact; the message continues");
            Ok(())
        }
    }
}

fn payload_of_channel_entry(
    conversation: &str,
    message: &str,
    event_json: &str,
) -> TransitionOutcome<String> {
    let channel: serde_json::Value = serde_json::from_str(event_json).map_err(|error| {
        StoreError::Internal(format!("channel event does not read as JSON: {error}"))
    })?;
    serde_json::to_string(&serde_json::json!({
        "conversation": conversation,
        "message": message,
        "channel": channel,
    }))
    .map_err(|error| StoreError::Internal(format!("inbox payload does not serialize: {error}")))
}

fn delivery_message(
    conn: &rusqlite::Connection,
    integration: &str,
    external_id: &str,
) -> TransitionOutcome<Option<Message>> {
    conn.query_row(
        "SELECT m.id, m.org_id, m.conversation_id, m.direction, m.role, m.text, m.attachments_json,
                m.external_id, m.turn_id, m.created_at, m.origin, m.author_name
           FROM messages m
           JOIN conversations c ON c.id = m.conversation_id
          WHERE c.integration_id = ?1 AND m.external_id = ?2 AND m.direction = 'in'
          LIMIT 1",
        params![integration, external_id],
        crate::repos::messages::row,
    )
    .optional()
    .map_err(StoreError::from)
}

impl Messages<'_> {
    pub fn attachments(
        &self,
        org: OrgId,
        message: MessageId,
    ) -> TransitionOutcome<Vec<AttachmentRecord>> {
        let text_org = org.to_string();
        let text_message = message.to_string();
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {columns}
                   FROM attachments
                  WHERE org_id = ?1 AND message_id = ?2
                  ORDER BY created_at, id",
                columns = crate::repos::messages::ATTACHMENT_COLUMNS
            ))?;
            let rows = statement.query_map(params![text_org, text_message], |row| {
                crate::repos::messages::attachment_row(row)
            })?;
            let mut attachments = Vec::new();
            for row in rows {
                attachments.push(row?);
            }
            Ok(attachments)
        })
    }
}

#[cfg(test)]
mod last_channel_received_at_tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    use poph_types::{IntegrationId, OrgId};

    use super::*;
    use crate::model::{NewInboxItem, NewOrg};

    struct Fixture {
        folder: PathBuf,
        store: Option<Store>,
        now: Arc<AtomicI64>,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!(
                "poph-last-channel-received-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).expect("creates the test folder");
            let now = Arc::new(AtomicI64::new(1_797_900_000_000));
            let tick = Arc::clone(&now);
            let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database")
                .with_clock(Arc::new(move || tick.load(Ordering::SeqCst)));
            Self {
                folder,
                store: Some(store),
                now,
            }
        }

        fn store(&self) -> &Store {
            self.store.as_ref().expect("live store")
        }

        fn org(&self, slug: &str) -> OrgId {
            self.store()
                .orgs()
                .create(NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                })
                .expect("creates the org")
                .id
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.store.take();
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn entry(integration: IntegrationId, external_id: &str) -> NewInboxItem {
        NewInboxItem {
            integration_id: integration,
            external_id: external_id.to_owned(),
            event_json: "{}".to_owned(),
        }
    }

    #[test]
    fn returns_none_until_the_integration_receives_and_then_the_latest_time() {
        let fixture = Fixture::new("max");
        let store = fixture.store();
        let org = fixture.org("last-received");
        let integration = IntegrationId::generate();
        let other = IntegrationId::generate();

        assert_eq!(
            store
                .inbox()
                .last_channel_received_at(integration)
                .expect("empty query"),
            None
        );

        store
            .inbox()
            .receive(org, entry(integration, "MSG-1"))
            .expect("first entry");
        assert_eq!(
            store
                .inbox()
                .last_channel_received_at(integration)
                .expect("first query"),
            Some(1_797_900_000_000)
        );

        fixture.now.store(1_797_900_045_000, Ordering::SeqCst);
        store
            .inbox()
            .receive(org, entry(integration, "MSG-2"))
            .expect("second entry");
        fixture.now.store(1_797_900_015_000, Ordering::SeqCst);
        store
            .inbox()
            .receive(org, entry(integration, "MSG-3"))
            .expect("third entry");
        assert_eq!(
            store
                .inbox()
                .last_channel_received_at(integration)
                .expect("latest query"),
            Some(1_797_900_045_000)
        );
        assert_eq!(
            store
                .inbox()
                .last_channel_received_at(other)
                .expect("other integration"),
            None
        );
    }
}
