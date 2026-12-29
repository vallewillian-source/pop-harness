use std::collections::BTreeSet;

use poph_types::OrgId;
use rusqlite::{Connection, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};

const SAVEPOINT: &str = "poph_retention";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanRetention {
    pub messages: u64,
    pub attachments: u64,
    pub turns: u64,
    pub inbox: u64,
    pub outbox: u64,
    pub conversations: u64,
    pub reaction_events: u64,
    pub reaction_pending: u64,
    pub reaction_dirty_chats: u64,
    pub reply_thumbnails: u64,
    pub document_links: u64,
    pub conversation_ids: Vec<String>,
    pub hashes_referenciados: Vec<String>,
}

pub struct Retention<'a>(pub(crate) &'a Store);

impl Retention<'_> {
    pub fn scan_table(
        &self,
        org: OrgId,
        cutoff_ms: i64,
        simulate: bool,
    ) -> TransitionOutcome<ScanRetention> {
        let text = org.to_string();
        let now = self.0.now();
        self.0.write(move |conn| {
            conn.execute_batch(&format!("SAVEPOINT {SAVEPOINT}"))?;
            let result = scan_in_transaction(conn, &text, cutoff_ms, now);
            let closing = if result.is_ok() && !simulate {
                format!("RELEASE {SAVEPOINT}")
            } else {
                format!("ROLLBACK TO {SAVEPOINT}; RELEASE {SAVEPOINT}")
            };
            conn.execute_batch(&closing).map_err(StoreError::from)?;
            result
        })
    }
}

fn scan_in_transaction(
    conn: &Connection,
    org: &str,
    cutoff: i64,
    now: i64,
) -> TransitionOutcome<ScanRetention> {
    let mut scan = ScanRetention::default();
    let mut conversations: BTreeSet<String> = BTreeSet::new();

    {
        let mut statement = conn.prepare(
            "SELECT DISTINCT conversation_id FROM messages
             WHERE org_id = ?1 AND created_at < ?2
               AND NOT EXISTS (SELECT 1 FROM attachments a
                                WHERE a.org_id = messages.org_id
                                  AND a.message_id = messages.id
                                  AND a.media_state = 'pending')",
        )?;
        let rows = statement.query_map(params![org, cutoff], |row| row.get::<_, String>(0))?;
        for row in rows {
            conversations.insert(row?);
        }
    }

    scan.reply_thumbnails = conn.execute(
        "UPDATE message_replies
            SET thumb_mime = NULL, thumb_data = NULL
          WHERE org_id = ?1
            AND (thumb_mime IS NOT NULL OR thumb_data IS NOT NULL)
            AND quoted_message_id IN (
                SELECT m.id FROM messages m
                 WHERE m.org_id = ?1 AND m.created_at < ?2
                   AND NOT EXISTS (SELECT 1 FROM attachments a
                                    WHERE a.org_id = m.org_id AND a.message_id = m.id
                                      AND a.media_state = 'pending'))",
        params![org, cutoff],
    )? as u64;

    scan.attachments = conn.execute(
        "DELETE FROM attachments
          WHERE org_id = ?1
            AND message_id IN (
                SELECT m.id FROM messages m
                 WHERE m.org_id = ?1 AND m.created_at < ?2
                   AND NOT EXISTS (SELECT 1 FROM attachments a
                                    WHERE a.org_id = m.org_id AND a.message_id = m.id
                                      AND a.media_state = 'pending'))",
        params![org, cutoff],
    )? as u64;
    scan.messages = conn.execute(
        "DELETE FROM messages
          WHERE org_id = ?1 AND created_at < ?2
            AND NOT EXISTS (SELECT 1 FROM attachments a
                             WHERE a.org_id = messages.org_id AND a.message_id = messages.id
                               AND a.media_state = 'pending')",
        params![org, cutoff],
    )? as u64;

    scan.outbox = conn.execute(
        "DELETE FROM outbox
          WHERE org_id = ?1 AND state = 'sent' AND COALESCE(sent_at, created_at) < ?2",
        params![org, cutoff],
    )? as u64;

    scan.inbox = conn.execute(
        "DELETE FROM inbox
          WHERE org_id = ?1 AND processed_at IS NOT NULL AND processed_at < ?2",
        params![org, cutoff],
    )? as u64;

    let held = conn.execute(
        "DELETE FROM message_reaction_events
          WHERE org_id = ?1
            AND EXISTS (SELECT 1 FROM message_reaction_pending p
                         WHERE p.org_id = ?1
                           AND p.integration_id = message_reaction_events.integration_id
                           AND p.chat_key = message_reaction_events.chat_key
                           AND p.target_external_id = message_reaction_events.target_external_id
                           AND p.source_event_id = message_reaction_events.source_event_id
                           AND p.reactor_key = message_reaction_events.reactor_key
                           AND p.expires_at <= ?2)",
        params![org, now],
    )? as u64;

    scan.reaction_pending = conn.execute(
        "DELETE FROM message_reaction_pending WHERE org_id = ?1 AND expires_at <= ?2",
        params![org, now],
    )? as u64;

    scan.reaction_events = held
        + conn.execute(
            "DELETE FROM message_reaction_events WHERE org_id = ?1 AND created_at < ?2",
            params![
                org,
                now - crate::repos::reactions::REACTION_LEDGER_RETENTION_MS
            ],
        )? as u64;

    scan.document_links = conn.execute(
        "DELETE FROM document_links WHERE org_id = ?1 AND expires_at <= ?2",
        params![org, now],
    )? as u64;

    scan.turns = conn.execute(
        "DELETE FROM turns
          WHERE org_id = ?1
            AND state <> 'running'
            AND COALESCE(finished_at, started_at) < ?2
            AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.turn_id = turns.id)
            AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.turn_id = turns.id)",
        params![org, cutoff],
    )? as u64;

    const EMPTY: &str = "NOT EXISTS (SELECT 1 FROM messages m
                           WHERE m.org_id = conversations.org_id AND m.conversation_id = conversations.id)
        AND NOT EXISTS (SELECT 1 FROM turns t
                           WHERE t.org_id = conversations.org_id AND t.conversation_id = conversations.id)
        AND NOT EXISTS (SELECT 1 FROM outbox o
                           WHERE o.org_id = conversations.org_id AND o.conversation_id = conversations.id)
        AND NOT EXISTS (SELECT 1 FROM carts k
                           WHERE k.org_id = conversations.org_id AND k.conversation_id = conversations.id)";
    {
        let mut statement = conn.prepare(&format!(
            "SELECT id FROM conversations
              WHERE org_id = ?1 AND created_at < ?2 AND {EMPTY}"
        ))?;
        let rows = statement.query_map(params![org, cutoff], |row| row.get::<_, String>(0))?;
        for row in rows {
            conversations.insert(row?);
        }
    }
    scan.conversations = conn.execute(
        &format!(
            "DELETE FROM conversations
              WHERE org_id = ?1 AND created_at < ?2 AND {EMPTY}"
        ),
        params![org, cutoff],
    )? as u64;

    scan.reaction_dirty_chats = conn.execute(
        "DELETE FROM message_reaction_dirty_chats
          WHERE org_id = ?1
            AND NOT EXISTS (SELECT 1 FROM conversations c
                             WHERE c.org_id = message_reaction_dirty_chats.org_id
                               AND c.integration_id = message_reaction_dirty_chats.integration_id
                               AND c.external_peer = message_reaction_dirty_chats.chat_key)",
        params![org],
    )? as u64;

    {
        let mut statement = conn.prepare(
            "SELECT sha256 FROM attachments WHERE org_id = ?1 AND sha256 <> ''
             UNION
             SELECT sha256 FROM file_library WHERE org_id = ?1 AND sha256 <> ''
             UNION
             SELECT d.sha256 FROM flow_revision_documents d
               JOIN flow_revisions r
                 ON r.org_id = d.org_id AND r.id = d.revision_id
               JOIN flows f
                 ON f.org_id = r.org_id AND r.flow_id = f.id
                AND r.number = f.current_revision
              WHERE d.org_id = ?1 AND f.status = 'active' AND d.sha256 <> ''
             UNION
             SELECT d.sha256 FROM flow_revision_documents d
               JOIN flow_executions e
                 ON e.org_id = d.org_id AND e.revision_id = d.revision_id
              WHERE d.org_id = ?1 AND d.sha256 <> '' AND e.status = 'active'
             ORDER BY 1",
        )?;
        let rows = statement.query_map(params![org], |row| row.get::<_, String>(0))?;
        for row in rows {
            scan.hashes_referenciados.push(row?);
        }
    }

    scan.conversation_ids = conversations.into_iter().collect();
    Ok(scan)
}
