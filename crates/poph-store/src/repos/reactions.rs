use std::collections::HashMap;

use poph_types::{ConversationId, DomainError, IntegrationId, MessageId, OrgId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    MessageReactions, NewReaction, ReactionActor, ReactionApply, ReactionApplyOutcome,
    ReactionChat, ReactionChatScope, ReactionCleanup, ReactionGroup, ReactionPurge, ReactionSource,
    ReactionTarget, ReactorKind, TimestampPrecision,
};
use crate::repos::org_events::{EVENT_MESSAGE_REACTIONS, write as write_org_event};
use crate::repos::replies::link_pending_conn;

pub const REACTOR_KEY_ACCOUNT: &str = "account";
pub const REACTOR_KEY_CONTACT: &str = "contact";

pub const REACTION_PENDING_TTL_MS: i64 = 60 * 60 * 1000;
pub const REACTION_LEDGER_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
pub const REACTION_STARTUP_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const REACTION_PERIODIC_WINDOW_MS: i64 = 30 * 60 * 1000;
pub const LIMIT_RECONCILIATION_CHATS: u32 = 200;

const VARIATION_SELECTOR_16: char = '\u{fe0f}';
const SIGNATURE_UNIT: char = '\u{1f}';
const SIGNATURE_ENTRY: char = '\u{1e}';

pub struct Reactions<'a>(pub(crate) &'a Store);

struct OwnedReaction {
    integration_id: IntegrationId,
    chat_key: String,
    chat_alias: Option<String>,
    target_external_id: String,
    reactor_key: String,
    reactor_kind: ReactorKind,
    reactor_alias: Option<String>,
    reactor_name: Option<String>,
    emoji: String,
    source_ts_ms: i64,
    source_ts_precision: TimestampPrecision,
    source_event_id: String,
    operator_actor_id: Option<String>,
    operator_name: Option<String>,
    source: ReactionSource,
    requested_at_ms: i64,
}

struct ReactionRow {
    reactor_key: String,
    reactor_kind: ReactorKind,
    reactor_alias: Option<String>,
    reactor_name: Option<String>,
    emoji: String,
    source_ts_ms: i64,
    source_ts_precision: TimestampPrecision,
    source_event_id: String,
    operator_actor_id: Option<String>,
    operator_name: Option<String>,
}

struct PendingRow {
    row: ReactionRow,
    expires_at: i64,
    chat_alias: Option<String>,
}

pub(crate) struct ChatInfo {
    pub(crate) integration_id: String,
    pub(crate) chat_key: String,
}

struct RowTarget<'a> {
    org: &'a str,
    integration_id: IntegrationId,
    chat_key: &'a str,
    target_external_id: &'a str,
    message_id: &'a str,
}

struct RefTarget<'a> {
    org: &'a str,
    integration_id: &'a str,
    chat_key: &'a str,
    target_external_id: &'a str,
    conversation_id: &'a str,
    message_id: &'a str,
}

pub(crate) struct NewChannelRef<'a> {
    pub org: &'a str,
    pub integration_id: &'a str,
    pub chat_key: &'a str,
    pub chat_alias: Option<&'a str>,
    pub external_id: &'a str,
    pub conversation_id: &'a str,
    pub message_id: &'a str,
    pub remote_jid: Option<&'a str>,
    pub from_me: bool,
    pub participant: Option<&'a str>,
    pub part_seq: u32,
    pub now: i64,
}

impl OwnedReaction {
    fn from_input(fresh: NewReaction<'_>, now: i64) -> TransitionOutcome<Self> {
        let chat_key = fresh.chat_key.trim();
        let target = fresh.target_external_id.trim();
        let reactor = fresh.reactor_key.trim();
        let event = fresh.source_event_id.trim();
        for (field, value) in [
            ("chat_key", chat_key),
            ("target_external_id", target),
            ("reactor_key", reactor),
            ("source_event_id", event),
        ] {
            if value.is_empty() {
                return Err(StoreError::Domain(DomainError::Validation {
                    field,
                    reason: "the value cannot be empty".to_owned(),
                }));
            }
        }
        if fresh.source_ts_ms < 0 {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "source_ts_ms",
                reason: "the timestamp cannot be negative".to_owned(),
            }));
        }
        Ok(Self {
            integration_id: fresh.integration_id,
            chat_key: chat_key.to_owned(),
            chat_alias: non_empty(fresh.chat_alias),
            target_external_id: target.to_owned(),
            reactor_key: reactor.to_owned(),
            reactor_kind: fresh.reactor_kind,
            reactor_alias: non_empty(fresh.reactor_alias),
            reactor_name: non_empty(fresh.reactor_name),
            emoji: fresh.emoji.to_owned(),
            source_ts_ms: fresh.source_ts_ms,
            source_ts_precision: fresh.source_ts_precision,
            source_event_id: event.to_owned(),
            operator_actor_id: non_empty(fresh.operator_actor_id),
            operator_name: non_empty(fresh.operator_name),
            source: fresh.source,
            requested_at_ms: fresh.requested_at_ms.unwrap_or(now),
        })
    }

    fn row(&self) -> ReactionRow {
        ReactionRow {
            reactor_key: self.reactor_key.clone(),
            reactor_kind: self.reactor_kind,
            reactor_alias: self.reactor_alias.clone(),
            reactor_name: self.reactor_name.clone(),
            emoji: self.emoji.clone(),
            source_ts_ms: self.source_ts_ms,
            source_ts_precision: self.source_ts_precision,
            source_event_id: self.source_event_id.clone(),
            operator_actor_id: self.operator_actor_id.clone(),
            operator_name: self.operator_name.clone(),
        }
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn order_of(row: &ReactionRow) -> (i64, u8, String) {
    (
        row.source_ts_precision.normalise(row.source_ts_ms),
        row.source_ts_precision.rank(),
        row.source_event_id.clone(),
    )
}

fn emoji_group(emoji: &str) -> String {
    emoji.replace(VARIATION_SELECTOR_16, "")
}

fn visible_signature(conn: &Connection, org: &str, message: &str) -> TransitionOutcome<String> {
    let mut statement = conn.prepare(
        "SELECT reactor_key, emoji, source_ts_ms, ts_precision, source_event_id
           FROM message_reactions
          WHERE org_id = ?1 AND message_id = ?2 AND emoji <> ''",
    )?;
    let rows = statement.query_map(params![org, message], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        ))
    })?;
    let mut latest: HashMap<String, ((i64, u8, String), String)> = HashMap::new();
    for row in rows {
        let (reactor, emoji, timestamp, precision, event) = row?;
        let precision = TimestampPrecision::from_text(&precision)?;
        let order = (precision.normalise(timestamp), precision.rank(), event);
        match latest.get(&reactor) {
            Some((existing, _)) if *existing >= order => {}
            _ => {
                latest.insert(reactor, (order, emoji));
            }
        }
    }
    let mut entries: Vec<(String, String)> = latest
        .into_iter()
        .map(|(reactor, (_, emoji))| (reactor, emoji))
        .collect();
    entries.sort();
    Ok(entries
        .into_iter()
        .map(|(reactor, emoji)| format!("{reactor}{SIGNATURE_UNIT}{emoji}"))
        .collect::<Vec<_>>()
        .join(&SIGNATURE_ENTRY.to_string()))
}

fn bump_and_publish(
    conn: &Connection,
    org: &str,
    message: &str,
    conversation: &str,
    now: i64,
) -> TransitionOutcome<u64> {
    let revision: i64 = conn
        .query_row(
            "UPDATE messages SET reactions_revision = reactions_revision + 1
              WHERE org_id = ?1 AND id = ?2
              RETURNING reactions_revision",
            params![org, message],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
        .ok_or_else(|| {
            StoreError::Internal(
                "a reaction changed a message that is no longer in the database".to_owned(),
            )
        })?;
    let payload = serde_json::json!({
        "conversation_id": conversation,
        "message_id": message,
        "revision": revision,
    });
    write_org_event(
        conn,
        org,
        Some(conversation),
        EVENT_MESSAGE_REACTIONS,
        &payload.to_string(),
        now,
    )?;
    Ok(u64::try_from(revision).unwrap_or(0))
}

fn current_revision(conn: &Connection, org: &str, message: &str) -> TransitionOutcome<Option<u64>> {
    let revision: Option<i64> = conn
        .query_row(
            "SELECT reactions_revision FROM messages WHERE org_id = ?1 AND id = ?2",
            params![org, message],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(revision.map(|value| u64::try_from(value.max(0)).unwrap_or(0)))
}

impl Reactions<'_> {
    pub fn apply(&self, org: OrgId, fresh: NewReaction<'_>) -> TransitionOutcome<ReactionApply> {
        let now = self.0.now();
        let text_org = org.to_string();
        let reaction = OwnedReaction::from_input(fresh, now)?;
        self.0
            .write(move |conn| apply_in(conn, &text_org, &reaction, now))
    }

    pub fn reactions_for(
        &self,
        org: OrgId,
        conversation: ConversationId,
        messages: &[MessageId],
    ) -> TransitionOutcome<HashMap<MessageId, MessageReactions>> {
        if messages.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let values: Vec<String> = messages.iter().map(MessageId::to_string).collect();
        self.0
            .read(move |conn| reactions_for_in(conn, &text_org, &text_conversation, &values))
    }

    pub fn target_for(
        &self,
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
    ) -> TransitionOutcome<Option<ReactionTarget>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        let text_message = message.to_string();
        self.0.read(move |conn| {
            let found = conn
                .query_row(
                    "SELECT integration_id, chat_key, chat_alias, external_id, remote_jid,
                            from_me, participant
                       FROM message_channel_refs
                      WHERE org_id = ?1 AND conversation_id = ?2 AND message_id = ?3
                      ORDER BY part_seq ASC, created_at ASC, external_id ASC
                      LIMIT 1",
                    params![text_org, text_conversation, text_message],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<String>>(4)?,
                            row.get::<_, i64>(5)?,
                            row.get::<_, Option<String>>(6)?,
                        ))
                    },
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((
                integration,
                chat_key,
                chat_alias,
                external_id,
                remote_jid,
                from_me,
                participant,
            )) = found
            else {
                return Ok(None);
            };
            let integration_id: IntegrationId =
                integration.parse().map_err(|error: DomainError| {
                    StoreError::Internal(format!(
                        "invalid integration id in the database: {error:?}"
                    ))
                })?;
            Ok(Some(ReactionTarget {
                integration_id,
                chat_key,
                chat_alias,
                external_id,
                remote_jid,
                from_me: from_me != 0,
                participant,
            }))
        })
    }

    pub fn reconciliation_chats(
        &self,
        org: OrgId,
        integration: IntegrationId,
        scope: ReactionChatScope,
    ) -> TransitionOutcome<Vec<ReactionChat>> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        self.0.read(move |conn| {
            reconciliation_chats_in(conn, &text_org, &text_integration, scope, now)
        })
    }

    pub fn mark_dirty(
        &self,
        org: OrgId,
        integration: IntegrationId,
        chat_key: &str,
    ) -> TransitionOutcome<()> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let chat_key = chat_key.trim().to_owned();
        if chat_key.is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "chat_key",
                reason: "the value cannot be empty".to_owned(),
            }));
        }
        self.0.write(move |conn| {
            let known: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM conversations
                      WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
                      LIMIT 1",
                    params![&text_org, &text_integration, &chat_key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if known.is_none() {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "chat_key",
                    reason: "there is no conversation for this chat".to_owned(),
                }));
            }
            conn.execute(
                "INSERT INTO message_reaction_dirty_chats
                    (org_id, integration_id, chat_key, marked_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (org_id, integration_id, chat_key)
                 DO UPDATE SET marked_at = excluded.marked_at",
                params![text_org, text_integration, chat_key, now],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn clear_dirty(
        &self,
        org: OrgId,
        integration: IntegrationId,
        chat_key: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let chat_key = chat_key.trim().to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "DELETE FROM message_reaction_dirty_chats
                  WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3",
                params![text_org, text_integration, chat_key],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn is_dirty(
        &self,
        org: OrgId,
        integration: IntegrationId,
        chat_key: &str,
    ) -> TransitionOutcome<bool> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let chat_key = chat_key.trim().to_owned();
        self.0.read(move |conn| {
            let found: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM message_reaction_dirty_chats
                      WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                      LIMIT 1",
                    params![text_org, text_integration, chat_key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            Ok(found.is_some())
        })
    }

    pub fn purge(&self, org: OrgId) -> TransitionOutcome<ReactionPurge> {
        let now = self.0.now();
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let held = conn.execute(
                "DELETE FROM message_reaction_events
                  WHERE org_id = ?1
                    AND EXISTS (SELECT 1 FROM message_reaction_pending p
                                 WHERE p.org_id = ?1
                                   AND p.integration_id = message_reaction_events.integration_id
                                   AND p.chat_key = message_reaction_events.chat_key
                                   AND p.target_external_id =
                                       message_reaction_events.target_external_id
                                   AND p.source_event_id = message_reaction_events.source_event_id
                                   AND p.reactor_key = message_reaction_events.reactor_key
                                   AND p.expires_at <= ?2)",
                params![&text_org, now],
            )? as u64;
            let aged = conn.execute(
                "DELETE FROM message_reaction_events
                  WHERE org_id = ?1 AND created_at < ?2",
                params![&text_org, now - REACTION_LEDGER_RETENTION_MS],
            )? as u64;
            let pending = conn.execute(
                "DELETE FROM message_reaction_pending
                  WHERE org_id = ?1 AND expires_at <= ?2",
                params![&text_org, now],
            )? as u64;
            Ok(ReactionPurge {
                events: held + aged,
                pending,
            })
        })
    }

    pub fn cleanup_simulated(
        &self,
        org: OrgId,
        integration: IntegrationId,
        target_external_id: &str,
        envelope_prefix: &str,
    ) -> TransitionOutcome<ReactionCleanup> {
        let text_org = org.to_string();
        let text_integration = integration.to_string();
        let target = target_external_id.trim().to_owned();
        let pattern = format!("{}%", escape_like(envelope_prefix.trim()));
        self.0.write(move |conn| {
            let filter = "org_id = ?1 AND integration_id = ?2 AND target_external_id = ?3
                          AND source_event_id LIKE ?4 ESCAPE '\\'";
            let events = conn.execute(
                &format!("DELETE FROM message_reaction_events WHERE {filter}"),
                params![text_org, text_integration, target, pattern],
            )? as u64;
            let pending = conn.execute(
                &format!("DELETE FROM message_reaction_pending WHERE {filter}"),
                params![text_org, text_integration, target, pattern],
            )? as u64;
            let reactions = conn.execute(
                &format!("DELETE FROM message_reactions WHERE {filter}"),
                params![text_org, text_integration, target, pattern],
            )? as u64;
            Ok(ReactionCleanup {
                events,
                pending,
                reactions,
            })
        })
    }
}

fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn apply_in(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
    now: i64,
) -> TransitionOutcome<ReactionApply> {
    let known = conn
        .query_row(
            "SELECT message_id, conversation_id FROM message_channel_refs
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3 AND external_id = ?4",
            params![
                org,
                reaction.integration_id.to_string(),
                reaction.chat_key,
                reaction.target_external_id
            ],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;

    let Some((message_id, conversation_id)) = known else {
        if reaction.source == ReactionSource::Webhook && chat_has_conversation(conn, org, reaction)?
        {
            let situation = match hold_pending(conn, org, reaction, now)? {
                PendingHold::Held => ReactionApplyOutcome::Pending,
                PendingHold::Superseded => ReactionApplyOutcome::Ignored,
                PendingHold::Duplicate => ReactionApplyOutcome::Duplicate,
            };
            return Ok(applied(situation, None, None, None, false));
        }
        return Ok(applied(
            ReactionApplyOutcome::Dropped,
            None,
            None,
            None,
            false,
        ));
    };

    if !record_ledger(conn, org, reaction, now)? {
        return Ok(applied(
            ReactionApplyOutcome::Duplicate,
            None,
            None,
            None,
            false,
        ));
    }
    persist_ref_alias(conn, org, reaction)?;
    purge_expired_pending_for(conn, org, reaction, now)?;

    conn.execute(
        "DELETE FROM message_reaction_pending
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3 AND target_external_id = ?4",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            reaction.target_external_id
        ],
    )?;

    let target = RowTarget {
        org,
        integration_id: reaction.integration_id,
        chat_key: &reaction.chat_key,
        target_external_id: &reaction.target_external_id,
        message_id: &message_id,
    };
    let before = visible_signature(conn, org, &message_id)?;
    let written = write_row(
        conn,
        &target,
        &reaction.row(),
        reaction.source,
        reaction.requested_at_ms,
        now,
    )?;
    let after = visible_signature(conn, org, &message_id)?;
    let visible_changed = before != after;
    let revision = if visible_changed {
        Some(bump_and_publish(
            conn,
            org,
            &message_id,
            &conversation_id,
            now,
        )?)
    } else {
        current_revision(conn, org, &message_id)?
    };
    let situation = if written {
        ReactionApplyOutcome::Applied
    } else {
        ReactionApplyOutcome::Ignored
    };
    Ok(applied(
        situation,
        Some(message_id),
        Some(conversation_id),
        revision,
        visible_changed,
    ))
}

fn record_ledger(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
    now: i64,
) -> TransitionOutcome<bool> {
    conn.execute(
        "INSERT OR IGNORE INTO message_reaction_events
            (org_id, integration_id, chat_key, source_event_id, reactor_key,
             target_external_id, emoji, source_ts_ms, ts_precision, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            reaction.source_event_id,
            reaction.reactor_key,
            reaction.target_external_id,
            reaction.emoji,
            reaction.source_ts_ms,
            reaction.source_ts_precision.as_text(),
            now
        ],
    )?;
    Ok(conn.changes() > 0)
}

fn update_ref_alias(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    chat_key: &str,
    external_id: &str,
    alias: &str,
) -> TransitionOutcome<()> {
    conn.execute(
        "UPDATE message_channel_refs SET chat_alias = COALESCE(chat_alias, ?5)
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3 AND external_id = ?4",
        params![org, integration_id, chat_key, external_id, alias],
    )
    .map(|_| ())
    .map_err(StoreError::from)
}

fn persist_ref_alias(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
) -> TransitionOutcome<()> {
    let Some(alias) = reaction.chat_alias.as_deref() else {
        return Ok(());
    };
    update_ref_alias(
        conn,
        org,
        &reaction.integration_id.to_string(),
        &reaction.chat_key,
        &reaction.target_external_id,
        alias,
    )
}

fn applied(
    situation: ReactionApplyOutcome,
    message_id: Option<String>,
    conversation_id: Option<String>,
    revision: Option<u64>,
    visible_changed: bool,
) -> ReactionApply {
    ReactionApply {
        outcome: situation,
        message_id: message_id.and_then(|value| value.parse().ok()),
        conversation_id: conversation_id.and_then(|value| value.parse().ok()),
        revision,
        visible_changed,
    }
}

fn chat_has_conversation(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
) -> TransitionOutcome<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM conversations
              WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3
              LIMIT 1",
            params![org, reaction.integration_id.to_string(), reaction.chat_key],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.is_some())
}

enum PendingHold {
    Held,
    Superseded,
    Duplicate,
}

fn ledger_row_exists(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
) -> TransitionOutcome<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM message_reaction_events
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                AND source_event_id = ?4 AND reactor_key = ?5
              LIMIT 1",
            params![
                org,
                reaction.integration_id.to_string(),
                reaction.chat_key,
                reaction.source_event_id,
                reaction.reactor_key
            ],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    Ok(found.is_some())
}

fn delete_pending_ledger(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
    previous_event: &str,
) -> TransitionOutcome<()> {
    if previous_event == reaction.source_event_id {
        return Ok(());
    }
    conn.execute(
        "DELETE FROM message_reaction_events
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
            AND source_event_id = ?4 AND reactor_key = ?5 AND target_external_id = ?6",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            previous_event,
            reaction.reactor_key,
            reaction.target_external_id
        ],
    )
    .map(|_| ())
    .map_err(StoreError::from)
}

fn hold_pending(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
    now: i64,
) -> TransitionOutcome<PendingHold> {
    purge_expired_pending_for(conn, org, reaction, now)?;
    if ledger_row_exists(conn, org, reaction)? {
        return Ok(PendingHold::Duplicate);
    }
    let existing = conn
        .query_row(
            "SELECT source_ts_ms, ts_precision, source_event_id
               FROM message_reaction_pending
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                AND target_external_id = ?4 AND reactor_key = ?5",
            params![
                org,
                reaction.integration_id.to_string(),
                reaction.chat_key,
                reaction.target_external_id,
                reaction.reactor_key
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let previous_event = if let Some((timestamp, precision, event)) = existing {
        let precision = TimestampPrecision::from_text(&precision)?;
        let existing_order = (
            precision.normalise(timestamp),
            precision.rank(),
            event.clone(),
        );
        if order_of(&reaction.row()) <= existing_order {
            return Ok(PendingHold::Superseded);
        }
        Some(event)
    } else {
        None
    };
    if !record_ledger(conn, org, reaction, now)? {
        return Ok(PendingHold::Duplicate);
    }
    if let Some(previous_event) = previous_event.as_deref() {
        delete_pending_ledger(conn, org, reaction, previous_event)?;
    }
    conn.execute(
        "INSERT INTO message_reaction_pending
            (org_id, integration_id, chat_key, chat_alias, target_external_id, reactor_key,
             reactor_kind, reactor_alias, reactor_name, emoji, source_ts_ms, ts_precision,
             source_event_id, operator_actor_id, operator_name, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT (org_id, integration_id, chat_key, target_external_id, reactor_key)
         DO UPDATE SET
             chat_alias = COALESCE(excluded.chat_alias, message_reaction_pending.chat_alias),
             reactor_kind = excluded.reactor_kind,
             reactor_alias = excluded.reactor_alias,
             reactor_name = excluded.reactor_name,
             emoji = excluded.emoji,
             source_ts_ms = excluded.source_ts_ms,
             ts_precision = excluded.ts_precision,
             source_event_id = excluded.source_event_id,
             operator_actor_id = excluded.operator_actor_id,
             operator_name = excluded.operator_name,
             created_at = excluded.created_at,
             expires_at = excluded.expires_at",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            reaction.chat_alias,
            reaction.target_external_id,
            reaction.reactor_key,
            reaction.reactor_kind.as_text(),
            reaction.reactor_alias,
            reaction.reactor_name,
            reaction.emoji,
            reaction.source_ts_ms,
            reaction.source_ts_precision.as_text(),
            reaction.source_event_id,
            reaction.operator_actor_id,
            reaction.operator_name,
            now,
            now + REACTION_PENDING_TTL_MS
        ],
    )
    .map_err(StoreError::from)?;
    Ok(PendingHold::Held)
}

fn purge_expired_pending_for(
    conn: &Connection,
    org: &str,
    reaction: &OwnedReaction,
    now: i64,
) -> TransitionOutcome<()> {
    conn.execute(
        "DELETE FROM message_reaction_events
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
            AND reactor_key = ?5
            AND EXISTS (SELECT 1 FROM message_reaction_pending p
                         WHERE p.org_id = ?1 AND p.integration_id = ?2 AND p.chat_key = ?3
                           AND p.target_external_id = ?4 AND p.reactor_key = ?5
                           AND p.source_event_id = message_reaction_events.source_event_id
                           AND p.expires_at <= ?6)",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            reaction.target_external_id,
            reaction.reactor_key,
            now
        ],
    )?;
    conn.execute(
        "DELETE FROM message_reaction_pending
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
            AND target_external_id = ?4 AND reactor_key = ?5 AND expires_at <= ?6",
        params![
            org,
            reaction.integration_id.to_string(),
            reaction.chat_key,
            reaction.target_external_id,
            reaction.reactor_key,
            now
        ],
    )
    .map(|_| ())
    .map_err(StoreError::from)
}

fn write_row(
    conn: &Connection,
    target: &RowTarget<'_>,
    row: &ReactionRow,
    source: ReactionSource,
    requested_at_ms: i64,
    now: i64,
) -> TransitionOutcome<bool> {
    let existing = conn
        .query_row(
            "SELECT source_ts_ms, ts_precision, source_event_id, updated_at
               FROM message_reactions
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                AND target_external_id = ?4 AND reactor_key = ?5",
            params![
                target.org,
                target.integration_id.to_string(),
                target.chat_key,
                target.target_external_id,
                row.reactor_key
            ],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    if let Some((timestamp, precision, event, updated_at)) = existing {
        let wins = if source == ReactionSource::Console {
            updated_at <= requested_at_ms
        } else {
            let precision = TimestampPrecision::from_text(&precision)?;
            let existing_order = (precision.normalise(timestamp), precision.rank(), event);
            order_of(row) > existing_order
        };
        if !wins {
            return Ok(false);
        }
    }
    conn.execute(
        "INSERT INTO message_reactions
            (org_id, integration_id, chat_key, target_external_id, reactor_key, message_id,
             reactor_kind, reactor_alias, reactor_name, emoji, source_ts_ms, ts_precision,
             source_event_id, operator_actor_id, operator_name, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT (org_id, integration_id, chat_key, target_external_id, reactor_key)
         DO UPDATE SET
             message_id = excluded.message_id,
             reactor_kind = excluded.reactor_kind,
             reactor_alias = excluded.reactor_alias,
             reactor_name = excluded.reactor_name,
             emoji = excluded.emoji,
             source_ts_ms = excluded.source_ts_ms,
             ts_precision = excluded.ts_precision,
             source_event_id = excluded.source_event_id,
             operator_actor_id = excluded.operator_actor_id,
             operator_name = excluded.operator_name,
             updated_at = excluded.updated_at",
        params![
            target.org,
            target.integration_id.to_string(),
            target.chat_key,
            target.target_external_id,
            row.reactor_key,
            target.message_id,
            row.reactor_kind.as_text(),
            row.reactor_alias,
            row.reactor_name,
            row.emoji,
            row.source_ts_ms,
            row.source_ts_precision.as_text(),
            row.source_event_id,
            row.operator_actor_id,
            row.operator_name,
            now
        ],
    )
    .map_err(StoreError::from)?;
    Ok(true)
}

fn reactions_for_in(
    conn: &Connection,
    org: &str,
    conversation: &str,
    messages: &[String],
) -> TransitionOutcome<HashMap<MessageId, MessageReactions>> {
    let placeholders = (3..=messages.len() + 2)
        .map(|position| format!("?{position}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut parameters: Vec<rusqlite::types::Value> = vec![
        rusqlite::types::Value::Text(org.to_owned()),
        rusqlite::types::Value::Text(conversation.to_owned()),
    ];
    parameters.extend(
        messages
            .iter()
            .map(|id| rusqlite::types::Value::Text(id.clone())),
    );

    let mut revisions: HashMap<String, u64> = HashMap::new();
    {
        let mut statement = conn.prepare(&format!(
            "SELECT id, reactions_revision FROM messages
              WHERE org_id = ?1 AND conversation_id = ?2 AND id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (id, revision) = row?;
            revisions.insert(id, u64::try_from(revision.max(0)).unwrap_or(0));
        }
    }
    if revisions.is_empty() {
        return Ok(HashMap::new());
    }

    let mut reactable: HashMap<String, ()> = HashMap::new();
    {
        let mut statement = conn.prepare(&format!(
            "SELECT DISTINCT message_id FROM message_channel_refs
              WHERE org_id = ?1 AND conversation_id = ?2 AND message_id IN ({placeholders})"
        ))?;
        let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
            row.get::<_, String>(0)
        })?;
        for row in rows {
            reactable.insert(row?, ());
        }
    }

    let mut rows_by_message: HashMap<String, Vec<ReactionRow>> = HashMap::new();
    {
        let mut statement = conn.prepare(&format!(
            "SELECT r.message_id, r.reactor_key, r.reactor_kind, r.reactor_alias,
                    r.reactor_name, r.emoji, r.source_ts_ms, r.ts_precision, r.source_event_id,
                    r.operator_actor_id, r.operator_name
               FROM message_reactions r
               JOIN messages m ON m.org_id = r.org_id AND m.id = r.message_id
              WHERE r.org_id = ?1 AND m.conversation_id = ?2
                AND r.message_id IN ({placeholders}) AND r.emoji <> ''"
        ))?;
        let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
            let kind = ReactorKind::from_text(&row.get::<_, String>(2)?).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            let precision =
                TimestampPrecision::from_text(&row.get::<_, String>(7)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        7,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
            Ok((
                row.get::<_, String>(0)?,
                ReactionRow {
                    reactor_key: row.get(1)?,
                    reactor_kind: kind,
                    reactor_alias: row.get(3)?,
                    reactor_name: row.get(4)?,
                    emoji: row.get(5)?,
                    source_ts_ms: row.get(6)?,
                    source_ts_precision: precision,
                    source_event_id: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
                    operator_actor_id: row.get(9)?,
                    operator_name: row.get(10)?,
                },
            ))
        })?;
        for row in rows {
            let (message, reaction) = row?;
            rows_by_message.entry(message).or_default().push(reaction);
        }
    }

    let mut output = HashMap::new();
    for (text_id, revision) in revisions {
        let Ok(id) = text_id.parse::<MessageId>() else {
            continue;
        };
        let rows = rows_by_message.remove(&text_id).unwrap_or_default();
        output.insert(
            id,
            MessageReactions {
                reactions: aggregate(rows),
                reactions_revision: revision,
                can_react: reactable.contains_key(&text_id),
            },
        );
    }
    Ok(output)
}

fn aggregate(rows: Vec<ReactionRow>) -> Vec<ReactionGroup> {
    let mut latest: HashMap<String, ReactionRow> = HashMap::new();
    for row in rows {
        let wins = match latest.get(&row.reactor_key) {
            Some(existing) => order_of(&row) > order_of(existing),
            None => true,
        };
        if wins {
            latest.insert(row.reactor_key.clone(), row);
        }
    }
    let mut participants: Vec<String> = latest
        .values()
        .filter(|row| row.reactor_kind == ReactorKind::Participant)
        .map(|row| row.reactor_key.clone())
        .collect();
    participants.sort();
    let number_of = |reactor: &str| {
        participants
            .iter()
            .position(|candidate| candidate == reactor)
            .map(|index| index as u32 + 1)
    };

    let mut grouped: HashMap<String, Vec<ReactionRow>> = HashMap::new();
    for row in latest.into_values() {
        grouped
            .entry(emoji_group(&row.emoji))
            .or_default()
            .push(row);
    }

    let mut groups: Vec<ReactionGroup> = grouped
        .into_values()
        .map(|mut rows| {
            rows.sort_by_key(order_of);
            let emoji = rows.last().map(|row| row.emoji.clone()).unwrap_or_default();
            let mut reactors: Vec<(u8, bool, String, u32, String, ReactionActor)> = rows
                .into_iter()
                .map(|row| {
                    let actor = ReactionActor {
                        kind: row.reactor_kind,
                        participant_number: number_of(&row.reactor_key),
                        name: row.reactor_name,
                        operator_actor_id: row.operator_actor_id,
                        operator_name: row.operator_name,
                    };
                    (
                        kind_rank(row.reactor_kind),
                        actor.name.is_none(),
                        actor.name.clone().unwrap_or_default(),
                        actor.participant_number.unwrap_or(u32::MAX),
                        row.reactor_key,
                        actor,
                    )
                })
                .collect();
            reactors.sort_by(|left, right| {
                (left.0, left.1, &left.2, left.3, &left.4)
                    .cmp(&(right.0, right.1, &right.2, right.3, &right.4))
            });
            let reactors: Vec<ReactionActor> = reactors.into_iter().map(|entry| entry.5).collect();
            ReactionGroup {
                emoji,
                count: reactors.len() as u64,
                reactors,
            }
        })
        .collect();
    groups.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.emoji.cmp(&right.emoji))
    });
    groups
}

fn kind_rank(kind: ReactorKind) -> u8 {
    match kind {
        ReactorKind::Account => 0,
        ReactorKind::Contact => 1,
        ReactorKind::Participant => 2,
    }
}

fn reconciliation_chats_in(
    conn: &Connection,
    org: &str,
    integration: &str,
    scope: ReactionChatScope,
    now: i64,
) -> TransitionOutcome<Vec<ReactionChat>> {
    let limit = i64::from(LIMIT_RECONCILIATION_CHATS);
    let rows = match scope {
        ReactionChatScope::Startup => {
            let window = now - REACTION_STARTUP_WINDOW_MS;
            let mut statement = conn.prepare(
                "SELECT c.id, c.external_peer,
                        (SELECT r.chat_alias FROM message_channel_refs r
                          WHERE r.org_id = c.org_id AND r.integration_id = c.integration_id
                            AND r.chat_key = c.external_peer AND r.chat_alias IS NOT NULL
                          ORDER BY r.created_at DESC LIMIT 1),
                        (SELECT r.remote_jid FROM message_channel_refs r
                          WHERE r.org_id = c.org_id AND r.integration_id = c.integration_id
                            AND r.chat_key = c.external_peer AND r.remote_jid IS NOT NULL
                          ORDER BY r.created_at DESC LIMIT 1)
                   FROM conversations c
                  WHERE c.org_id = ?1 AND c.integration_id = ?2
                    AND c.external_peer IS NOT NULL AND c.external_peer <> ''
                    AND COALESCE(c.last_message_at, c.updated_at, c.created_at) >= ?3
                  ORDER BY COALESCE(c.last_message_at, c.updated_at, c.created_at) DESC, c.id
                  LIMIT ?4",
            )?;
            statement
                .query_map(params![org, integration, window, limit], chat_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        }
        ReactionChatScope::Periodic => {
            let window = now - REACTION_PERIODIC_WINDOW_MS;
            let mut statement = conn.prepare(
                "SELECT c.id, c.external_peer,
                        (SELECT r.chat_alias FROM message_channel_refs r
                          WHERE r.org_id = c.org_id AND r.integration_id = c.integration_id
                            AND r.chat_key = c.external_peer AND r.chat_alias IS NOT NULL
                          ORDER BY r.created_at DESC LIMIT 1),
                        (SELECT r.remote_jid FROM message_channel_refs r
                          WHERE r.org_id = c.org_id AND r.integration_id = c.integration_id
                            AND r.chat_key = c.external_peer AND r.remote_jid IS NOT NULL
                          ORDER BY r.created_at DESC LIMIT 1)
                   FROM conversations c
                  WHERE c.org_id = ?1 AND c.integration_id = ?2
                    AND c.external_peer IS NOT NULL AND c.external_peer <> ''
                    AND (
                        COALESCE(c.last_message_at, 0) >= ?3
                        OR EXISTS (SELECT 1 FROM message_reactions r
                                    WHERE r.org_id = c.org_id
                                      AND r.integration_id = c.integration_id
                                      AND r.chat_key = c.external_peer
                                      AND r.updated_at >= ?3)
                        OR EXISTS (SELECT 1 FROM message_reaction_pending p
                                    WHERE p.org_id = c.org_id
                                      AND p.integration_id = c.integration_id
                                      AND p.chat_key = c.external_peer
                                      AND p.created_at >= ?3
                                      AND p.expires_at > ?4)
                        OR EXISTS (SELECT 1 FROM message_reaction_dirty_chats d
                                    WHERE d.org_id = c.org_id
                                      AND d.integration_id = c.integration_id
                                      AND d.chat_key = c.external_peer)
                    )
                  ORDER BY COALESCE(c.last_message_at, c.updated_at, c.created_at) DESC, c.id
                  LIMIT ?5",
            )?;
            statement
                .query_map(params![org, integration, window, now, limit], chat_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
        }
    };
    Ok(rows)
}

fn chat_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ReactionChat> {
    let conversation: String = row.get(0)?;
    let chat_key: String = row.get(1)?;
    let alias: Option<String> = row.get(2)?;
    let remote: Option<String> = row.get(3)?;
    let remote_jid = remote.unwrap_or_else(|| {
        if chat_key.contains('@') {
            chat_key.clone()
        } else {
            format!("{chat_key}@s.whatsapp.net")
        }
    });
    let chat_alias = alias.or_else(|| chat_key.ends_with("@lid").then(|| chat_key.clone()));
    Ok(ReactionChat {
        conversation_id: conversation.parse().map_err(|error: DomainError| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        chat_key,
        chat_alias,
        remote_jid,
    })
}

pub(crate) fn write_channel_ref(
    conn: &Connection,
    fresh: NewChannelRef<'_>,
) -> TransitionOutcome<Option<u64>> {
    let chat_key = fresh.chat_key.trim();
    let external_id = fresh.external_id.trim();
    if chat_key.is_empty() || external_id.is_empty() {
        return Ok(None);
    }
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO message_channel_refs
            (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id,
             message_id, remote_jid, from_me, participant, part_seq, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            fresh.org,
            fresh.integration_id,
            chat_key,
            fresh.chat_alias,
            external_id,
            fresh.conversation_id,
            fresh.message_id,
            fresh.remote_jid,
            if fresh.from_me { 1 } else { 0 },
            fresh.participant,
            i64::from(fresh.part_seq),
            fresh.now
        ],
    )?;
    if inserted == 0 {
        if let Some(alias) = fresh.chat_alias {
            update_ref_alias(
                conn,
                fresh.org,
                fresh.integration_id,
                chat_key,
                external_id,
                alias,
            )?;
        }
        return Ok(None);
    }
    let revision = drain_pending(
        conn,
        RefTarget {
            org: fresh.org,
            integration_id: fresh.integration_id,
            chat_key,
            target_external_id: external_id,
            conversation_id: fresh.conversation_id,
            message_id: fresh.message_id,
        },
        fresh.now,
    )?;
    let _ = link_pending_conn(
        conn,
        fresh.org,
        fresh.integration_id,
        chat_key,
        external_id,
        fresh.conversation_id,
        fresh.message_id,
        fresh.now,
    );
    Ok(revision)
}

fn drain_pending(
    conn: &Connection,
    target: RefTarget<'_>,
    now: i64,
) -> TransitionOutcome<Option<u64>> {
    let mut statement = conn.prepare(
        "SELECT reactor_key, reactor_kind, reactor_alias, reactor_name, emoji, source_ts_ms,
                ts_precision, source_event_id, operator_actor_id, operator_name, expires_at,
                chat_alias
           FROM message_reaction_pending
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
            AND target_external_id = ?4
          ORDER BY reactor_key",
    )?;
    let rows = statement.query_map(
        params![
            target.org,
            target.integration_id,
            target.chat_key,
            target.target_external_id
        ],
        |row| {
            let kind = ReactorKind::from_text(&row.get::<_, String>(1)?).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?;
            let precision =
                TimestampPrecision::from_text(&row.get::<_, String>(6)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        6,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
            Ok(PendingRow {
                row: ReactionRow {
                    reactor_key: row.get(0)?,
                    reactor_kind: kind,
                    reactor_alias: row.get(2)?,
                    reactor_name: row.get(3)?,
                    emoji: row.get(4)?,
                    source_ts_ms: row.get(5)?,
                    source_ts_precision: precision,
                    source_event_id: row.get(7)?,
                    operator_actor_id: row.get(8)?,
                    operator_name: row.get(9)?,
                },
                expires_at: row.get(10)?,
                chat_alias: row.get(11)?,
            })
        },
    )?;
    let pending = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    conn.execute(
        "DELETE FROM message_reaction_events
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
            AND EXISTS (SELECT 1 FROM message_reaction_pending p
                         WHERE p.org_id = ?1 AND p.integration_id = ?2 AND p.chat_key = ?3
                           AND p.target_external_id = ?4
                           AND p.source_event_id = message_reaction_events.source_event_id
                           AND p.reactor_key = message_reaction_events.reactor_key
                           AND p.expires_at <= ?5)",
        params![
            target.org,
            target.integration_id,
            target.chat_key,
            target.target_external_id,
            now
        ],
    )?;
    conn.execute(
        "DELETE FROM message_reaction_pending
          WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3 AND target_external_id = ?4",
        params![
            target.org,
            target.integration_id,
            target.chat_key,
            target.target_external_id
        ],
    )?;
    let live: Vec<&PendingRow> = pending
        .iter()
        .filter(|pending| pending.expires_at > now)
        .collect();
    if live.is_empty() {
        return Ok(None);
    }
    if let Some(alias) = live
        .iter()
        .find_map(|pending| pending.chat_alias.as_deref())
    {
        update_ref_alias(
            conn,
            target.org,
            target.integration_id,
            target.chat_key,
            target.target_external_id,
            alias,
        )?;
    }
    let integration: IntegrationId =
        target
            .integration_id
            .parse()
            .map_err(|error: DomainError| {
                StoreError::Internal(format!("invalid integration id in the database: {error:?}"))
            })?;
    let row_target = RowTarget {
        org: target.org,
        integration_id: integration,
        chat_key: target.chat_key,
        target_external_id: target.target_external_id,
        message_id: target.message_id,
    };
    let before = visible_signature(conn, target.org, target.message_id)?;
    for pending in live {
        write_row(
            conn,
            &row_target,
            &pending.row,
            ReactionSource::Webhook,
            now,
            now,
        )?;
    }
    let after = visible_signature(conn, target.org, target.message_id)?;
    if before == after {
        return current_revision(conn, target.org, target.message_id);
    }
    bump_and_publish(
        conn,
        target.org,
        target.message_id,
        target.conversation_id,
        now,
    )
    .map(Some)
}

pub(crate) fn conversation_chat(
    conn: &Connection,
    org: &str,
    conversation: &str,
) -> TransitionOutcome<Option<ChatInfo>> {
    let found: Option<(Option<String>, String, Option<String>)> = conn
        .query_row(
            "SELECT integration_id, channel, external_peer FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            params![org, conversation],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((integration, channel, peer)) = found else {
        return Ok(None);
    };
    if channel != "whatsapp" {
        return Ok(None);
    }
    let (Some(integration_id), Some(chat_key)) =
        (integration, peer.filter(|value| !value.is_empty()))
    else {
        return Ok(None);
    };
    Ok(Some(ChatInfo {
        integration_id,
        chat_key,
    }))
}

pub(crate) fn latest_chat_jid(
    conn: &Connection,
    org: &str,
    integration_id: &str,
    chat_key: &str,
) -> TransitionOutcome<(Option<String>, Option<String>)> {
    conn.query_row(
        "SELECT (SELECT chat_alias FROM message_channel_refs
                  WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                    AND chat_alias IS NOT NULL ORDER BY created_at DESC LIMIT 1),
                (SELECT remote_jid FROM message_channel_refs
                  WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3
                    AND remote_jid IS NOT NULL ORDER BY created_at DESC LIMIT 1)",
        params![org, integration_id, chat_key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .map_err(StoreError::from)
}

pub(crate) struct ChannelEventMeta {
    pub remote_jid: Option<String>,
    pub from_me: bool,
    pub participant: Option<String>,
    pub chat_alias: Option<String>,
}

pub(crate) fn channel_event_meta(channel: &str, event_json: &str) -> ChannelEventMeta {
    let empty = ChannelEventMeta {
        remote_jid: None,
        from_me: false,
        participant: None,
        chat_alias: None,
    };
    if channel != "whatsapp" {
        return empty;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(event_json) else {
        return empty;
    };
    let remote_jid = value
        .get("metadata")
        .and_then(|metadata| metadata.get("remote_jid"))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let from_me = value
        .get("metadata")
        .and_then(|metadata| metadata.get("from_me"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let participant = value
        .get("sender")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let chat_alias = remote_jid
        .as_deref()
        .filter(|value| value.ends_with("@lid"))
        .map(str::to_owned);
    ChannelEventMeta {
        remote_jid,
        from_me,
        participant,
        chat_alias,
    }
}
