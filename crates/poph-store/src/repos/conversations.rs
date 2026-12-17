use std::collections::HashMap;

use poph_types::{AgentId, ConversationId, DepartmentId, MessageId, OrgId};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    Conversation, ConversationAssignment, ConversationRead, ConversationReadState,
    ConversationStatus, DepartmentCount, InboxCounts, NewConversation, OperationAgentCount,
    OperationAi, OperationChannel, OperationChannels, OperationQueue, OperationSnapshot,
    OperationTeam, Page,
};
use crate::repos::org_events::{
    EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED, EVENT_READ_UPDATED,
    write as write_org_event,
};
use crate::repos::{belongs, column_id, column_u64, conflict_or_missing, id_optional};

const COLUMNS: &str = "id, org_id, agent_id, integration_id, channel, external_peer, status,
    target_department_id, summary, version, created_at, updated_at, last_message_at, client_name";

pub const LIMIT_NAME_CLIENT: usize = 100;

const OPERATION_AGENTS_LIMIT: i64 = 20;
const CHANNEL_TEST: &str = "test";
const CHANNEL_WHATSAPP: &str = "whatsapp";
const CHANNEL_STATE_CONNECTED: &str = "connected";

pub const AUTO_REOPEN_CHANNELS: [&str; 3] = ["whatsapp", "site", "test"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReopenSource<'a> {
    Customer {
        message_id: Option<&'a str>,
    },
    Human {
        actor: &'a str,
        message_id: Option<&'a str>,
    },
    Agent {
        agent: &'a str,
        turn_id: Option<&'a str>,
        message_id: Option<&'a str>,
    },
    Device {
        message_id: Option<&'a str>,
    },
    Manual {
        actor: &'a str,
        expected: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReopenOutcome {
    Reopened {
        status: ConversationStatus,
        assignee_id: Option<String>,
    },
    NotReopened,
}

pub const REASON_CLOSING_ADMIN: &str = "closed by the administrator";

pub const REASON_CLOSING_SITUATION: &str = "conversation closed by a status change";

const ACTIVITY_WINDOW_MS: i64 = 86_400_000;

pub fn normalise_name_client(raw: &str) -> Option<String> {
    let mut clean_value = String::with_capacity(raw.len());
    let mut last_was_space = true;
    for character in raw.chars() {
        if character.is_whitespace() {
            if !last_was_space {
                clean_value.push(' ');
                last_was_space = true;
            }
            continue;
        }
        if character.is_control() || is_mark_invisible(character) {
            continue;
        }
        clean_value.push(character);
        last_was_space = false;
    }
    let cut: String = clean_value
        .trim_end()
        .chars()
        .take(LIMIT_NAME_CLIENT)
        .collect::<String>();
    let cut = cut.trim_end().to_owned();
    (!cut.is_empty()).then_some(cut)
}

fn is_mark_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn write_name_client(
    conn: &rusqlite::Connection,
    text_org: &str,
    text_id: &str,
    name: &str,
    now: i64,
) -> TransitionOutcome<bool> {
    let Some(name) = normalise_name_client(name) else {
        return Ok(false);
    };
    let changed = conn
        .execute(
            "UPDATE conversations
                SET client_name = ?3, updated_at = ?4
              WHERE org_id = ?1 AND id = ?2 AND client_name IS NOT ?3",
            params![text_org, text_id, name, now],
        )
        .map_err(StoreError::from)?;
    Ok(changed > 0)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilterConversations {
    pub status: Option<ConversationStatus>,
    pub external_peer: Option<String>,
    pub last_activity_before: Option<i64>,
    pub assignee: Option<String>,
    pub unassigned: bool,
    pub department: Option<DepartmentId>,
    pub channel: Option<String>,
    pub search: Option<String>,
    pub unread_by: Option<String>,
    pub queue: bool,
    pub visibility: Option<ConversationVisibility>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationVisibility {
    pub actor_id: String,
    pub departments: Vec<DepartmentId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OrderConversations {
    #[default]
    Id,
    Recent,
}

impl Conversation {
    pub fn identifier_client(&self) -> String {
        self.external_peer
            .as_deref()
            .map(str::trim)
            .filter(|peer| !peer.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| self.id.to_string())
    }
}

type ValueSql = rusqlite::types::Value;

fn assignments_in(
    conn: &rusqlite::Connection,
    org: OrgId,
    ids: &[ConversationId],
) -> TransitionOutcome<HashMap<ConversationId, ConversationAssignment>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let text_org = org.to_string();
    let values: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    let placeholders = (2..=values.len() + 1)
        .map(|position| format!("?{position}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT id, assignee_id, assigned_at FROM conversations
          WHERE org_id = ?1 AND id IN ({placeholders})"
    );
    let mut parameters: Vec<rusqlite::types::Value> = vec![rusqlite::types::Value::Text(text_org)];
    parameters.extend(values.into_iter().map(rusqlite::types::Value::Text));
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
        Ok((
            column_id::<ConversationId>(row, 0)?,
            ConversationAssignment {
                assignee_id: row.get(1)?,
                assigned_at: row.get(2)?,
            },
        ))
    })?;
    let mut assignments = HashMap::new();
    for row in rows {
        let (id, assignment) = row?;
        assignments.insert(id, assignment);
    }
    Ok(assignments)
}

fn build_conditions(
    org: String,
    filter: &FilterConversations,
    hide_assistant: bool,
    hide_test: bool,
) -> (Vec<String>, Vec<ValueSql>) {
    let mut conditions = vec!["org_id = ?1".to_owned()];
    let mut values = vec![ValueSql::Text(org)];
    values.push(ValueSql::Text(super::CHANNEL_INTERNAL.to_owned()));
    conditions.push(format!("channel <> ?{}", values.len()));
    if hide_assistant {
        conditions.push("channel <> 'assistant'".to_owned());
    }
    if hide_test {
        values.push(ValueSql::Text(CHANNEL_TEST.to_owned()));
        conditions.push(format!("channel <> ?{}", values.len()));
    }
    if let Some(status) = filter.status {
        values.push(ValueSql::Text(status.as_text().to_owned()));
        conditions.push(format!("status = ?{}", values.len()));
    }
    if let Some(peer) = &filter.external_peer {
        values.push(ValueSql::Text(peer.clone()));
        conditions.push(format!("external_peer = ?{}", values.len()));
    }
    if let Some(limit) = filter.last_activity_before {
        values.push(ValueSql::Integer(limit));
        conditions.push(format!(
            "COALESCE(last_message_at, created_at) < ?{}",
            values.len()
        ));
    }
    if let Some(assignee) = &filter.assignee {
        values.push(ValueSql::Text(assignee.clone()));
        conditions.push(format!("assignee_id = ?{}", values.len()));
        conditions.push("(status IS NULL OR status <> 'closed')".to_owned());
    }
    if filter.unassigned {
        conditions.push("assignee_id IS NULL".to_owned());
    }
    if let Some(department) = filter.department {
        values.push(ValueSql::Text(department.to_string()));
        conditions.push(format!("target_department_id = ?{}", values.len()));
    }
    if let Some(channel) = &filter.channel {
        values.push(ValueSql::Text(channel.clone()));
        conditions.push(format!("channel = ?{}", values.len()));
    }
    if let Some(text) = &filter.search {
        values.push(ValueSql::Text(text.to_lowercase()));
        let position = values.len();
        conditions.push(format!(
            "(instr(lower(COALESCE(client_name, '')), ?{position}) > 0
              OR instr(lower(COALESCE(external_peer, '')), ?{position}) > 0
              OR instr(lower(COALESCE(summary, '')), ?{position}) > 0)"
        ));
    }
    if filter.queue {
        conditions.push("status = 'transferred'".to_owned());
        conditions.push("assignee_id IS NULL".to_owned());
        conditions.push("target_department_id IS NOT NULL".to_owned());
    }
    if let Some(actor) = &filter.unread_by {
        values.push(ValueSql::Text(actor.clone()));
        let position = values.len();
        conditions.push(unread_expression(position, "conversations"));
    }
    if let Some(visibility) = &filter.visibility {
        push_visibility(&mut conditions, &mut values, visibility);
    }
    (conditions, values)
}

fn unread_expression(actor_position: usize, table: &str) -> String {
    format!(
        "EXISTS (
            SELECT 1 FROM messages m
             WHERE m.org_id = {table}.org_id
               AND m.conversation_id = {table}.id
               AND (m.author_id IS NULL OR m.author_id <> ?{actor_position})
               AND (
                   NOT EXISTS (
                       SELECT 1 FROM conversation_reads r
                        WHERE r.conversation_id = {table}.id
                          AND r.actor_id = ?{actor_position}
                   )
                   OR EXISTS (
                       SELECT 1 FROM conversation_reads r
                        WHERE r.conversation_id = {table}.id
                          AND r.actor_id = ?{actor_position}
                          AND (
                              (r.last_read_message_id IS NOT NULL
                               AND m.id > r.last_read_message_id)
                              OR (r.last_read_message_id IS NULL
                                  AND m.created_at > r.updated_at)
                          )
                   )
               )
         )"
    )
}

fn push_visibility(
    conditions: &mut Vec<String>,
    values: &mut Vec<ValueSql>,
    visibility: &ConversationVisibility,
) {
    values.push(ValueSql::Text(visibility.actor_id.clone()));
    let position = values.len();
    if visibility.departments.is_empty() {
        conditions.push(format!(
            "(assignee_id = ?{position} OR target_department_id IS NULL)"
        ));
    } else {
        let mut marks = Vec::with_capacity(visibility.departments.len());
        for department in &visibility.departments {
            values.push(ValueSql::Text(department.to_string()));
            marks.push(format!("?{}", values.len()));
        }
        conditions.push(format!(
            "(assignee_id = ?{position} OR target_department_id IS NULL
              OR target_department_id IN ({}))",
            marks.join(", ")
        ));
    }
}

fn build_listing(
    org: String,
    filter: &FilterConversations,
    order: OrderConversations,
    after: Option<String>,
    limit: i64,
) -> (String, Vec<ValueSql>) {
    let (mut conditions, mut values) = build_conditions(org, filter, false, false);
    let ordenacao = match order {
        OrderConversations::Id => {
            if let Some(after) = after {
                values.push(ValueSql::Text(after));
                conditions.push(format!("id > ?{}", values.len()));
            }
            "id"
        }
        OrderConversations::Recent => "COALESCE(last_message_at, created_at) DESC, id DESC",
    };
    values.push(ValueSql::Integer(limit));
    let origin = if filter.external_peer.is_some() {
        "conversations INDEXED BY ix_conversations_org_peer_id"
    } else {
        "conversations"
    };
    let sql = format!(
        "SELECT {COLUMNS} FROM {origin} WHERE {} ORDER BY {ordenacao} LIMIT ?{}",
        conditions.join(" AND "),
        values.len()
    );
    (sql, values)
}

fn counters_sql(org: String, filter: &FilterConversations, actor: &str) -> (String, Vec<ValueSql>) {
    let mut counted = filter.clone();
    counted.queue = false;
    counted.unread_by = None;
    let (conditions, mut values) = build_conditions(org, &counted, false, false);
    values.push(ValueSql::Text(actor.to_owned()));
    let actor_position = values.len();
    let unread = unread_expression(actor_position, "conversations");
    let sql = format!(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN status = 'transferred' AND assignee_id IS NULL
                                   AND target_department_id IS NOT NULL
                                  THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN assignee_id = ?{actor_position}
                                   AND (status IS NULL OR status <> 'closed')
                                  THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'open' AND assignee_id IS NULL
                                  THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN {unread} THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'closed' THEN 1 ELSE 0 END), 0)
           FROM conversations
          WHERE {}",
        conditions.join(" AND ")
    );
    (sql, values)
}

fn counters_from_conn(
    conn: &rusqlite::Connection,
    sql: &str,
    values: &[ValueSql],
) -> TransitionOutcome<InboxCounts> {
    let (all, queue, mine, ai, unread, closed): (i64, i64, i64, i64, i64, i64) = conn
        .query_row(sql, rusqlite::params_from_iter(values.iter()), |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .map_err(StoreError::from)?;
    let count = |value: i64| u64::try_from(value.max(0)).unwrap_or(0);
    Ok(InboxCounts {
        all: count(all),
        queue: count(queue),
        mine: count(mine),
        ai: count(ai),
        unread: count(unread),
        closed: count(closed),
    })
}

fn query_conn(
    conn: &rusqlite::Connection,
    sql: &str,
    values: &[ValueSql],
) -> TransitionOutcome<Vec<Conversation>> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), row)?;
    let mut conversations = Vec::new();
    for conversation in rows {
        conversations.push(conversation?);
    }
    Ok(conversations)
}

pub struct Conversations<'a>(pub(crate) &'a Store);

impl Conversations<'_> {
    pub fn reopen_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        expected: u64,
        actor: String,
    ) -> TransitionOutcome<Conversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let now = self.0.now();
        let audit_id = poph_types::AuditId::generate().to_string();
        let expected_i64 = i64::try_from(expected).unwrap_or(i64::MAX);
        let closed = ConversationStatus::Closed.as_text();
        let transferred = ConversationStatus::Transferred.as_text();
        self.0.write(move |conn| {
            let current: Option<(i64, String, String)> = conn
                .query_row(
                    "SELECT version, status, channel FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((version_current, situation, channel)) = current else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if version_current != expected_i64 {
                return Err(StoreError::Domain(
                    poph_types::DomainError::VersionConflict {
                        entity: "conversation",
                        id: text_id.clone(),
                        expected,
                        current: u64::try_from(version_current).unwrap_or(0),
                    },
                ));
            }
            if situation == closed {
                if !AUTO_REOPEN_CHANNELS.contains(&channel.as_str()) {
                    return Err(StoreError::Domain(
                        poph_types::DomainError::ConversationClosed {
                            id: text_id.clone(),
                        },
                    ));
                }
                let outcome = reopen_conversation_conn(
                    conn,
                    &text_org,
                    &text_id,
                    ReopenSource::Manual {
                        actor: &actor,
                        expected,
                    },
                    now,
                    true,
                )?;
                return match outcome {
                    ReopenOutcome::Reopened { .. } => Ok(()),
                    ReopenOutcome::NotReopened => Err(StoreError::Domain(
                        poph_types::DomainError::ConversationClosed {
                            id: text_id.clone(),
                        },
                    )),
                };
            }
            let changed = conn.execute("UPDATE conversations SET status='open', version=version+1, updated_at=?3 WHERE org_id=?1 AND id=?2 AND version=?4", params![text_org, text_id, now, expected_i64])?;
            if changed == 0 {
                return Err(conflict_or_missing(conn, "conversations", "conversation", &text_id, &text_org, expected));
            }
            conn.execute("INSERT INTO audit_log (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at) VALUES (?1, ?2, 'admin_token', ?3, 'reopen', 'conversation', ?4, '{}', ?5)", params![audit_id, text_org, actor, text_id, now])?;
            if situation == transferred {
                super::org_events::publish_conversation(conn, &text_org, &text_id, now)?;
            }
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn takeover_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: String,
    ) -> TransitionOutcome<Conversation> {
        self.assume_audited(org, id, actor, true)
    }

    pub fn handback_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: String,
    ) -> TransitionOutcome<Conversation> {
        self.assume_audited(org, id, actor, false)
    }

    fn assume_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: String,
        assume: bool,
    ) -> TransitionOutcome<Conversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let now = self.0.now();
        let audit_id = poph_types::AuditId::generate().to_string();
        let closed = ConversationStatus::Closed.as_text();
        let status = if assume {
            ConversationStatus::Transferred.as_text()
        } else {
            ConversationStatus::Open.as_text()
        };
        let action = if assume { "takeover" } else { "handback" };
        let assignee = assume.then(|| actor.clone());
        let audit_detail = if assume {
            serde_json::json!({ "assignee_id": &actor }).to_string()
        } else {
            "{}".to_owned()
        };
        let event_detail = serde_json::json!({
            "conversation_id": &text_id,
            "status": status,
            "assignee_id": assignee,
        })
        .to_string();
        self.0.write(move |conn| {
            let situation: Option<String> = conn
                .query_row(
                    "SELECT status FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some(situation) = situation else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if situation == closed {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationClosed {
                        id: text_id.clone(),
                    },
                ));
            }
            conn.execute(
                "UPDATE conversations
                    SET status = ?3, assignee_id = ?4, assigned_at = ?5,
                        version = version + 1, updated_at = ?6
                  WHERE org_id = ?1 AND id = ?2",
                params![
                    text_org,
                    text_id,
                    status,
                    assignee.as_deref(),
                    assume.then_some(now),
                    now
                ],
            )
            .map_err(StoreError::from)?;
            conn.execute(
                "INSERT INTO audit_log
                    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                     created_at)
                 VALUES (?1, ?2, 'human', ?3, ?4, 'conversation', ?5, ?6, ?7)",
                params![
                    audit_id,
                    text_org,
                    actor,
                    action,
                    text_id,
                    audit_detail,
                    now
                ],
            )
            .map_err(StoreError::from)?;
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &event_detail,
                now,
            )?;
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_ASSIGNMENT_CHANGED,
                &event_detail,
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn assign_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        assignee: Option<String>,
        actor: String,
    ) -> TransitionOutcome<Conversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let now = self.0.now();
        let audit_id = poph_types::AuditId::generate().to_string();
        let closed = ConversationStatus::Closed.as_text();
        let assigned_at = assignee.as_ref().map(|_| now);
        let for_write = assignee.clone();
        self.0.write(move |conn| {
            let current: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT status, assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((status, previous)) = current else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if status == closed {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationClosed {
                        id: text_id.clone(),
                    },
                ));
            }
            if let Some(assignee) = assignee.as_deref() {
                super::actor_offboarding::require_active(conn, &text_org, assignee)?;
            }
            conn.execute(
                "UPDATE conversations
                    SET assignee_id = ?3, assigned_at = ?4,
                        version = version + 1, updated_at = ?5
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, assignee.as_deref(), assigned_at, now],
            )
            .map_err(StoreError::from)?;
            let audit_detail = serde_json::json!({
                "assignee_id": &for_write,
                "previous_assignee_id": &previous,
            })
            .to_string();
            conn.execute(
                "INSERT INTO audit_log
                    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                     created_at)
                 VALUES (?1, ?2, 'human', ?3, 'assign', 'conversation', ?4, ?5, ?6)",
                params![audit_id, text_org, actor, text_id, audit_detail, now],
            )
            .map_err(StoreError::from)?;
            let event_detail = serde_json::json!({
                "conversation_id": &text_id,
                "status": status,
                "assignee_id": &for_write,
                "assigned_at": assigned_at,
                "actor_id": &actor,
            })
            .to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_CONVERSATION_UPDATED,
                &event_detail,
                now,
            )?;
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_ASSIGNMENT_CHANGED,
                &event_detail,
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn assignments(
        &self,
        org: OrgId,
        ids: &[ConversationId],
    ) -> TransitionOutcome<HashMap<ConversationId, ConversationAssignment>> {
        self.0.read(move |conn| assignments_in(conn, org, ids))
    }

    pub fn assignments_and_last_messages(
        &self,
        org: OrgId,
        ids: &[ConversationId],
    ) -> TransitionOutcome<(
        HashMap<ConversationId, ConversationAssignment>,
        HashMap<ConversationId, crate::model::ConversationLastMessage>,
    )> {
        self.0.read(move |conn| {
            let assignments = assignments_in(conn, org, ids)?;
            let last_messages = super::messages::last_by_conversation_in(conn, org, ids)?;
            Ok((assignments, last_messages))
        })
    }

    pub fn read_states(
        &self,
        org: OrgId,
        actor: String,
        ids: &[ConversationId],
    ) -> TransitionOutcome<HashMap<ConversationId, ConversationReadState>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let text_org = org.to_string();
        let list = serde_json::to_string(&ids.iter().map(ToString::to_string).collect::<Vec<_>>())
            .map_err(|error| {
                StoreError::Internal(format!("read state list does not serialize: {error}"))
            })?;
        self.0.read(move |conn| {
            let mut states: HashMap<ConversationId, ConversationReadState> = HashMap::new();
            let mut statement = conn.prepare(
                "SELECT c.id, cr.last_read_message_id,
                        (SELECT COUNT(*)
                           FROM messages m
                          WHERE m.org_id = c.org_id
                            AND m.conversation_id = c.id
                            AND (m.author_id IS NULL OR m.author_id <> ?2)
                            AND (
                                cr.conversation_id IS NULL
                                OR (cr.last_read_message_id IS NOT NULL
                                    AND m.id > cr.last_read_message_id)
                                OR (cr.last_read_message_id IS NULL
                                    AND m.created_at > cr.updated_at)
                            )
                        )
                   FROM conversations c
                   LEFT JOIN conversation_reads cr
                     ON cr.conversation_id = c.id
                    AND cr.actor_id = ?2
                  WHERE c.org_id = ?1
                    AND c.id IN (SELECT value FROM json_each(?3))",
            )?;
            let rows = statement.query_map(params![&text_org, &actor, &list], |row| {
                Ok((
                    column_id::<ConversationId>(row, 0)?,
                    id_optional::<MessageId>(row, 1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
            for row in rows {
                let (id, marker, unread) = row?;
                states.insert(
                    id,
                    ConversationReadState {
                        unread: u64::try_from(unread.max(0)).unwrap_or(0),
                        last_read_message_id: marker,
                    },
                );
            }
            Ok(states)
        })
    }

    pub fn mark_read(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: String,
        last_read_message_id: Option<MessageId>,
    ) -> TransitionOutcome<ConversationRead> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let mut requested = last_read_message_id.map(|message| message.to_string());
        let now = self.0.now();
        let for_write = actor.clone();
        self.0.write(move |conn| {
            belongs(conn, "conversations", "conversation", &text_org, &text_id)?;
            if requested.is_none() {
                requested = conn
                    .query_row(
                        "SELECT id FROM messages
                          WHERE org_id = ?1 AND conversation_id = ?2
                          ORDER BY id DESC LIMIT 1",
                        params![&text_org, &text_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
            }
            let requested_created_at = match &requested {
                Some(text) => {
                    let found: Option<i64> = conn
                        .query_row(
                            "SELECT created_at FROM messages
                              WHERE org_id = ?1 AND conversation_id = ?2 AND id = ?3",
                            params![&text_org, &text_id, text],
                            |row| row.get(0),
                        )
                        .optional()
                        .map_err(StoreError::from)?;
                    match found {
                        Some(created_at) => Some(created_at),
                        None => return super::require::<ConversationRead>(None, "message", text),
                    }
                }
                None => None,
            };
            let existing: Option<(Option<String>, i64)> = conn
                .query_row(
                    "SELECT last_read_message_id, updated_at FROM conversation_reads
                      WHERE conversation_id = ?1 AND actor_id = ?2",
                    params![&text_id, &for_write],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let mut stored_marker = existing.as_ref().and_then(|(marker, _)| marker.clone());
            let mut stored_at = existing.as_ref().map(|(_, at)| *at).unwrap_or(now);
            let moves = match &existing {
                None => true,
                Some((Some(current), _)) => requested
                    .as_ref()
                    .is_some_and(|next| next.as_str() > current.as_str()),
                Some((None, updated_at)) => {
                    requested_created_at.is_some_and(|created_at| created_at > *updated_at)
                }
            };
            if moves {
                stored_marker = requested.clone();
                stored_at = now;
                conn.execute(
                    "INSERT INTO conversation_reads
                        (conversation_id, actor_id, last_read_message_id, updated_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (conversation_id, actor_id) DO UPDATE
                        SET last_read_message_id = excluded.last_read_message_id,
                            updated_at = excluded.updated_at",
                    params![&text_id, &for_write, &stored_marker, now],
                )
                .map_err(StoreError::from)?;
                let detail = serde_json::json!({
                    "conversation_id": &text_id,
                    "actor_id": &for_write,
                    "last_read_message_id": &stored_marker,
                })
                .to_string();
                write_org_event(
                    conn,
                    &text_org,
                    Some(&text_id),
                    EVENT_READ_UPDATED,
                    &detail,
                    now,
                )?;
            }
            Ok(ConversationRead {
                conversation_id: id,
                actor_id: for_write,
                last_read_message_id: stored_marker
                    .as_deref()
                    .and_then(|text| text.parse::<MessageId>().ok()),
                updated_at: stored_at,
            })
        })
    }

    pub fn close_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        expected: u64,
        actor: String,
    ) -> TransitionOutcome<Conversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let now = self.0.now();
        let metrics = self.0.execution_metrics();
        self.0.write(move |conn| {
            close_conversation_conn(
                conn,
                &text_org,
                &text_id,
                CloseSource::Admin {
                    actor: &actor,
                    expected,
                },
                now,
                metrics.as_ref(),
            )
            .map(|_| ())
        })?;
        self.get(org, id)
    }

    pub fn close_by_agent(
        &self,
        org: OrgId,
        id: ConversationId,
        agent: AgentId,
        reason: String,
    ) -> TransitionOutcome<bool> {
        if reason.trim().is_empty() {
            return Err(StoreError::Domain(poph_types::DomainError::Validation {
                field: "reason",
                reason: "provide the closing reason".to_owned(),
            }));
        }
        let text_org = org.to_string();
        let text_id = id.to_string();
        let text_agent = agent.to_string();
        let now = self.0.now();
        let metrics = self.0.execution_metrics();
        self.0.write(move |conn| {
            close_conversation_conn(
                conn,
                &text_org,
                &text_id,
                CloseSource::Agent {
                    agent: &text_agent,
                    reason: &reason,
                },
                now,
                metrics.as_ref(),
            )
        })
    }

    pub fn transfer(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
    ) -> TransitionOutcome<Conversation> {
        self.transfer_internal(org, id, department_target, actor_id, detail_json, false)
    }

    pub fn transfer_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
    ) -> TransitionOutcome<Conversation> {
        self.transfer_internal(org, id, department_target, actor_id, detail_json, true)
    }

    fn transfer_internal(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
        refuse_closed: bool,
    ) -> TransitionOutcome<Conversation> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let audit_id = poph_types::AuditId::generate().to_string();
        let closed = ConversationStatus::Closed.as_text();
        self.0.write(move |conn| {
            if let Some(department) = department_target {
                belongs(
                    conn,
                    "departments",
                    "department",
                    &text_org,
                    &department.to_string(),
                )?;
            }
            let situation: Option<(String, bool, Option<String>)> = conn
                .query_row(
                    "SELECT status, channel = 'site', assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((situation, is_site, previous_assignee)) = situation else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if is_site {
                return Err(poph_types::DomainError::Conflict {
                    entity: "conversation",
                    id: text_id.clone(),
                    reason: "a site conversation does not allow transfer".to_owned(),
                }
                .into());
            }
            if refuse_closed && situation == closed {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationClosed {
                        id: text_id.clone(),
                    },
                ));
            }
            let changed = conn.execute(
                "UPDATE conversations
                    SET status = 'transferred',
                        target_department_id = COALESCE(?3, target_department_id),
                        assignee_id = NULL,
                        assigned_at = NULL,
                        version = version + 1,
                        updated_at = ?4
                  WHERE org_id = ?1 AND id = ?2",
                params![
                    text_org,
                    text_id,
                    department_target.map(|dep| dep.to_string()),
                    now
                ],
            )?;
            if changed == 0 {
                return super::require::<()>(None, "conversation", &text_id);
            }
            if previous_assignee.is_some() {
                let event_detail = serde_json::json!({
                    "conversation_id": &text_id,
                    "status": "transferred",
                    "assignee_id": null,
                    "actor_id": &actor_id,
                })
                .to_string();
                write_org_event(
                    conn,
                    &text_org,
                    Some(&text_id),
                    EVENT_ASSIGNMENT_CHANGED,
                    &event_detail,
                    now,
                )?;
            }
            conn.execute(
                "INSERT INTO audit_log
                    (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                     created_at)
                 VALUES (?1, ?2, 'system', ?3, 'transfer', 'conversation', ?4, ?5, ?6)",
                params![audit_id, text_org, actor_id, text_id, detail_json, now],
            )
            .map_err(StoreError::from)?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn create(&self, org: OrgId, fresh: NewConversation) -> TransitionOutcome<Conversation> {
        let id = ConversationId::generate();
        let now = self.0.now();
        let text_id = id.to_string();
        let text_org = org.to_string();
        let text_agent = fresh.agent_id.to_string();
        let channel = fresh.channel;
        let peer = fresh.external_peer;
        self.0.write(move |conn| {
            if let Some(department) = fresh.target_department {
                belongs(
                    conn,
                    "departments",
                    "department",
                    &text_org,
                    &department.to_string(),
                )?;
            }
            conn.execute(
                "INSERT INTO conversations
                    (id, org_id, agent_id, integration_id, channel, external_peer, status,
                     target_department_id, summary, version, created_at, updated_at, last_message_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', ?7, NULL, 1, ?8, ?8, NULL)",
                params![
                    text_id,
                    text_org,
                    &text_agent,
                    fresh.integration_id.map(|id| id.to_string()),
                    &channel,
                    peer.as_deref(),
                    fresh.target_department.map(|dep| dep.to_string()),
                    now
                ],
            )
            .map_err(StoreError::from)?;
            super::cases::create_case_for_conversation(
                conn,
                &text_org,
                &text_id,
                &text_agent,
                &channel,
                peer.as_deref(),
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn changed_since(
        &self,
        after: Option<(i64, ConversationId)>,
        limit: u32,
    ) -> TransitionOutcome<Vec<Conversation>> {
        let (instant, id) = match after {
            Some((instant, id)) => (instant, id.to_string()),
            None => (i64::MIN, String::new()),
        };
        let limit = i64::from(limit.clamp(1, 1000));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM conversations
                  WHERE (updated_at, id) > (?1, ?2)
                  ORDER BY updated_at, id
                  LIMIT ?3"
            ))?;
            let rows = statement.query_map(params![instant, id, limit], row)?;
            let mut conversations = Vec::new();
            for row in rows {
                conversations.push(row?);
            }
            Ok(conversations)
        })
    }

    pub fn get(&self, org: OrgId, id: ConversationId) -> TransitionOutcome<Conversation> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM conversations WHERE id = ?1 AND org_id = ?2"),
                params![text_id, text_org],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(found, "conversation", &id.to_string())
    }

    pub fn list(
        &self,
        org: OrgId,
        status: Option<ConversationStatus>,
        page: Page,
    ) -> TransitionOutcome<Vec<Conversation>> {
        let text_org = org.to_string();
        let status = status.map(ConversationStatus::as_text);
        let after = page.after.map(|id| id.to_string());
        let limit = i64::from(page.limit);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM conversations
                  WHERE org_id = ?1
                    AND channel <> ?2
                    AND (?3 IS NULL OR status = ?3)
                    AND (?4 IS NULL OR id > ?4)
                  ORDER BY id LIMIT ?5"
            ))?;
            let rows = statement.query_map(
                params![text_org, super::CHANNEL_INTERNAL, status, after, limit],
                row,
            )?;
            let mut conversations = Vec::new();
            for row in rows {
                conversations.push(row?);
            }
            Ok(conversations)
        })
    }

    pub fn list_filter(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        page: Page,
    ) -> TransitionOutcome<Vec<Conversation>> {
        let after = page.after.map(|id| id.to_string());
        let (sql, values) = build_listing(
            org.to_string(),
            filter,
            OrderConversations::Id,
            after,
            i64::from(page.limit),
        );
        self.query(sql, values)
    }

    pub fn list_recents(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        limit: u32,
    ) -> TransitionOutcome<Vec<Conversation>> {
        let (sql, values) = build_listing(
            org.to_string(),
            filter,
            OrderConversations::Recent,
            None,
            i64::from(limit.clamp(1, 200)),
        );
        self.query(sql, values)
    }

    pub fn counts(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        actor: &str,
    ) -> TransitionOutcome<InboxCounts> {
        let (sql, values) = counters_sql(org.to_string(), filter, actor);
        self.0
            .read(move |conn| counters_from_conn(conn, &sql, &values))
    }

    pub fn list_filter_with_counts(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        page: Page,
        counted: &FilterConversations,
        actor: &str,
    ) -> TransitionOutcome<(Vec<Conversation>, InboxCounts)> {
        let after = page.after.map(|id| id.to_string());
        let (list_sql, list_values) = build_listing(
            org.to_string(),
            filter,
            OrderConversations::Id,
            after,
            i64::from(page.limit),
        );
        let (count_sql, count_values) = counters_sql(org.to_string(), counted, actor);
        self.0.read(move |conn| {
            let conversations = query_conn(conn, &list_sql, &list_values)?;
            let counts = counters_from_conn(conn, &count_sql, &count_values)?;
            Ok((conversations, counts))
        })
    }

    pub fn list_recents_with_counts(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        limit: u32,
        counted: &FilterConversations,
        actor: &str,
    ) -> TransitionOutcome<(Vec<Conversation>, InboxCounts)> {
        let (list_sql, list_values) = build_listing(
            org.to_string(),
            filter,
            OrderConversations::Recent,
            None,
            i64::from(limit.clamp(1, 200)),
        );
        let (count_sql, count_values) = counters_sql(org.to_string(), counted, actor);
        self.0.read(move |conn| {
            let conversations = query_conn(conn, &list_sql, &list_values)?;
            let counts = counters_from_conn(conn, &count_sql, &count_values)?;
            Ok((conversations, counts))
        })
    }

    pub fn department_counts(
        &self,
        org: OrgId,
        actor: &str,
        visibility: Option<&ConversationVisibility>,
    ) -> TransitionOutcome<Vec<DepartmentCount>> {
        let window_start = self.0.now() - ACTIVITY_WINDOW_MS;
        let mut parameters = vec![ValueSql::Text(org.to_string())];
        let mut membership_marks = Vec::new();
        if let Some(visible) = visibility {
            for department in &visible.departments {
                parameters.push(ValueSql::Text(department.to_string()));
                membership_marks.push(format!("?{}", parameters.len()));
            }
        }
        parameters.push(ValueSql::Text(actor.to_owned()));
        let actor_position = parameters.len();
        parameters.push(ValueSql::Text(super::CHANNEL_INTERNAL.to_owned()));
        let internal_position = parameters.len();
        parameters.push(ValueSql::Integer(window_start));
        let window_position = parameters.len();
        let unread = unread_expression(actor_position, "c");
        let sql = if visibility.is_some() {
            let membership = if membership_marks.is_empty() {
                "0".to_owned()
            } else {
                format!("d.id IN ({})", membership_marks.join(", "))
            };
            let visible = format!("({membership} OR c.assignee_id = ?{actor_position})");
            format!(
                "SELECT d.id,
                        COALESCE(SUM(CASE WHEN {visible}
                                           AND c.status IS NOT NULL AND c.status <> 'closed'
                                          THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN {visible}
                                           AND {unread}
                                          THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN {visible}
                                           AND c.status = 'transferred'
                                           AND c.assignee_id IS NULL
                                          THEN 1 ELSE 0 END), 0),
                        COALESCE(MAX(CASE WHEN c.id IS NOT NULL
                                           AND COALESCE(c.last_message_at, c.updated_at) >= ?{window_position}
                                          THEN 1 ELSE 0 END), 0)
                   FROM departments d
                   LEFT JOIN conversations c
                     ON c.org_id = d.org_id
                    AND c.target_department_id = d.id
                    AND c.channel <> ?{internal_position}
                  WHERE d.org_id = ?1 AND d.status <> 'archived'
                    AND ({membership} OR EXISTS (
                        SELECT 1 FROM conversations a
                         WHERE a.org_id = d.org_id
                           AND a.target_department_id = d.id
                           AND a.assignee_id = ?{actor_position}
                           AND a.channel <> ?{internal_position}
                    ))
                  GROUP BY d.id
                  ORDER BY d.id"
            )
        } else {
            format!(
                "SELECT d.id,
                        COALESCE(SUM(CASE WHEN c.status IS NOT NULL AND c.status <> 'closed'
                                          THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN {unread} THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(CASE WHEN c.status = 'transferred'
                                           AND c.assignee_id IS NULL
                                          THEN 1 ELSE 0 END), 0),
                        COALESCE(MAX(CASE WHEN c.id IS NOT NULL
                                           AND COALESCE(c.last_message_at, c.updated_at) >= ?{window_position}
                                          THEN 1 ELSE 0 END), 0)
                   FROM departments d
                   LEFT JOIN conversations c
                     ON c.org_id = d.org_id
                    AND c.target_department_id = d.id
                    AND c.channel <> ?{internal_position}
                  WHERE d.org_id = ?1 AND d.status <> 'archived'
                  GROUP BY d.id
                  ORDER BY d.id"
            )
        };
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&sql)?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(parameters.iter()), |row| {
                    let open: i64 = row.get(1)?;
                    let unread: i64 = row.get(2)?;
                    let waiting: i64 = row.get(3)?;
                    let activity: i64 = row.get(4)?;
                    Ok(DepartmentCount {
                        department_id: column_id(row, 0)?,
                        open: u64::try_from(open.max(0)).unwrap_or(0),
                        unread: u64::try_from(unread.max(0)).unwrap_or(0),
                        waiting: u64::try_from(waiting.max(0)).unwrap_or(0),
                        activity: activity > 0,
                    })
                })?;
            let mut counts = Vec::new();
            for row in rows {
                counts.push(row?);
            }
            Ok(counts)
        })
    }

    pub fn operation(
        &self,
        org: OrgId,
        actor: &str,
        visibility: Option<&ConversationVisibility>,
    ) -> TransitionOutcome<OperationSnapshot> {
        let filter = FilterConversations {
            visibility: visibility.cloned(),
            ..FilterConversations::default()
        };
        let (conditions, base_values) = build_conditions(org.to_string(), &filter, false, true);
        let where_clause = conditions.join(" AND ");
        let mut counter_values = base_values.clone();
        counter_values.push(ValueSql::Text(actor.to_owned()));
        let actor_position = counter_values.len();
        let waiting = "status = 'transferred' AND assignee_id IS NULL \
                       AND target_department_id IS NOT NULL";
        let counters_sql = format!(
            "SELECT COALESCE(SUM(CASE WHEN {waiting} THEN 1 ELSE 0 END), 0),
                    MIN(CASE WHEN {waiting}
                             THEN COALESCE(last_message_at, created_at) END),
                    COALESCE(SUM(CASE WHEN status = 'open' AND assignee_id IS NULL
                                      THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN status <> 'closed' AND assignee_id IS NOT NULL
                                      THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(CASE WHEN status <> 'closed'
                                       AND assignee_id = ?{actor_position}
                                      THEN 1 ELSE 0 END), 0)
               FROM conversations
              WHERE {where_clause}"
        );
        let department_sql = format!(
            "SELECT q.department_id, d.name, q.waiting, q.oldest
               FROM (
                     SELECT target_department_id AS department_id,
                            COUNT(*) AS waiting,
                            MIN(COALESCE(last_message_at, created_at)) AS oldest
                       FROM conversations
                      WHERE {where_clause} AND {waiting}
                      GROUP BY target_department_id
                    ) q
               LEFT JOIN departments d ON d.org_id = ?1 AND d.id = q.department_id
              ORDER BY q.waiting DESC, q.department_id ASC
              LIMIT 1"
        );
        let by_agent_sql = format!(
            "SELECT q.agent_id, COALESCE(a.name, q.agent_id), q.total
               FROM (
                     SELECT agent_id, COUNT(*) AS total
                       FROM conversations
                      WHERE {where_clause} AND status = 'open' AND assignee_id IS NULL
                      GROUP BY agent_id
                      ORDER BY total DESC, agent_id ASC
                      LIMIT ?{}
                    ) q
               LEFT JOIN agents a ON a.org_id = ?1 AND a.id = q.agent_id
              ORDER BY q.total DESC, q.agent_id ASC",
            base_values.len() + 1
        );
        let channel_sql = "SELECT kind, status, connection_state
                             FROM integrations
                            WHERE org_id = ?1 AND status <> 'archived'
                            ORDER BY kind, id";
        let org_text = org.to_string();
        let generated_at = self.0.now();
        self.0.read(move |conn| {
            let (queue, oldest, ai, team, mine): (i64, Option<i64>, i64, i64, i64) = conn
                .query_row(
                    &counters_sql,
                    rusqlite::params_from_iter(counter_values.iter()),
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                        ))
                    },
                )
                .map_err(StoreError::from)?;
            let count = |value: i64| u64::try_from(value.max(0)).unwrap_or(0);
            let queue_count = count(queue);

            let department = if queue_count == 0 {
                None
            } else {
                let mut statement = conn.prepare(&department_sql)?;
                let mut rows =
                    statement.query_map(rusqlite::params_from_iter(base_values.iter()), |row| {
                        Ok((
                            column_id::<DepartmentId>(row, 0)?,
                            row.get::<_, Option<String>>(1)?,
                        ))
                    })?;
                match rows.next() {
                    Some(row) => {
                        let (department_id, department_name) = row?;
                        Some((department_id, department_name))
                    }
                    None => None,
                }
            };

            let mut by_agent_values = base_values.clone();
            by_agent_values.push(ValueSql::Integer(OPERATION_AGENTS_LIMIT));
            let mut statement = conn.prepare(&by_agent_sql)?;
            let rows =
                statement.query_map(rusqlite::params_from_iter(by_agent_values.iter()), |row| {
                    Ok(OperationAgentCount {
                        agent_id: column_id::<AgentId>(row, 0)?,
                        name: row.get(1)?,
                        count: u64::try_from(row.get::<_, i64>(2)?.max(0)).unwrap_or(0),
                    })
                })?;
            let mut by_agent = Vec::new();
            for row in rows {
                by_agent.push(row?);
            }
            drop(statement);

            let mut channels: std::collections::BTreeMap<String, (bool, bool)> =
                std::collections::BTreeMap::new();
            let mut statement = conn.prepare(channel_sql)?;
            let rows = statement.query_map(params![org_text], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?;
            for row in rows {
                let (kind, status, state) = row?;
                let active = status == "active";
                let has_health_signal = kind.eq_ignore_ascii_case(CHANNEL_WHATSAPP);
                let online = if has_health_signal {
                    state == CHANNEL_STATE_CONNECTED
                } else {
                    active
                };
                let entry = channels.entry(kind).or_insert((false, true));
                if active {
                    entry.0 = true;
                    entry.1 = entry.1 && online;
                }
            }
            let items: Vec<OperationChannel> = channels
                .into_iter()
                .map(|(channel, (connected, online))| OperationChannel {
                    channel,
                    connected,
                    online: connected && online,
                })
                .collect();
            let connected = items.iter().filter(|item| item.connected).count();
            let channels = OperationChannels {
                connected: u64::try_from(connected).unwrap_or(0),
                total: u64::try_from(items.len()).unwrap_or(0),
                online: connected > 0
                    && items.iter().filter(|item| item.connected).all(|i| i.online),
                items,
            };

            let (department_id, department_name) = match department {
                Some((department_id, department_name)) => (Some(department_id), department_name),
                None => (None, None),
            };
            Ok(OperationSnapshot {
                queue: OperationQueue {
                    count: queue_count,
                    oldest_waiting_at: oldest,
                    department_id,
                    department_name,
                },
                ai: OperationAi {
                    count: count(ai),
                    by_agent,
                },
                team: OperationTeam {
                    count: count(team),
                    mine: count(mine),
                },
                channels,
                generated_at,
            })
        })
    }

    pub fn assistant_list(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        limit: u32,
    ) -> TransitionOutcome<(Vec<Conversation>, u64)> {
        let limit = i64::from(limit.clamp(1, 20));
        let (conditions, values) = build_conditions(org.to_string(), filter, true, false);
        let where_clause = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM conversations WHERE {where_clause}");
        let list_sql = format!(
            "SELECT {COLUMNS} FROM conversations WHERE {where_clause}
              ORDER BY COALESCE(last_message_at, created_at) DESC, id DESC LIMIT ?{}",
            values.len() + 1
        );
        self.0.read(move |conn| {
            let total: i64 = conn
                .query_row(
                    &count_sql,
                    rusqlite::params_from_iter(values.iter()),
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let mut list_values = values;
            list_values.push(ValueSql::Integer(limit));
            let mut statement = conn.prepare(&list_sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(list_values.iter()), row)?;
            let mut conversations = Vec::new();
            for conversation in rows {
                conversations.push(conversation?);
            }
            Ok((conversations, u64::try_from(total).unwrap_or(0)))
        })
    }

    pub fn listing_plan(
        &self,
        org: OrgId,
        filter: &FilterConversations,
        order: OrderConversations,
    ) -> TransitionOutcome<Vec<String>> {
        let (sql, values) = build_listing(org.to_string(), filter, order, None, 50);
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), |row| {
                row.get::<_, String>(3)
            })?;
            let mut steps = Vec::new();
            for row in rows {
                steps.push(row?);
            }
            Ok(steps)
        })
    }

    fn query(&self, sql: String, values: Vec<ValueSql>) -> TransitionOutcome<Vec<Conversation>> {
        self.0.read(move |conn| query_conn(conn, &sql, &values))
    }

    pub fn list_by_agent_channel(
        &self,
        org: OrgId,
        agent: AgentId,
        channel: &str,
        after: Option<ConversationId>,
        limit: u32,
    ) -> TransitionOutcome<Vec<Conversation>> {
        let text_org = org.to_string();
        let text_agent = agent.to_string();
        let channel = channel.to_owned();
        let after = after.map(|id| id.to_string());
        let limit = i64::from(limit.clamp(1, 200));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM conversations
                  WHERE org_id = ?1 AND agent_id = ?2 AND channel = ?3
                    AND (?4 IS NULL OR id < ?4)
                  ORDER BY id DESC LIMIT ?5"
            ))?;
            let rows =
                statement.query_map(params![text_org, text_agent, channel, after, limit], row)?;
            let mut conversations = Vec::new();
            for row in rows {
                conversations.push(row?);
            }
            Ok(conversations)
        })
    }

    pub fn change_status(
        &self,
        org: OrgId,
        id: ConversationId,
        expected: u64,
        status: ConversationStatus,
        department_target: Option<DepartmentId>,
    ) -> TransitionOutcome<Conversation> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let expected_i64 = expected as i64;
        let closed = ConversationStatus::Closed.as_text();
        let metrics = self.0.execution_metrics();
        self.0.write(move |conn| {
            if let Some(department) = department_target {
                belongs(
                    conn,
                    "departments",
                    "department",
                    &text_org,
                    &department.to_string(),
                )?;
            }
            let situation_current: Option<String> = conn
                .query_row(
                    "SELECT status FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if status == ConversationStatus::Open && situation_current.as_deref() == Some(closed) {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationClosed {
                        id: text_id.clone(),
                    },
                ));
            }
            let changed = conn
                .execute(
                    "UPDATE conversations
                        SET status = ?3,
                            target_department_id = COALESCE(?4, target_department_id),
                            version = version + 1,
                            updated_at = ?5
                      WHERE org_id = ?1 AND id = ?2 AND version = ?6",
                    params![
                        text_org,
                        text_id,
                        status.as_text(),
                        department_target.map(|dep| dep.to_string()),
                        now,
                        expected_i64
                    ],
                )
                .map_err(StoreError::from)?;
            if changed == 0 {
                return Err(conflict_or_missing(
                    conn,
                    "conversations",
                    "conversation",
                    &text_id,
                    &text_org,
                    expected,
                ));
            }
            if status == ConversationStatus::Closed {
                super::cases::close_case_for_conversation(
                    conn,
                    &text_org,
                    &text_id,
                    poph_types::ClosedBy::System,
                    REASON_CLOSING_SITUATION,
                    now,
                    metrics.as_ref(),
                )?;
            }
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn touch(&self, org: OrgId, id: ConversationId, when: i64) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE conversations
                    SET last_message_at = ?3, updated_at = ?3
                  WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, when],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn define_summary(
        &self,
        org: OrgId,
        id: ConversationId,
        summary: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let summary = summary.to_owned();
        self.0.write(move |conn| {
            conn.execute(
                "UPDATE conversations SET summary = ?3 WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id, summary],
            )
            .map(|_| ())
            .map_err(StoreError::from)
        })
    }

    pub fn set_customer_name(
        &self,
        org: OrgId,
        id: ConversationId,
        name: &str,
    ) -> TransitionOutcome<bool> {
        let name = name.to_owned();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0
            .write(move |conn| write_name_client(conn, &text_org, &text_id, &name, now))
    }

    pub fn agent(&self, org: OrgId, id: ConversationId) -> TransitionOutcome<AgentId> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let agent = self.0.read(move |conn| {
            conn.query_row(
                "SELECT agent_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                params![text_org, text_id],
                |row| column_id::<AgentId>(row, 0),
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        super::require(agent, "conversation", &id.to_string())
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        agent_id: column_id(row, 2)?,
        integration_id: id_optional(row, 3)?,
        channel: row.get(4)?,
        external_peer: row.get(5)?,
        status: ConversationStatus::from_text(&row.get::<_, String>(6)?).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                6,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        target_department: id_optional(row, 7)?,
        summary: row.get(8)?,
        version: column_u64(row, 9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        last_message_at: row.get(12)?,
        customer_name: row.get(13)?,
    })
}

pub(crate) enum CloseSource<'a> {
    Admin {
        actor: &'a str,
        expected: u64,
    },
    Agent {
        agent: &'a str,
        reason: &'a str,
    },
    Inactivity {
        inactivity_minutes: u32,
        last_customer_at: i64,
    },
}

pub fn reopen_conversation_conn(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    source: ReopenSource<'_>,
    now: i64,
    publish: bool,
) -> TransitionOutcome<ReopenOutcome> {
    let (trigger, message_id, actor_kind, actor_id, final_status, final_assignee): (
        &'static str,
        Option<&str>,
        &'static str,
        String,
        ConversationStatus,
        Option<String>,
    ) = match &source {
        ReopenSource::Customer { message_id } => (
            "customer",
            *message_id,
            "system",
            "auto_reopen".to_owned(),
            ConversationStatus::Open,
            None,
        ),
        ReopenSource::Human { actor, message_id } => (
            "human",
            *message_id,
            "human",
            (*actor).to_owned(),
            ConversationStatus::Transferred,
            Some((*actor).to_owned()),
        ),
        ReopenSource::Agent {
            agent, message_id, ..
        } => (
            "agent",
            *message_id,
            "system",
            (*agent).to_owned(),
            ConversationStatus::Open,
            None,
        ),
        ReopenSource::Device { message_id } => (
            "device",
            *message_id,
            "system",
            "device".to_owned(),
            ConversationStatus::Transferred,
            None,
        ),
        ReopenSource::Manual { actor, .. } => (
            "manual",
            None,
            "admin_token",
            (*actor).to_owned(),
            ConversationStatus::Open,
            None,
        ),
    };
    let final_assigned_at = match (&source, final_status) {
        (ReopenSource::Human { .. }, ConversationStatus::Transferred) => Some(now),
        _ => None,
    };
    let current: Option<(i64, String, String, Option<String>, i64)> = conn
        .query_row(
            "SELECT version, status, channel, assignee_id, updated_at
               FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((version_current, situation, channel, previous_assignee, updated_at)) = current else {
        return match source {
            ReopenSource::Manual { .. } => {
                super::require::<ReopenOutcome>(None, "conversation", id)
            }
            _ => Ok(ReopenOutcome::NotReopened),
        };
    };
    if let ReopenSource::Manual { expected, .. } = source {
        let expected_i64 = i64::try_from(expected).unwrap_or(i64::MAX);
        if version_current != expected_i64 {
            return Err(StoreError::Domain(
                poph_types::DomainError::VersionConflict {
                    entity: "conversation",
                    id: id.to_owned(),
                    expected,
                    current: u64::try_from(version_current).unwrap_or(0),
                },
            ));
        }
    }
    if situation != ConversationStatus::Closed.as_text() {
        return Ok(ReopenOutcome::NotReopened);
    }
    if !AUTO_REOPEN_CHANNELS.contains(&channel.as_str()) {
        return Ok(ReopenOutcome::NotReopened);
    }
    let previous_closed_at: Option<i64> = conn
        .query_row(
            "SELECT closed_at FROM cases WHERE org_id = ?1 AND conversation_id = ?2",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?
        .flatten();
    let previous_closed_at = previous_closed_at.unwrap_or(updated_at);
    let changed = conn
        .execute(
            "UPDATE conversations
                SET status = ?3, assignee_id = ?4, assigned_at = ?5,
                    version = version + 1, updated_at = ?6
              WHERE org_id = ?1 AND id = ?2 AND status = 'closed'",
            params![
                org,
                id,
                final_status.as_text(),
                final_assignee.as_deref(),
                final_assigned_at,
                now
            ],
        )
        .map_err(StoreError::from)?;
    if changed == 0 {
        return Ok(ReopenOutcome::NotReopened);
    }
    super::cases::reopen_case_for_conversation(conn, org, id, trigger, message_id, now)?;
    let audit_id = poph_types::AuditId::generate().to_string();
    let detail = serde_json::json!({
        "trigger": trigger,
        "message_id": message_id,
        "previous_assignee_id": previous_assignee,
        "previous_closed_at": previous_closed_at,
    })
    .to_string();
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at)
         VALUES (?1, ?2, ?3, ?4, 'reopen', 'conversation', ?5, ?6, ?7)",
        params![audit_id, org, actor_kind, actor_id, id, detail, now],
    )
    .map_err(StoreError::from)?;
    if publish {
        super::org_events::publish_conversation(conn, org, id, now)?;
        if previous_assignee != final_assignee {
            let event_detail = serde_json::json!({
                "conversation_id": id,
                "status": final_status.as_text(),
                "assignee_id": final_assignee,
                "assigned_at": final_assigned_at,
                "actor_id": actor_id,
            })
            .to_string();
            write_org_event(
                conn,
                org,
                Some(id),
                EVENT_ASSIGNMENT_CHANGED,
                &event_detail,
                now,
            )?;
        }
    }
    Ok(ReopenOutcome::Reopened {
        status: final_status,
        assignee_id: final_assignee,
    })
}

pub(crate) fn close_conversation_conn(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    source: CloseSource<'_>,
    now: i64,
    metrics: Option<&crate::metrics::ExecutionMetrics>,
) -> TransitionOutcome<bool> {
    let closed = ConversationStatus::Closed.as_text();
    let (by, reason, actor_kind, actor_id, detail): (
        poph_types::ClosedBy,
        String,
        &'static str,
        String,
        String,
    ) = match &source {
        CloseSource::Admin { actor, expected } => {
            let current: Option<(i64, String)> = conn
                .query_row(
                    "SELECT version, status FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![org, id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((version_current, situation)) = current else {
                return super::require::<bool>(None, "conversation", id);
            };
            let expected_i64 = i64::try_from(*expected).unwrap_or(i64::MAX);
            if version_current != expected_i64 {
                return Err(StoreError::Domain(
                    poph_types::DomainError::VersionConflict {
                        entity: "conversation",
                        id: id.to_owned(),
                        expected: *expected,
                        current: u64::try_from(version_current).unwrap_or(0),
                    },
                ));
            }
            if situation == closed {
                return Err(StoreError::Domain(poph_types::DomainError::Conflict {
                    entity: "conversation",
                    id: id.to_owned(),
                    reason: "the conversation is already closed".to_owned(),
                }));
            }
            let changed = conn
                .execute(
                    "UPDATE conversations
                        SET status = 'closed', version = version + 1, updated_at = ?3
                      WHERE org_id = ?1 AND id = ?2 AND version = ?4",
                    params![org, id, now, expected_i64],
                )
                .map_err(StoreError::from)?;
            if changed == 0 {
                return Err(conflict_or_missing(
                    conn,
                    "conversations",
                    "conversation",
                    id,
                    org,
                    *expected,
                ));
            }
            (
                poph_types::ClosedBy::Admin,
                REASON_CLOSING_ADMIN.to_owned(),
                "admin_token",
                (*actor).to_owned(),
                "{}".to_owned(),
            )
        }
        CloseSource::Agent { agent, reason } => {
            let situation: Option<String> = conn
                .query_row(
                    "SELECT status FROM conversations WHERE org_id = ?1 AND id = ?2 AND agent_id = ?3",
                    params![org, id, agent],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(situation) = situation else {
                return super::require::<bool>(None, "conversation", id);
            };
            if situation == closed {
                return Ok(false);
            }
            conn.execute(
                "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3 WHERE org_id = ?1 AND id = ?2",
                params![org, id, now],
            )?;
            let detail = serde_json::json!({"reason": reason, "actor": "agent"}).to_string();
            (
                poph_types::ClosedBy::Agent,
                (*reason).to_owned(),
                "system",
                (*agent).to_owned(),
                detail,
            )
        }
        CloseSource::Inactivity {
            inactivity_minutes,
            last_customer_at,
        } => {
            let changed = conn.execute(
                "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3 WHERE org_id = ?1 AND id = ?2 AND status IN ('open', 'transferred')",
                params![org, id, now],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            let detail = serde_json::json!({
                "reason": "inactivity",
                "inactivity_minutes": inactivity_minutes,
                "last_customer_message_at": last_customer_at,
            })
            .to_string();
            (
                poph_types::ClosedBy::System,
                super::auto_close::REASON_CLOSING_INACTIVITY.to_owned(),
                "system",
                "auto_close".to_owned(),
                detail,
            )
        }
    };
    super::cases::close_case_for_conversation(conn, org, id, by, &reason, now, metrics)?;
    let audit_id = poph_types::AuditId::generate().to_string();
    conn.execute(
        "INSERT INTO audit_log
            (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json, created_at)
         VALUES (?1, ?2, ?3, ?4, 'close', 'conversation', ?5, ?6, ?7)",
        params![audit_id, org, actor_kind, actor_id, id, detail, now],
    )
    .map_err(StoreError::from)?;
    super::org_events::publish_conversation(conn, org, id, now)?;
    Ok(true)
}
