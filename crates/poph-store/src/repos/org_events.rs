//! Organization event log: the append-only feed that the console consumes over SSE with
//! `Last-Event-ID`. Writers record one row per published event (`message.created`,
//! `conversation.updated`, `assignment.changed`, `read.updated`) in the same transaction that changes
//! the conversation, so the feed never misses or duplicates a change. Reading is cursor based on the
//! monotonic `seq` and always scoped to one organization.
use poph_types::OrgId;

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{NewOrgEvent, OrgEvent};
use crate::repos::{column_id, id_optional};

pub const EVENT_MESSAGE_CREATED: &str = "message.created";
pub const EVENT_CONVERSATION_UPDATED: &str = "conversation.updated";
pub const EVENT_ASSIGNMENT_CHANGED: &str = "assignment.changed";
pub const EVENT_READ_UPDATED: &str = "read.updated";

pub const LIMIT_EVENTS: usize = 1000;

const COLUMNS: &str = "seq, org_id, conversation_id, kind, payload, created_at";

pub struct OrgEvents<'a>(pub(crate) &'a Store);

impl OrgEvents<'_> {
    pub fn record(&self, org: OrgId, fresh: NewOrgEvent<'_>) -> TransitionOutcome<OrgEvent> {
        let now = self.0.now();
        let text_org = org.to_string();
        let kind = fresh.kind.to_owned();
        let payload = fresh.payload;
        let conversation = fresh.conversation_id;
        let text_conversation = conversation.map(|id| id.to_string());
        self.0.write(move |conn| {
            let seq = write(
                conn,
                &text_org,
                text_conversation.as_deref(),
                &kind,
                &payload,
                now,
            )?;
            Ok(OrgEvent {
                seq,
                org_id: org,
                conversation_id: conversation,
                kind,
                payload,
                created_at: now,
            })
        })
    }

    pub fn list_since(
        &self,
        org: OrgId,
        after: Option<u64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<OrgEvent>> {
        let text_org = org.to_string();
        let after = after.unwrap_or(0).min(i64::MAX as u64) as i64;
        let limit = i64::from(limit.clamp(1, LIMIT_EVENTS as u32));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM org_events
                  WHERE org_id = ?1 AND seq > ?2
                  ORDER BY seq LIMIT ?3"
            ))?;
            let rows = statement.query_map(rusqlite::params![text_org, after, limit], |row| {
                Ok(OrgEvent {
                    seq: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    org_id: column_id(row, 1)?,
                    conversation_id: id_optional(row, 2)?,
                    kind: row.get(3)?,
                    payload: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }
}

pub(crate) fn write(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: Option<&str>,
    kind: &str,
    payload: &str,
    now: i64,
) -> TransitionOutcome<u64> {
    conn.execute(
        "INSERT INTO org_events (org_id, conversation_id, kind, payload, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![org, conversation, kind, payload, now],
    )
    .map_err(StoreError::from)?;
    let seq = conn.last_insert_rowid();
    Ok(u64::try_from(seq).unwrap_or(0))
}
