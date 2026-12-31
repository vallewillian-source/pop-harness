//! Organization event log: the append-only feed that the console consumes over SSE with
//! `Last-Event-ID`. Writers record one row per published event (`message.created`,
//! `conversation.updated`, `assignment.changed`, `read.updated`) in the same transaction that changes
//! the conversation, so the feed never misses or duplicates a change. Reading is cursor based on the
//! monotonic `seq` and always scoped to one organization.
use poph_types::OrgId;
use rusqlite::OptionalExtension;

use super::conversations::{member_line_sql, personal_visibility_sql};
use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{NewOrgEvent, OrgEvent};
use crate::repos::{column_id, id_optional};

pub const EVENT_MESSAGE_CREATED: &str = "message.created";
pub const EVENT_MESSAGE_UPDATED: &str = "message.updated";
pub const EVENT_CONVERSATION_UPDATED: &str = "conversation.updated";
pub const EVENT_ASSIGNMENT_CHANGED: &str = "assignment.changed";
pub const EVENT_READ_UPDATED: &str = "read.updated";
pub const EVENT_MESSAGE_REACTIONS: &str = "message.reactions";
pub const EVENT_CONVERSATION_AVATAR: &str = "conversation.avatar";
pub const EVENT_AGENT_AVATAR: &str = "agent.avatar";
pub const EVENT_TURN_STARTED: &str = "turn.started";
pub const EVENT_TURN_FINISHED: &str = "turn.finished";
pub const EVENT_CONTACTS_CHANGED: &str = "contacts.changed";

pub const LIMIT_EVENTS: usize = 1000;

const COLUMNS: &str = "seq, org_id, conversation_id, kind, payload, created_at";

const COLUMNS_VISIBLE: &str = "e.seq, e.org_id, e.conversation_id, e.kind, e.payload, e.created_at";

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

    pub fn head(&self, org: OrgId) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.read(move |conn| max_seq_in(conn, &text_org))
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
            let rows = statement.query_map(rusqlite::params![text_org, after, limit], event_row)?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }

    pub fn list_visible_since(
        &self,
        org: OrgId,
        viewer: Option<&str>,
        after: Option<u64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<OrgEvent>> {
        self.list_visible_since_as(org, viewer, viewer, viewer, after, limit)
    }

    pub fn list_visible_since_as(
        &self,
        org: OrgId,
        viewer: Option<&str>,
        actor: Option<&str>,
        person: Option<&str>,
        after: Option<u64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<OrgEvent>> {
        let text_org = org.to_string();
        let after = after.unwrap_or(0).min(i64::MAX as u64) as i64;
        let limit = i64::from(limit.clamp(1, LIMIT_EVENTS as u32));
        let viewer = viewer.map(str::to_owned);
        let actor = actor.map(str::to_owned);
        let person = person.map(str::to_owned);
        self.0.read(move |conn| {
            let member = member_line_sql("c", "?3");
            let role = format!(
                "?3 IS NULL
                 OR c.assignee_id = ?3
                 OR json_extract(e.payload, '$.previous_assignee_id') = ?3
                 OR json_extract(e.payload, '$.removed_id') = ?3
                 OR (json_extract(e.payload, '$.channel') = 'internal'
                     AND json_extract(e.payload, '$.actor_id') = ?3)
                 OR {owned}
                 OR (NOT {hidden}
                     AND e.kind IN ('conversation.updated', 'assignment.changed')
                     AND json_extract(e.payload, '$.previous_target_department_id')
                         IN (SELECT department_id FROM department_memberships
                              WHERE org_id = ?1 AND actor_id = ?3))
                 OR (NOT {hidden}
                     AND (c.target_department_id IN (
                              SELECT department_id FROM department_memberships
                               WHERE org_id = ?1 AND actor_id = ?3)
                          OR (c.channel = 'internal' AND EXISTS (
                              SELECT 1 FROM conversation_participants p
                               WHERE p.conversation_id = e.conversation_id
                                 AND p.actor_id = ?3))))",
                owned = member.owned_by_actor,
                hidden = member.owned_by_other,
            );
            let visible = personal_visibility_sql("c", "?6", &role);
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_VISIBLE} FROM org_events e
                   LEFT JOIN conversations c ON c.org_id = e.org_id AND c.id = e.conversation_id
                  WHERE e.org_id = ?1 AND e.seq > ?2
                    AND (
                         (e.kind = 'contacts.changed'
                              AND (json_extract(e.payload, '$.scope') = 'org'
                                   OR EXISTS (
                                       SELECT 1 FROM integrations ci
                                        WHERE ci.org_id = e.org_id
                                          AND ci.id = json_extract(e.payload, '$.integration_id')
                                          AND (ci.owner_actor_id IS NULL
                                               OR ci.owner_actor_id = ?5))))
                         OR (e.kind <> 'contacts.changed'
                             AND (
                                 (e.conversation_id IS NULL
                                  AND e.kind IN ('integration.updated', 'agent.avatar'))
                                 OR (e.conversation_id IS NOT NULL
                                     AND c.id IS NOT NULL
                                     AND ({visible}))
                             ))
                    )
                  ORDER BY e.seq LIMIT ?4"
            ))?;
            let rows = statement.query_map(
                rusqlite::params![text_org, after, viewer, limit, actor, person],
                event_row,
            )?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }
}

pub(crate) fn max_seq_in(conn: &rusqlite::Connection, org: &str) -> TransitionOutcome<u64> {
    let seq: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM org_events WHERE org_id = ?1",
        rusqlite::params![org],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(seq).unwrap_or(0))
}

pub(crate) fn event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OrgEvent> {
    Ok(OrgEvent {
        seq: u64::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
        org_id: column_id(row, 1)?,
        conversation_id: id_optional(row, 2)?,
        kind: row.get(3)?,
        payload: row.get(4)?,
        created_at: row.get(5)?,
    })
}

pub(crate) struct MessageEvent<'a> {
    pub conversation: &'a str,
    pub message: &'a str,
    pub direction: &'a str,
    pub role: &'a str,
    pub origin: &'a str,
    pub author_id: Option<&'a str>,
}

pub(crate) fn publish_message(
    conn: &rusqlite::Connection,
    org: &str,
    event: MessageEvent<'_>,
    now: i64,
) -> TransitionOutcome<()> {
    let payload = serde_json::json!({
        "conversation_id": event.conversation,
        "message_id": event.message,
        "direction": event.direction,
        "role": event.role,
        "origin": event.origin,
        "author_id": event.author_id,
    });
    write(
        conn,
        org,
        Some(event.conversation),
        EVENT_MESSAGE_CREATED,
        &payload.to_string(),
        now,
    )
    .map(|_| ())
}

pub(crate) fn publish_message_updated(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    message: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let payload = serde_json::json!({ "message_id": message });
    write(
        conn,
        org,
        Some(conversation),
        EVENT_MESSAGE_UPDATED,
        &payload.to_string(),
        now,
    )
    .map(|_| ())
}

pub(crate) fn publish_conversation(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    now: i64,
) -> TransitionOutcome<()> {
    publish_conversation_with_previous(conn, org, conversation, None, None, now)
}

pub(crate) fn publish_conversation_with_previous(
    conn: &rusqlite::Connection,
    org: &str,
    conversation: &str,
    previous_assignee: Option<&str>,
    previous_department: Option<Option<&str>>,
    now: i64,
) -> TransitionOutcome<()> {
    let found: Option<(String, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT status, assignee_id, target_department_id FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org, conversation],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((status, assignee, department)) = found else {
        return Ok(());
    };
    let mut payload = serde_json::json!({
        "conversation_id": conversation,
        "status": status,
        "assignee_id": assignee,
        "target_department_id": department,
    });
    if let Some(previous) = previous_assignee {
        payload["previous_assignee_id"] = serde_json::json!(previous);
    }
    if let Some(previous) = previous_department {
        payload["previous_target_department_id"] = serde_json::json!(previous);
    }
    write(
        conn,
        org,
        Some(conversation),
        EVENT_CONVERSATION_UPDATED,
        &payload.to_string(),
        now,
    )
    .map(|_| ())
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
