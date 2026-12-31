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
use crate::repos::{
    RESERVED_AGENT_SLUGS, belongs, column_id, column_u64, conflict_or_missing, id_optional,
};

const COLUMNS: &str = "id, org_id, agent_id, integration_id, channel, external_peer, status,
    target_department_id, summary, version, created_at, updated_at, last_message_at, client_name,
    personal_owner_id, last_outbound_at, assistant_after_first_message";

pub const LIMIT_NAME_CLIENT: usize = 100;

const OPERATION_AGENTS_LIMIT: i64 = 20;
const CHANNEL_TEST: &str = "test";
const CHANNEL_WHATSAPP: &str = "whatsapp";
const CHANNEL_STATE_CONNECTED: &str = "connected";

pub const AUTO_REOPEN_CHANNELS: [&str; 3] = ["whatsapp", "site", "test"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ReopenSource<'a> {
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
pub(crate) enum ReopenOutcome {
    Reopened {
        status: ConversationStatus,
        assignee_id: Option<String>,
    },
    NotReopened,
}

pub const REASON_CLOSING_ADMIN: &str = "closed by the administrator";
pub const REASON_CLOSING_SUPERSEDED: &str = "superseded by the routed conversation";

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
pub enum LineFilter {
    #[default]
    All,
    Company,
    Personal {
        owner: Option<String>,
    },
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
    pub viewer: Option<String>,
    pub person: Option<String>,
    pub line: LineFilter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationVisibility {
    pub actor_id: String,
    pub departments: Vec<DepartmentId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerScope {
    pub actor_id: String,
    pub person: Option<String>,
    pub departments: Option<Vec<DepartmentId>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberLineAccess {
    NotMemberLine,
    Owner,
    OtherOwner,
}

pub(crate) struct MemberLineSql {
    pub owned_by_actor: String,
    pub owned_by_other: String,
}

pub(crate) fn member_line_sql(conversation: &str, actor: &str) -> MemberLineSql {
    let source = format!(
        "integrations mi
          WHERE mi.org_id = {conversation}.org_id
            AND mi.id = {conversation}.integration_id"
    );
    MemberLineSql {
        owned_by_actor: format!("EXISTS (SELECT 1 FROM {source} AND mi.owner_actor_id = {actor})"),
        owned_by_other: format!(
            "EXISTS (SELECT 1 FROM {source}
                       AND mi.owner_actor_id IS NOT NULL
                       AND mi.owner_actor_id <> {actor})"
        ),
    }
}

pub(crate) fn operator_visibility_sql(
    conversation: &str,
    actor: &str,
    departments: Option<&str>,
) -> String {
    let member = member_line_sql(conversation, actor);
    let scope = match departments {
        Some(departments) => format!(
            "({conversation}.target_department_id IS NULL
              OR {conversation}.target_department_id IN ({departments}))"
        ),
        None => format!("{conversation}.target_department_id IS NULL"),
    };
    format!(
        "(COALESCE({conversation}.assignee_id = {actor}, 0)
          OR {owned}
          OR (NOT {hidden} AND {scope}))",
        owned = member.owned_by_actor,
        hidden = member.owned_by_other,
    )
}

pub(crate) fn personal_visibility_sql(
    conversation: &str,
    person: &str,
    role_visible: &str,
) -> String {
    format!(
        "(CASE
            WHEN {conversation}.personal_owner_id IS NOT NULL
                THEN COALESCE({conversation}.personal_owner_id = {person}, 0)
            ELSE ({role_visible})
        END)"
    )
}

pub(crate) fn scoped_visibility_sql(
    conversation: &str,
    scope: Option<&ViewerScope>,
    values: &mut Vec<rusqlite::types::Value>,
) -> String {
    let Some(scope) = scope else {
        return "1".to_owned();
    };
    let role = match &scope.departments {
        None => "1".to_owned(),
        Some(departments) => {
            values.push(rusqlite::types::Value::Text(scope.actor_id.clone()));
            let actor = format!("?{}", values.len());
            let departments_sql = if departments.is_empty() {
                None
            } else {
                let mut marks = Vec::with_capacity(departments.len());
                for department in departments {
                    values.push(rusqlite::types::Value::Text(department.to_string()));
                    marks.push(format!("?{}", values.len()));
                }
                Some(marks.join(", "))
            };
            operator_visibility_sql(conversation, &actor, departments_sql.as_deref())
        }
    };
    values.push(match &scope.person {
        Some(person) => rusqlite::types::Value::Text(person.clone()),
        None => rusqlite::types::Value::Null,
    });
    let person = format!("?{}", values.len());
    personal_visibility_sql(conversation, &person, &role)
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

type AssignmentMaps = (
    HashMap<ConversationId, ConversationAssignment>,
    HashMap<ConversationId, String>,
);

type AssignmentData = (
    HashMap<ConversationId, ConversationAssignment>,
    HashMap<ConversationId, crate::model::ConversationLastMessage>,
    HashMap<ConversationId, String>,
);

fn assignments_in(
    conn: &rusqlite::Connection,
    org: OrgId,
    ids: &[ConversationId],
) -> TransitionOutcome<AssignmentMaps> {
    if ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }
    let text_org = org.to_string();
    let values: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
    let placeholders = (2..=values.len() + 1)
        .map(|position| format!("?{position}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT c.id, c.assignee_id, c.assigned_at,
                (SELECT i.owner_actor_id
                   FROM integrations i
                  WHERE i.org_id = c.org_id AND i.id = c.integration_id)
           FROM conversations c
          WHERE c.org_id = ?1 AND c.id IN ({placeholders})"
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
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut assignments = HashMap::new();
    let mut channel_owners = HashMap::new();
    for row in rows {
        let (id, assignment, owner) = row?;
        assignments.insert(id, assignment);
        if let Some(owner) = owner {
            channel_owners.insert(id, owner);
        }
    }
    Ok((assignments, channel_owners))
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
    match &filter.line {
        LineFilter::All => {}
        LineFilter::Company => {
            conditions.push("personal_owner_id IS NULL".to_owned());
        }
        LineFilter::Personal { owner: None } => {
            conditions.push("personal_owner_id IS NOT NULL".to_owned());
        }
        LineFilter::Personal { owner: Some(actor) } => {
            values.push(ValueSql::Text(actor.clone()));
            let position = values.len();
            conditions.push(format!("personal_owner_id = ?{position}"));
        }
    }
    if let Some(actor) = &filter.unread_by {
        values.push(ValueSql::Text(actor.clone()));
        let position = values.len();
        conditions.push(unread_expression(position, "conversations"));
    }
    if filter.viewer.is_some() {
        let role = role_visibility_sql("conversations", filter.visibility.as_ref(), &mut values);
        values.push(match &filter.person {
            Some(person) => ValueSql::Text(person.clone()),
            None => ValueSql::Null,
        });
        let person = format!("?{}", values.len());
        conditions.push(personal_visibility_sql("conversations", &person, &role));
    } else if let Some(visibility) = &filter.visibility {
        push_visibility(&mut conditions, &mut values, visibility);
    }
    (conditions, values)
}

fn role_visibility_sql(
    conversation: &str,
    visibility: Option<&ConversationVisibility>,
    values: &mut Vec<ValueSql>,
) -> String {
    let Some(visibility) = visibility else {
        return "1".to_owned();
    };
    values.push(ValueSql::Text(visibility.actor_id.clone()));
    let actor = format!("?{}", values.len());
    let departments = if visibility.departments.is_empty() {
        None
    } else {
        let mut marks = Vec::with_capacity(visibility.departments.len());
        for department in &visibility.departments {
            values.push(ValueSql::Text(department.to_string()));
            marks.push(format!("?{}", values.len()));
        }
        Some(marks.join(", "))
    };
    operator_visibility_sql(conversation, &actor, departments.as_deref())
}

fn unread_expression(actor_position: usize, table: &str) -> String {
    format!(
        "EXISTS (
            SELECT 1 FROM messages m
             WHERE m.org_id = {table}.org_id
               AND m.conversation_id = {table}.id
               AND ({table}.status IS NULL OR {table}.status <> 'closed'
                    OR {table}.channel = 'internal')
               AND (m.direction = 'in'
                    OR (m.author_id IS NOT NULL AND m.author_id <> ?{actor_position}))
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
    let role = role_visibility_sql("conversations", Some(visibility), values);
    conditions.push(role);
}

enum ListingAfter {
    Id(String),
    Recent { activity_at: i64, id: String },
}

fn build_listing(
    org: String,
    filter: &FilterConversations,
    order: OrderConversations,
    after: Option<ListingAfter>,
    limit: i64,
) -> (String, Vec<ValueSql>) {
    let (mut conditions, mut values) = build_conditions(org, filter, false, false);
    let ordenacao = match order {
        OrderConversations::Id => {
            if let Some(ListingAfter::Id(after)) = after {
                values.push(ValueSql::Text(after));
                conditions.push(format!("id > ?{}", values.len()));
            }
            "id"
        }
        OrderConversations::Recent => {
            if let Some(ListingAfter::Recent { activity_at, id }) = after {
                values.push(ValueSql::Integer(activity_at));
                let activity_position = values.len();
                values.push(ValueSql::Text(id));
                let id_position = values.len();
                conditions.push(format!(
                    "(COALESCE(last_message_at, created_at) < ?{activity_position}
                      OR (COALESCE(last_message_at, created_at) = ?{activity_position}
                          AND id < ?{id_position}))"
                ));
            }
            "COALESCE(last_message_at, created_at) DESC, id DESC"
        }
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

type ConversationTransferRow = (
    String,
    bool,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
);
type ConversationReopenRow = (i64, String, String, String, Option<String>, Option<String>);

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
            let current: Option<ConversationReopenRow> = conn
                .query_row(
                    "SELECT version, status, channel, agent_id, assignee_id, personal_owner_id
                       FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((version_current, situation, channel, agent_id, previous_assignee, personal_owner)) =
                current
            else {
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
            if let Some(owner) = personal_owner {
                let changed = conn.execute(
                    "UPDATE conversations
                        SET status = 'transferred', assignee_id = ?3, assigned_at = ?4,
                            version = version + 1, updated_at = ?4
                      WHERE org_id = ?1 AND id = ?2 AND version = ?5",
                    params![text_org, text_id, owner, now, expected_i64],
                )?;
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
                let detail = serde_json::json!({
                    "assignee_id": &owner,
                    "previous_assignee_id": &previous_assignee,
                })
                .to_string();
                conn.execute(
                    "INSERT INTO audit_log
                        (id, org_id, actor_kind, actor_id, action, entity, entity_id, detail_json,
                         created_at)
                     VALUES (?1, ?2, 'admin_token', ?3, 'reopen', 'conversation', ?4, ?5, ?6)",
                    params![audit_id, text_org, actor, text_id, detail, now],
                )?;
                super::org_events::publish_conversation(conn, &text_org, &text_id, now)?;
                return Ok(());
            }
            if agent_is_reserved(conn, &text_org, &agent_id)? {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationWithoutAssistant {
                        id: text_id.clone(),
                    },
                ));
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
        self.0.write(move |conn| {
            let situation: Option<(String, String, Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT status, agent_id, assignee_id, personal_owner_id FROM conversations
                      WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((situation, agent_id, previous_assignee, personal_owner)) = situation else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if personal_owner.is_some() {
                return Err(poph_types::DomainError::Conflict {
                    entity: "conversation",
                    id: text_id.clone(),
                    reason: if assume {
                        "a personal conversation cannot be taken over".to_owned()
                    } else {
                        "a personal conversation cannot be handed back to the assistant".to_owned()
                    },
                }
                .into());
            }
            if situation == closed {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationClosed {
                        id: text_id.clone(),
                    },
                ));
            }
            if !assume && agent_is_reserved(conn, &text_org, &agent_id)? {
                return Err(StoreError::Domain(
                    poph_types::DomainError::ConversationWithoutAssistant {
                        id: text_id.clone(),
                    },
                ));
            }
            let event_detail = serde_json::json!({
                "conversation_id": &text_id,
                "status": status,
                "assignee_id": &assignee,
                "previous_assignee_id": &previous_assignee,
            })
            .to_string();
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
            let current: Option<(String, Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT status, assignee_id, personal_owner_id FROM conversations
                      WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((status, previous, personal_owner)) = current else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if personal_owner.is_some() {
                return Err(poph_types::DomainError::Conflict {
                    entity: "conversation",
                    id: text_id.clone(),
                    reason: "a personal conversation cannot be assigned".to_owned(),
                }
                .into());
            }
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
                "previous_assignee_id": &previous,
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
        self.0
            .read(move |conn| Ok(assignments_in(conn, org, ids)?.0))
    }

    pub fn member_line_access(
        &self,
        org: OrgId,
        id: ConversationId,
        actor: String,
    ) -> TransitionOutcome<MemberLineAccess> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let member = member_line_sql("conversations", "?3");
        let sql = format!(
            "SELECT CASE
                    WHEN {} THEN 1
                    WHEN {} THEN 2
                    ELSE 0
                END
               FROM conversations
              WHERE org_id = ?1 AND id = ?2",
            member.owned_by_actor, member.owned_by_other
        );
        self.0.read(move |conn| {
            let access = conn
                .query_row(&sql, params![text_org, text_id, actor], |row| {
                    row.get::<_, i64>(0)
                })
                .optional()
                .map_err(StoreError::from)?;
            Ok(match access {
                Some(1) => MemberLineAccess::Owner,
                Some(2) => MemberLineAccess::OtherOwner,
                _ => MemberLineAccess::NotMemberLine,
            })
        })
    }

    pub fn assignments_and_last_messages(
        &self,
        org: OrgId,
        ids: &[ConversationId],
    ) -> TransitionOutcome<AssignmentData> {
        self.0.read(move |conn| {
            let (assignments, channel_owners) = assignments_in(conn, org, ids)?;
            let last_messages = super::messages::last_by_conversation_in(conn, org, ids)?;
            Ok((assignments, last_messages, channel_owners))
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
                        CASE WHEN c.status = 'closed'
                                  AND COALESCE(c.channel, '') <> 'internal'
                             THEN 0
                             ELSE (SELECT COUNT(*)
                           FROM messages m
                          WHERE m.org_id = c.org_id
                            AND m.conversation_id = c.id
                            AND (m.direction = 'in'
                                 OR (m.author_id IS NOT NULL AND m.author_id <> ?2))
                            AND (
                                cr.conversation_id IS NULL
                                OR (cr.last_read_message_id IS NOT NULL
                                    AND m.id > cr.last_read_message_id)
                                OR (cr.last_read_message_id IS NULL
                                    AND m.created_at > cr.updated_at)
                            )
                        ) END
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
                let channel: String = conn
                    .query_row(
                        "SELECT channel FROM conversations WHERE org_id = ?1 AND id = ?2",
                        params![&text_org, &text_id],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)?;
                let detail = serde_json::json!({
                    "conversation_id": &text_id,
                    "actor_id": &for_write,
                    "last_read_message_id": &stored_marker,
                    "channel": &channel,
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
        self.transfer_internal(
            org,
            id,
            department_target,
            actor_id,
            detail_json,
            false,
            None,
        )
    }

    pub fn transfer_versioned(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
        expected_version: u64,
    ) -> TransitionOutcome<Conversation> {
        self.transfer_internal(
            org,
            id,
            department_target,
            actor_id,
            detail_json,
            false,
            Some(expected_version),
        )
    }

    pub fn transfer_audited(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
    ) -> TransitionOutcome<Conversation> {
        self.transfer_internal(
            org,
            id,
            department_target,
            actor_id,
            detail_json,
            true,
            None,
        )
    }

    pub fn transfer_audited_versioned(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
        expected_version: u64,
    ) -> TransitionOutcome<Conversation> {
        self.transfer_internal(
            org,
            id,
            department_target,
            actor_id,
            detail_json,
            true,
            Some(expected_version),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn transfer_internal(
        &self,
        org: OrgId,
        id: ConversationId,
        department_target: Option<DepartmentId>,
        actor_id: Option<String>,
        detail_json: String,
        refuse_closed: bool,
        expected_version: Option<u64>,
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
            let situation: Option<ConversationTransferRow> = conn
                .query_row(
                    "SELECT status, channel = 'site', assignee_id, target_department_id, personal_owner_id, version FROM conversations WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()?;
            let Some((
                situation,
                is_site,
                previous_assignee,
                previous_department,
                personal_owner,
                current_version,
            )) = situation
            else {
                return super::require::<()>(None, "conversation", &text_id);
            };
            if personal_owner.is_some() {
                return Err(poph_types::DomainError::Conflict {
                    entity: "conversation",
                    id: text_id.clone(),
                    reason: "a personal conversation does not allow transfer".to_owned(),
                }
                .into());
            }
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
            let version = current_version.max(0) as u64;
            if let Some(expected) = expected_version
                && expected != version
            {
                return Err(StoreError::Domain(poph_types::DomainError::VersionConflict {
                    entity: "conversation",
                    id: text_id.clone(),
                    expected,
                    current: version,
                }));
            }
            let changed = conn.execute(
                "UPDATE conversations
                    SET status = 'transferred',
                        target_department_id = COALESCE(?3, target_department_id),
                        assignee_id = NULL,
                        assigned_at = NULL,
                        version = version + 1,
                        updated_at = ?4
                  WHERE org_id = ?1 AND id = ?2 AND version = ?5",
                params![
                    text_org,
                    text_id,
                    department_target.map(|dep| dep.to_string()),
                    now,
                    current_version
                ],
            )?;
            if changed == 0 {
                return Err(conflict_or_missing(
                    conn,
                    "conversations",
                    "conversation",
                    &text_id,
                    &text_org,
                    expected_version.unwrap_or(version),
                ));
            }
            let target_department = department_target
                .map(|department| department.to_string())
                .or_else(|| previous_department.clone());
            let previous_department_event =
                (target_department != previous_department).then_some(previous_department.as_deref());
            super::org_events::publish_conversation_with_previous(
                conn,
                &text_org,
                &text_id,
                None,
                previous_department_event,
                now,
            )?;
            let mut event_detail = serde_json::json!({
                "conversation_id": &text_id,
                "status": "transferred",
                "assignee_id": null,
                "previous_assignee_id": &previous_assignee,
                "target_department_id": &target_department,
                "actor_id": &actor_id,
            });
            if let Some(previous) = previous_department_event {
                event_detail["previous_target_department_id"] = serde_json::json!(previous);
            }
            let event_detail = event_detail.to_string();
            write_org_event(
                conn,
                &text_org,
                Some(&text_id),
                EVENT_ASSIGNMENT_CHANGED,
                &event_detail,
                now,
            )?;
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
                    AND personal_owner_id IS NULL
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
        let after = page.after.map(|id| ListingAfter::Id(id.to_string()));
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
        let after = page.after.map(|id| ListingAfter::Id(id.to_string()));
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
        after: Option<(i64, String)>,
        limit: u32,
        counted: &FilterConversations,
        actor: &str,
    ) -> TransitionOutcome<(Vec<Conversation>, bool, InboxCounts)> {
        let limit = i64::from(limit.clamp(1, 200));
        let (list_sql, list_values) = build_listing(
            org.to_string(),
            filter,
            OrderConversations::Recent,
            after.map(|(activity_at, id)| ListingAfter::Recent { activity_at, id }),
            limit + 1,
        );
        let (count_sql, count_values) = counters_sql(org.to_string(), counted, actor);
        self.0.read(move |conn| {
            let mut conversations = query_conn(conn, &list_sql, &list_values)?;
            let has_more = i64::try_from(conversations.len()).unwrap_or(i64::MAX) > limit;
            if has_more {
                conversations.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            }
            let counts = counters_from_conn(conn, &count_sql, &count_values)?;
            Ok((conversations, has_more, counts))
        })
    }

    pub fn department_counts(
        &self,
        org: OrgId,
        actor: &str,
        person: Option<&str>,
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
        parameters.push(match person {
            Some(person) => ValueSql::Text(person.to_owned()),
            None => ValueSql::Null,
        });
        let person_position = parameters.len();
        let person = format!("?{person_position}");
        let unread = unread_expression(actor_position, "c");
        let sql = if visibility.is_some() {
            let membership = if membership_marks.is_empty() {
                "0".to_owned()
            } else {
                format!("d.id IN ({})", membership_marks.join(", "))
            };
            let actor = format!("?{actor_position}");
            let departments = format!(
                "SELECT department_id FROM department_memberships
                  WHERE org_id = ?1 AND actor_id = {actor}"
            );
            let visible = personal_visibility_sql(
                "c",
                &person,
                &operator_visibility_sql("c", &actor, Some(&departments)),
            );
            let assigned_visible = personal_visibility_sql("a", &person, "1");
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
                        COALESCE(MAX(CASE WHEN {visible}
                                           AND c.id IS NOT NULL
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
                           AND {assigned_visible}
                    ))
                  GROUP BY d.id
                  ORDER BY d.id"
            )
        } else {
            let visible = personal_visibility_sql("c", &person, "1");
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
                        COALESCE(MAX(CASE WHEN {visible}
                                           AND c.id IS NOT NULL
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
        person: Option<&str>,
        visibility: Option<&ConversationVisibility>,
    ) -> TransitionOutcome<OperationSnapshot> {
        let filter = FilterConversations {
            visibility: visibility.cloned(),
            viewer: Some(actor.to_owned()),
            person: person.map(str::to_owned),
            line: LineFilter::Company,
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
                        AND agent_id NOT IN (
                            SELECT id FROM agents
                             WHERE org_id = ?1 AND slug IN (?{}, ?{})
                        )
                      GROUP BY agent_id
                      ORDER BY total DESC, agent_id ASC
                      LIMIT ?{}
                    ) q
               LEFT JOIN agents a ON a.org_id = ?1 AND a.id = q.agent_id
              ORDER BY q.total DESC, q.agent_id ASC",
            base_values.len() + 1,
            base_values.len() + 2,
            base_values.len() + 3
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
            by_agent_values.push(ValueSql::Text(RESERVED_AGENT_SLUGS[0].to_owned()));
            by_agent_values.push(ValueSql::Text(RESERVED_AGENT_SLUGS[1].to_owned()));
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
        let now = self.0.now();
        self.0.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE conversations SET summary = ?3
                      WHERE org_id = ?1 AND id = ?2 AND summary IS NOT ?3",
                    params![text_org, text_id, summary],
                )
                .map_err(StoreError::from)?;
            if changed > 0 {
                super::org_events::publish_conversation(conn, &text_org, &text_id, now)?;
            }
            Ok(())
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
        personal_owner_id: row.get(14)?,
        last_outbound_at: row.get(15)?,
        assistant_after_first_message: row.get::<_, i64>(16)? != 0,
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
    Superseded {
        preferred: &'a str,
    },
}

struct ReopenRow {
    version: i64,
    status: String,
    channel: String,
    assignee_id: Option<String>,
    updated_at: i64,
    agent_id: String,
    integration_id: Option<String>,
    personal_owner_id: Option<String>,
}

pub(crate) fn reopen_conversation_conn(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    source: ReopenSource<'_>,
    now: i64,
    publish: bool,
) -> TransitionOutcome<ReopenOutcome> {
    let (trigger, message_id, actor_kind, actor_id, mut final_status, mut final_assignee): (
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
    let current: Option<ReopenRow> = conn
        .query_row(
            "SELECT version, status, channel, assignee_id, updated_at, agent_id, integration_id,
                    personal_owner_id
               FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| {
                Ok(ReopenRow {
                    version: row.get(0)?,
                    status: row.get(1)?,
                    channel: row.get(2)?,
                    assignee_id: row.get(3)?,
                    updated_at: row.get(4)?,
                    agent_id: row.get(5)?,
                    integration_id: row.get(6)?,
                    personal_owner_id: row.get(7)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(ReopenRow {
        version: version_current,
        status: situation,
        channel,
        assignee_id: previous_assignee,
        updated_at,
        agent_id,
        integration_id,
        personal_owner_id,
    }) = current
    else {
        return match source {
            ReopenSource::Manual { .. } => {
                super::require::<ReopenOutcome>(None, "conversation", id)
            }
            _ => Ok(ReopenOutcome::NotReopened),
        };
    };
    if let Some(owner) = personal_owner_id {
        final_status = ConversationStatus::Transferred;
        final_assignee = Some(owner);
    } else if agent_is_reserved(conn, org, &agent_id)? {
        final_status = ConversationStatus::Transferred;
        final_assignee = match &source {
            ReopenSource::Human { actor, .. } => Some((*actor).to_owned()),
            ReopenSource::Customer { .. }
            | ReopenSource::Device { .. }
            | ReopenSource::Manual { .. } => {
                let owner = member_owner_of_integration(conn, org, integration_id.as_deref())?;
                if owner.is_some() {
                    owner
                } else {
                    super::boxes::active_member_owner(conn, org, previous_assignee.as_deref())?
                }
            }
            ReopenSource::Agent { .. } => None,
        };
    }
    let final_assigned_at = match (final_status, final_assignee.as_deref()) {
        (ConversationStatus::Transferred, Some(_)) => Some(now),
        _ => None,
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
                "previous_assignee_id": &previous_assignee,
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn repoint_conversations_for_integration_agent(
    conn: &rusqlite::Connection,
    org: &str,
    integration: &str,
    target_agent: &str,
    to_no_assistant: bool,
    owner_actor_id: Option<&str>,
    previous_owner_actor_id: Option<&str>,
    department: Option<DepartmentId>,
    now: i64,
    actor_id: &str,
) -> TransitionOutcome<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT id, status, agent_id, assignee_id, assigned_at, target_department_id
           FROM conversations
          WHERE org_id = ?1 AND integration_id = ?2 AND status <> 'closed'
                AND personal_owner_id IS NULL
          ORDER BY id",
    )?;
    let rows = statement.query_map(params![org, integration], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<String>>(5)?,
        ))
    })?;
    let mut candidates = Vec::new();
    for row in rows {
        candidates.push(row?);
    }
    drop(statement);
    let open = ConversationStatus::Open.as_text();
    let transferred = ConversationStatus::Transferred.as_text();
    let department_id = department.map(|id| id.to_string());
    let mut changed = Vec::new();
    for (id, status, agent_id, assignee_id, assigned_at, target_department_id) in candidates {
        let was_open = status == open;
        let (new_status, new_assignee, new_assigned_at, new_target_department) =
            if let Some(owner) = owner_actor_id {
                let needs_owner = was_open || (status == transferred && assignee_id.is_none());
                if needs_owner {
                    (
                        transferred.to_owned(),
                        Some(owner.to_owned()),
                        Some(now),
                        None,
                    )
                } else {
                    (
                        status.clone(),
                        assignee_id.clone(),
                        assigned_at,
                        target_department_id.clone(),
                    )
                }
            } else if to_no_assistant && was_open {
                (transferred.to_owned(), None, None, department_id.clone())
            } else {
                (
                    status.clone(),
                    assignee_id.clone(),
                    assigned_at,
                    target_department_id.clone(),
                )
            };
        let differs = agent_id != target_agent
            || new_status != status
            || new_assignee != assignee_id
            || new_assigned_at != assigned_at
            || new_target_department != target_department_id;
        if !differs {
            continue;
        }
        let assignment_changed = new_assignee != assignee_id || new_assigned_at != assigned_at;
        let department_changed = new_target_department != target_department_id;
        let previous_assignee = if assignment_changed {
            assignee_id
                .clone()
                .or_else(|| previous_owner_actor_id.map(str::to_owned))
        } else {
            None
        };
        conn.execute(
            "UPDATE conversations
                SET agent_id = ?3, status = ?4, assignee_id = ?5, assigned_at = ?6,
                    target_department_id = ?7, version = version + 1, updated_at = ?8
              WHERE org_id = ?1 AND id = ?2",
            params![
                org,
                id,
                target_agent,
                new_status,
                new_assignee,
                new_assigned_at,
                new_target_department,
                now
            ],
        )
        .map_err(StoreError::from)?;
        conn.execute(
            "UPDATE cases
                SET agent_id = ?3, version = version + 1
              WHERE org_id = ?1 AND conversation_id = ?2 AND status = 'open'",
            params![org, id, target_agent],
        )
        .map_err(StoreError::from)?;
        super::org_events::publish_conversation_with_previous(
            conn,
            org,
            &id,
            previous_assignee.as_deref(),
            department_changed.then_some(target_department_id.as_deref()),
            now,
        )?;
        if assignment_changed {
            let mut assignment_detail = serde_json::json!({
                "conversation_id": &id,
                "status": &new_status,
                "assignee_id": &new_assignee,
                "assigned_at": new_assigned_at,
                "actor_id": actor_id,
                "previous_assignee_id": &previous_assignee,
            });
            if department_changed {
                assignment_detail["previous_target_department_id"] =
                    serde_json::json!(target_department_id.as_deref());
            }
            let assignment_detail = assignment_detail.to_string();
            write_org_event(
                conn,
                org,
                Some(&id),
                EVENT_ASSIGNMENT_CHANGED,
                &assignment_detail,
                now,
            )?;
        }
        changed.push(id);
    }
    Ok(changed)
}

fn member_owner_of_integration(
    conn: &rusqlite::Connection,
    org: &str,
    integration: Option<&str>,
) -> TransitionOutcome<Option<String>> {
    let Some(integration) = integration else {
        return Ok(None);
    };
    let owner: Option<Option<String>> = conn
        .query_row(
            "SELECT owner_actor_id FROM integrations WHERE org_id = ?1 AND id = ?2",
            params![org, integration],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    super::boxes::active_member_owner(conn, org, owner.flatten().as_deref())
}

fn agent_is_reserved(
    conn: &rusqlite::Connection,
    org: &str,
    agent_id: &str,
) -> TransitionOutcome<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents
                        WHERE org_id = ?1 AND id = ?2 AND slug IN (?3, ?4))",
        params![
            org,
            agent_id,
            RESERVED_AGENT_SLUGS[0],
            RESERVED_AGENT_SLUGS[1]
        ],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

fn mark_all_read_on_close(
    conn: &rusqlite::Connection,
    org: &str,
    id: &str,
    now: i64,
    admin_actor: Option<&str>,
) -> TransitionOutcome<()> {
    let newest: Option<String> = conn
        .query_row(
            "SELECT id FROM messages
              WHERE org_id = ?1 AND conversation_id = ?2
              ORDER BY id DESC LIMIT 1",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(newest) = newest else {
        return Ok(());
    };
    conn.execute(
        "UPDATE conversation_reads
            SET last_read_message_id = ?3, updated_at = ?4
          WHERE conversation_id = ?2
            AND (last_read_message_id IS NULL OR last_read_message_id < ?3)",
        params![org, id, newest, now],
    )
    .map_err(StoreError::from)?;
    let sql = "INSERT OR IGNORE INTO conversation_reads
            (conversation_id, actor_id, last_read_message_id, updated_at)
         SELECT ?2, actor_id, ?3, ?4 FROM (
            SELECT actor_id FROM actor_profiles WHERE org_id = ?1
            UNION SELECT actor_id FROM department_memberships WHERE org_id = ?1
            UNION SELECT actor_id FROM conversation_participants WHERE conversation_id = ?2
            UNION SELECT cr.actor_id FROM conversation_reads cr
                   JOIN conversations c ON c.id = cr.conversation_id
                  WHERE c.org_id = ?1
            UNION SELECT assignee_id FROM conversations
                  WHERE org_id = ?1 AND id = ?2 AND assignee_id IS NOT NULL
            UNION SELECT owner_actor_id FROM integrations
                  WHERE org_id = ?1
                    AND id = (SELECT integration_id FROM conversations
                               WHERE org_id = ?1 AND id = ?2)
                    AND owner_actor_id IS NOT NULL
            UNION SELECT DISTINCT author_id FROM messages
                  WHERE org_id = ?1 AND conversation_id = ?2 AND author_id IS NOT NULL
            UNION SELECT ?5)
          WHERE actor_id IS NOT NULL AND actor_id <> ''";
    conn.execute(
        sql,
        params![org, id, newest, now, admin_actor.unwrap_or("")],
    )
    .map_err(StoreError::from)?;
    Ok(())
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
    let (by, reason, actor_kind, actor_id, detail, read_actor): (
        poph_types::ClosedBy,
        String,
        &'static str,
        String,
        String,
        Option<String>,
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
                Some((*actor).to_owned()),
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
                None,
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
                None,
            )
        }
        CloseSource::Superseded { preferred } => {
            let changed = conn.execute(
                "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3 WHERE org_id = ?1 AND id = ?2 AND status IN ('open', 'transferred')",
                params![org, id, now],
            )?;
            if changed == 0 {
                return Ok(false);
            }
            let detail = serde_json::json!({
                "reason": "superseded",
                "preferred_conversation_id": preferred,
            })
            .to_string();
            (
                poph_types::ClosedBy::System,
                REASON_CLOSING_SUPERSEDED.to_owned(),
                "system",
                "conversation_route".to_owned(),
                detail,
                None,
            )
        }
    };
    mark_all_read_on_close(conn, org, id, now, read_actor.as_deref())?;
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

#[cfg(test)]
mod reopen_tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    use poph_types::{DomainError, EventActor, OrgId, RecordEventKind, RecordStatus};

    use super::*;
    use crate::model::{Agent, Case, NewAgent, NewOrg, Org};

    struct Scenario {
        folder: PathBuf,
        store: Option<Store>,
        now: Arc<AtomicI64>,
    }

    impl Scenario {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let folder = std::env::temp_dir().join(format!(
                "poph-reopen-unit-{label}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).expect("creates the test folder");
            let now = Arc::new(AtomicI64::new(1_700_000_000_000));
            let tick = now.clone();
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

        fn advance(&self) -> i64 {
            self.now.fetch_add(1_000, Ordering::SeqCst) + 1_000
        }

        fn org(&self, slug: &str) -> Org {
            self.store()
                .orgs()
                .create(NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                })
                .expect("creates the org")
        }

        fn agent(&self, org: &Org, slug: &str) -> Agent {
            self.store()
                .agents()
                .create(
                    org.id,
                    NewAgent {
                        name: format!("Agent {slug}"),
                        slug: slug.to_owned(),
                        ..NewAgent::default()
                    },
                )
                .expect("creates the agent")
        }

        fn conversation(&self, org: &Org, agent: &Agent, channel: &str) -> Conversation {
            self.store()
                .conversations()
                .create(
                    org.id,
                    NewConversation {
                        agent_id: agent.id,
                        integration_id: None,
                        channel: channel.to_owned(),
                        external_peer: Some(format!("peer-{channel}")),
                        target_department: None,
                    },
                )
                .expect("creates the conversation")
        }

        fn assign(&self, org: &Org, conversation: &Conversation, assignee: &str) {
            self.store()
                .conversations()
                .assign_audited(
                    org.id,
                    conversation.id,
                    Some(assignee.to_owned()),
                    "user:manager".to_owned(),
                )
                .expect("assigns the conversation");
        }

        fn closed(
            &self,
            org: &Org,
            agent: &Agent,
            channel: &str,
            assignee: Option<&str>,
        ) -> Conversation {
            let conversation = self.conversation(org, agent, channel);
            if let Some(assignee) = assignee {
                self.assign(org, &conversation, assignee);
            }
            let current = self
                .store()
                .conversations()
                .get(org.id, conversation.id)
                .expect("reads the conversation");
            self.advance();
            self.store()
                .conversations()
                .close_audited(org.id, conversation.id, current.version, "token".to_owned())
                .expect("closes the conversation")
        }

        fn assignment(&self, org: OrgId, id: ConversationId) -> ConversationAssignment {
            self.store()
                .conversations()
                .assignments(org, &[id])
                .expect("reads the assignment")
                .remove(&id)
                .expect("the conversation has an assignment row")
        }

        fn case_of(&self, org: OrgId, id: ConversationId) -> Option<Case> {
            self.store()
                .cases()
                .by_conversation(org, id)
                .expect("reads the case")
        }

        fn audit_count(&self, org: OrgId, id: ConversationId, action: &str) -> i64 {
            let text_org = org.to_string();
            let text_id = id.to_string();
            let action = action.to_owned();
            self.store()
                .read(|conn| {
                    conn.query_row(
                        "SELECT COUNT(*) FROM audit_log
                          WHERE org_id = ?1 AND action = ?2 AND entity = 'conversation' AND entity_id = ?3",
                        params![text_org, action, text_id],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)
                })
                .expect("counts the audit rows")
        }

        fn org_event_count(&self, org: OrgId, id: ConversationId, kind: &str) -> i64 {
            let text_org = org.to_string();
            let text_id = id.to_string();
            let kind = kind.to_owned();
            self.store()
                .read(|conn| {
                    conn.query_row(
                        "SELECT COUNT(*) FROM org_events
                          WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3",
                        params![text_org, text_id, kind],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)
                })
                .expect("counts the org events")
        }

        fn reopen_audit(&self, org: OrgId, id: ConversationId) -> crate::model::AuditEntry {
            let records = self
                .store()
                .audit()
                .list(org, Page::default())
                .expect("lists the audit");
            records
                .into_iter()
                .find(|record| {
                    record.action == "reopen"
                        && record.entity_id.as_deref() == Some(id.to_string().as_str())
                })
                .expect("the reopening audit row")
        }

        fn reopen_customer(
            &self,
            org: OrgId,
            id: ConversationId,
            message_id: Option<&str>,
            now: i64,
            publish: bool,
        ) -> TransitionOutcome<ReopenOutcome> {
            let org_t = org.to_string();
            let id_t = id.to_string();
            let msg_t = message_id.map(str::to_owned);
            self.store().write(move |conn| {
                reopen_conversation_conn(
                    conn,
                    &org_t,
                    &id_t,
                    ReopenSource::Customer {
                        message_id: msg_t.as_deref(),
                    },
                    now,
                    publish,
                )
            })
        }

        fn reopen_agent(
            &self,
            org: OrgId,
            id: ConversationId,
            agent: &str,
            message_id: Option<&str>,
            now: i64,
            publish: bool,
        ) -> TransitionOutcome<ReopenOutcome> {
            let org_t = org.to_string();
            let id_t = id.to_string();
            let agent_t = agent.to_owned();
            let msg_t = message_id.map(str::to_owned);
            self.store().write(move |conn| {
                reopen_conversation_conn(
                    conn,
                    &org_t,
                    &id_t,
                    ReopenSource::Agent {
                        agent: &agent_t,
                        turn_id: Some("turn-1"),
                        message_id: msg_t.as_deref(),
                    },
                    now,
                    publish,
                )
            })
        }

        fn reopen_human(
            &self,
            org: OrgId,
            id: ConversationId,
            actor: &str,
            message_id: Option<&str>,
            now: i64,
            publish: bool,
        ) -> TransitionOutcome<ReopenOutcome> {
            let org_t = org.to_string();
            let id_t = id.to_string();
            let actor_t = actor.to_owned();
            let msg_t = message_id.map(str::to_owned);
            self.store().write(move |conn| {
                reopen_conversation_conn(
                    conn,
                    &org_t,
                    &id_t,
                    ReopenSource::Human {
                        actor: &actor_t,
                        message_id: msg_t.as_deref(),
                    },
                    now,
                    publish,
                )
            })
        }

        fn reopen_device(
            &self,
            org: OrgId,
            id: ConversationId,
            message_id: Option<&str>,
            now: i64,
            publish: bool,
        ) -> TransitionOutcome<ReopenOutcome> {
            let org_t = org.to_string();
            let id_t = id.to_string();
            let msg_t = message_id.map(str::to_owned);
            self.store().write(move |conn| {
                reopen_conversation_conn(
                    conn,
                    &org_t,
                    &id_t,
                    ReopenSource::Device {
                        message_id: msg_t.as_deref(),
                    },
                    now,
                    publish,
                )
            })
        }

        fn reopen_manual(
            &self,
            org: OrgId,
            id: ConversationId,
            actor: &str,
            expected: u64,
            now: i64,
            publish: bool,
        ) -> TransitionOutcome<ReopenOutcome> {
            let org_t = org.to_string();
            let id_t = id.to_string();
            let actor_t = actor.to_owned();
            self.store().write(move |conn| {
                reopen_conversation_conn(
                    conn,
                    &org_t,
                    &id_t,
                    ReopenSource::Manual {
                        actor: &actor_t,
                        expected,
                    },
                    now,
                    publish,
                )
            })
        }
    }

    impl Drop for Scenario {
        fn drop(&mut self) {
            let _ = self.store.take();
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn reopening_case_event(
        scenario: &Scenario,
        org: OrgId,
        case_id: poph_types::RecordId,
    ) -> crate::model::RecordEvent {
        let events = scenario
            .store()
            .cases()
            .events(org, case_id, None, 50)
            .expect("case events");
        events
            .into_iter()
            .rev()
            .find(|event| {
                event.kind == RecordEventKind::RecordOpened
                    && event.payload_json.contains("\"reopened\":true")
            })
            .expect("the reopening case_opened event")
    }

    #[test]
    fn customer_reopens_closed_to_open_without_assignee() {
        let scenario = Scenario::new("customer");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");

        let outcome = scenario
            .reopen_customer(org.id, closed.id, Some("msg-1"), scenario.advance(), true)
            .expect("reopens for the customer");

        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Open,
                assignee_id: None,
            }
        );
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Open);
        assert_eq!(reopened.version, closed.version + 1);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(assignment.assignee_id, None);
        assert_eq!(assignment.assigned_at, None);
        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::System);
        let payload: serde_json::Value =
            serde_json::from_str(&event.payload_json).expect("case event payload");
        assert_eq!(payload["trigger"], "customer");
        assert_eq!(payload["message_id"], "msg-1");

        let audit = scenario.reopen_audit(org.id, closed.id);
        assert_eq!(audit.actor_kind, "system");
        assert_eq!(audit.actor_id.as_deref(), Some("auto_reopen"));
        let detail: serde_json::Value =
            serde_json::from_str(&audit.detail_json).expect("audit detail");
        assert_eq!(detail["trigger"], "customer");
        assert_eq!(detail["message_id"], "msg-1");
        assert_eq!(detail["previous_assignee_id"], "user:attendant");
        assert_eq!(
            detail["previous_closed_at"],
            case_before.closed_at.expect("closed at")
        );
    }

    #[test]
    fn agent_reopens_closed_to_open_without_assignee() {
        let scenario = Scenario::new("agent");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");

        let outcome = scenario
            .reopen_agent(
                org.id,
                closed.id,
                &agent.id.to_string(),
                Some("msg-2"),
                scenario.advance(),
                true,
            )
            .expect("reopens for the agent answer");

        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Open,
                assignee_id: None,
            }
        );
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Open);
        assert_eq!(reopened.version, closed.version + 1);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(assignment.assignee_id, None);
        assert_eq!(assignment.assigned_at, None);
        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::System);

        let audit = scenario.reopen_audit(org.id, closed.id);
        assert_eq!(audit.actor_kind, "system");
        assert_eq!(
            audit.actor_id.as_deref(),
            Some(agent.id.to_string().as_str())
        );
        let detail: serde_json::Value =
            serde_json::from_str(&audit.detail_json).expect("audit detail");
        assert_eq!(detail["trigger"], "agent");
        assert_eq!(detail["message_id"], "msg-2");
    }

    #[test]
    fn human_reopens_closed_to_transferred_with_actor() {
        let scenario = Scenario::new("human");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", None);
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");
        let now = scenario.advance();

        let outcome = scenario
            .reopen_human(
                org.id,
                closed.id,
                "user:attendant",
                Some("msg-3"),
                now,
                true,
            )
            .expect("reopens for the human sender");

        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Transferred,
                assignee_id: Some("user:attendant".to_owned()),
            }
        );
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Transferred);
        assert_eq!(reopened.version, closed.version + 1);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(assignment.assignee_id.as_deref(), Some("user:attendant"));
        assert_eq!(assignment.assigned_at, Some(now));
        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::Attendant);

        let audit = scenario.reopen_audit(org.id, closed.id);
        assert_eq!(audit.actor_kind, "human");
        assert_eq!(audit.actor_id.as_deref(), Some("user:attendant"));
        let detail: serde_json::Value =
            serde_json::from_str(&audit.detail_json).expect("audit detail");
        assert_eq!(detail["trigger"], "human");
        assert_eq!(detail["message_id"], "msg-3");
    }

    #[test]
    fn device_reopens_closed_to_transferred_without_assignee() {
        let scenario = Scenario::new("device");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");

        let outcome = scenario
            .reopen_device(org.id, closed.id, Some("msg-4"), scenario.advance(), true)
            .expect("reopens for the device message");

        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Transferred,
                assignee_id: None,
            }
        );
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Transferred);
        assert_eq!(reopened.version, closed.version + 1);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(assignment.assignee_id, None);
        assert_eq!(assignment.assigned_at, None);
        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::System);

        let audit = scenario.reopen_audit(org.id, closed.id);
        assert_eq!(audit.actor_kind, "system");
        assert_eq!(audit.actor_id.as_deref(), Some("device"));
        let detail: serde_json::Value =
            serde_json::from_str(&audit.detail_json).expect("audit detail");
        assert_eq!(detail["trigger"], "device");
        assert_eq!(detail["message_id"], "msg-4");
    }

    #[test]
    fn manual_conn_reopens_closed_and_checks_version() {
        let scenario = Scenario::new("manual-conn");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");

        let conflict = scenario
            .reopen_manual(
                org.id,
                closed.id,
                "token-1",
                closed.version + 7,
                scenario.advance(),
                true,
            )
            .expect_err("an old version does not reopen at the conn level");
        assert!(matches!(
            conflict,
            StoreError::Domain(DomainError::VersionConflict { .. })
        ));
        let untouched = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(untouched.status, ConversationStatus::Closed);
        assert_eq!(untouched.version, closed.version);

        let outcome = scenario
            .reopen_manual(
                org.id,
                closed.id,
                "token-1",
                closed.version,
                scenario.advance(),
                true,
            )
            .expect("reopens manually at the conn level");
        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Open,
                assignee_id: None,
            }
        );
        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::Admin);
        let audit = scenario.reopen_audit(org.id, closed.id);
        assert_eq!(audit.actor_kind, "admin_token");
        assert_eq!(audit.actor_id.as_deref(), Some("token-1"));
    }

    #[test]
    fn reopened_case_is_open_accepts_events_and_records_case_opened() {
        let scenario = Scenario::new("case-reopened");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", None);
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");
        assert_eq!(case_before.status, RecordStatus::Closed);

        let refused_before = scenario
            .store()
            .cases()
            .register_event(
                org.id,
                case_before.id,
                crate::model::NewRecordEvent {
                    execution_id: None,
                    kind: RecordEventKind::StepEntered,
                    actor_kind: EventActor::Agent,
                    actor_ref: None,
                    payload_json: "{}".to_owned(),
                    idempotency_key: None,
                },
            )
            .expect_err("a closed case refuses a new event");
        assert!(matches!(
            refused_before,
            StoreError::Domain(DomainError::RecordClosed { .. })
        ));

        scenario
            .reopen_customer(
                org.id,
                closed.id,
                Some("msg-case"),
                scenario.advance(),
                true,
            )
            .expect("reopens the conversation and its case");

        let case_after = scenario
            .store()
            .cases()
            .get(org.id, case_before.id)
            .expect("reads the case");
        assert_eq!(case_after.status, RecordStatus::Open);
        assert_eq!(case_after.closed_at, None);
        assert_eq!(case_after.closed_by, None);
        assert_eq!(case_after.closed_reason, None);
        assert_eq!(case_after.version, case_before.version + 1);

        let event = reopening_case_event(&scenario, org.id, case_before.id);
        assert_eq!(event.actor_kind, EventActor::System);
        let payload: serde_json::Value =
            serde_json::from_str(&event.payload_json).expect("case event payload");
        assert_eq!(payload["reopened"], true);
        assert_eq!(payload["trigger"], "customer");
        assert_eq!(payload["message_id"], "msg-case");

        scenario
            .store()
            .cases()
            .register_event(
                org.id,
                case_before.id,
                crate::model::NewRecordEvent {
                    execution_id: None,
                    kind: RecordEventKind::StepEntered,
                    actor_kind: EventActor::Agent,
                    actor_ref: None,
                    payload_json: "{}".to_owned(),
                    idempotency_key: None,
                },
            )
            .expect("the reopened case accepts a new event");
    }

    #[test]
    fn site_conversation_without_case_reopens_without_error() {
        let scenario = Scenario::new("site");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let (id, created) = scenario
            .store()
            .site_chat()
            .create(org.id, agent.id, "visitor-1".to_owned())
            .expect("creates the site conversation");
        assert!(created);
        assert!(
            scenario.case_of(org.id, id).is_none(),
            "a site conversation has no case"
        );
        let closed_at = scenario.advance();
        let text_org = org.id.to_string();
        let text_id = id.to_string();
        scenario
            .store()
            .write(move |conn| {
                conn.execute(
                    "UPDATE conversations SET status = 'closed', version = version + 1, updated_at = ?3
                      WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_id, closed_at],
                )?;
                Ok(())
            })
            .expect("closes the site conversation");

        let outcome = scenario
            .reopen_customer(org.id, id, Some("msg-site"), scenario.advance(), true)
            .expect("reopens without a case");

        assert_eq!(
            outcome,
            ReopenOutcome::Reopened {
                status: ConversationStatus::Open,
                assignee_id: None,
            }
        );
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Open);
        assert!(scenario.case_of(org.id, id).is_none());
        let audit = scenario.reopen_audit(org.id, id);
        let detail: serde_json::Value =
            serde_json::from_str(&audit.detail_json).expect("audit detail");
        assert_eq!(detail["trigger"], "customer");
        assert_eq!(detail["previous_closed_at"], closed_at);
    }

    #[test]
    fn non_eligible_channels_do_not_reopen_and_leave_everything_untouched() {
        let scenario = Scenario::new("channels");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        for channel in ["internal", "assistant", "cli", "custom-adapter"] {
            let closed = scenario.closed(&org, &agent, channel, Some("user:attendant"));
            let case_before = scenario.case_of(org.id, closed.id).expect("the case");
            let case_events_before = scenario
                .store()
                .cases()
                .events(org.id, case_before.id, None, 50)
                .expect("case events");
            let audit_before = scenario.audit_count(org.id, closed.id, "close");
            let updated_before =
                scenario.org_event_count(org.id, closed.id, "conversation.updated");
            let assigned_before = scenario.org_event_count(org.id, closed.id, "assignment.changed");

            let outcome = scenario
                .reopen_customer(
                    org.id,
                    closed.id,
                    Some("msg-blocked"),
                    scenario.advance(),
                    true,
                )
                .expect("the blocked reopening answers");

            assert_eq!(outcome, ReopenOutcome::NotReopened, "channel {channel}");
            let after = scenario
                .store()
                .conversations()
                .get(org.id, closed.id)
                .expect("reads the conversation");
            assert_eq!(
                after.status,
                ConversationStatus::Closed,
                "channel {channel}"
            );
            assert_eq!(after.version, closed.version, "channel {channel}");
            assert_eq!(after.updated_at, closed.updated_at, "channel {channel}");
            let assignment = scenario.assignment(org.id, closed.id);
            assert_eq!(
                assignment.assignee_id.as_deref(),
                Some("user:attendant"),
                "channel {channel}"
            );
            let case_after = scenario
                .store()
                .cases()
                .get(org.id, case_before.id)
                .expect("reads the case");
            assert_eq!(case_after, case_before, "channel {channel}");
            let case_events_after = scenario
                .store()
                .cases()
                .events(org.id, case_before.id, None, 50)
                .expect("case events");
            assert_eq!(case_events_after, case_events_before, "channel {channel}");
            assert_eq!(
                scenario.audit_count(org.id, closed.id, "reopen"),
                0,
                "channel {channel}"
            );
            assert_eq!(
                scenario.audit_count(org.id, closed.id, "close"),
                audit_before,
                "channel {channel}"
            );
            assert_eq!(
                scenario.org_event_count(org.id, closed.id, "conversation.updated"),
                updated_before,
                "channel {channel}"
            );
            assert_eq!(
                scenario.org_event_count(org.id, closed.id, "assignment.changed"),
                assigned_before,
                "channel {channel}"
            );
        }
    }

    #[test]
    fn open_and_transferred_are_not_reopened_by_automatic_sources() {
        let scenario = Scenario::new("not-closed");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let agent_text = agent.id.to_string();

        let open = scenario.conversation(&org, &agent, "whatsapp");
        for outcome in [
            scenario
                .reopen_customer(org.id, open.id, Some("msg-open"), scenario.advance(), true)
                .expect("answers without reopening"),
            scenario
                .reopen_agent(
                    org.id,
                    open.id,
                    &agent_text,
                    Some("msg-open"),
                    scenario.advance(),
                    true,
                )
                .expect("answers without reopening"),
            scenario
                .reopen_device(org.id, open.id, Some("msg-open"), scenario.advance(), true)
                .expect("answers without reopening"),
            scenario
                .reopen_human(
                    org.id,
                    open.id,
                    "user:attendant",
                    Some("msg-open"),
                    scenario.advance(),
                    true,
                )
                .expect("answers without reopening"),
        ] {
            assert_eq!(outcome, ReopenOutcome::NotReopened);
        }
        let open_after = scenario
            .store()
            .conversations()
            .get(org.id, open.id)
            .expect("reads the conversation");
        assert_eq!(open_after.status, ConversationStatus::Open);
        assert_eq!(open_after.version, open.version);
        assert_eq!(open_after.updated_at, open.updated_at);
        assert_eq!(scenario.audit_count(org.id, open.id, "reopen"), 0);

        let transferred = scenario.conversation(&org, &agent, "whatsapp");
        let transferred = scenario
            .store()
            .conversations()
            .change_status(
                org.id,
                transferred.id,
                transferred.version,
                ConversationStatus::Transferred,
                None,
            )
            .expect("transfers the conversation");
        let outcome = scenario
            .reopen_customer(
                org.id,
                transferred.id,
                Some("msg-transferred"),
                scenario.advance(),
                true,
            )
            .expect("answers without reopening");
        assert_eq!(outcome, ReopenOutcome::NotReopened);
        let transferred_after = scenario
            .store()
            .conversations()
            .get(org.id, transferred.id)
            .expect("reads the conversation");
        assert_eq!(transferred_after.status, ConversationStatus::Transferred);
        assert_eq!(transferred_after.version, transferred.version);
        assert_eq!(transferred_after.updated_at, transferred.updated_at);
        assert_eq!(scenario.audit_count(org.id, transferred.id, "reopen"), 0);
    }

    #[test]
    fn second_reopen_returns_not_reopened_without_duplicate_audit_or_event() {
        let scenario = Scenario::new("twice");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_id = scenario.case_of(org.id, closed.id).expect("the case").id;

        let first = scenario
            .reopen_customer(
                org.id,
                closed.id,
                Some("msg-once"),
                scenario.advance(),
                true,
            )
            .expect("the first reopening");
        assert!(matches!(first, ReopenOutcome::Reopened { .. }));
        let updated_after_first =
            scenario.org_event_count(org.id, closed.id, "conversation.updated");
        let assigned_after_first =
            scenario.org_event_count(org.id, closed.id, "assignment.changed");

        let second = scenario
            .reopen_customer(
                org.id,
                closed.id,
                Some("msg-twice"),
                scenario.advance(),
                true,
            )
            .expect("the second call answers");
        assert_eq!(second, ReopenOutcome::NotReopened);
        assert_eq!(scenario.audit_count(org.id, closed.id, "reopen"), 1);
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "conversation.updated"),
            updated_after_first
        );
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "assignment.changed"),
            assigned_after_first
        );
        let events = scenario
            .store()
            .cases()
            .events(org.id, case_id, None, 50)
            .expect("case events");
        assert_eq!(
            events
                .iter()
                .filter(|event| event.payload_json.contains("\"reopened\":true"))
                .count(),
            1
        );
    }

    #[test]
    fn publish_true_emits_one_updated_and_assignment_changed_only_on_change() {
        let scenario = Scenario::new("publish");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");

        let assigned_closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let updated_before =
            scenario.org_event_count(org.id, assigned_closed.id, "conversation.updated");
        let assigned_before =
            scenario.org_event_count(org.id, assigned_closed.id, "assignment.changed");
        scenario
            .reopen_customer(
                org.id,
                assigned_closed.id,
                Some("msg-pub-1"),
                scenario.advance(),
                true,
            )
            .expect("reopens clearing the assignee");
        assert_eq!(
            scenario.org_event_count(org.id, assigned_closed.id, "conversation.updated"),
            updated_before + 1
        );
        assert_eq!(
            scenario.org_event_count(org.id, assigned_closed.id, "assignment.changed"),
            assigned_before + 1
        );
        let events = scenario
            .store()
            .org_events()
            .list_since(org.id, None, 1_000)
            .expect("lists the org events");
        let updated = events
            .iter()
            .rev()
            .find(|event| {
                event.conversation_id == Some(assigned_closed.id)
                    && event.kind == "conversation.updated"
            })
            .expect("the reopening update event");
        let payload: serde_json::Value =
            serde_json::from_str(&updated.payload).expect("event payload");
        assert_eq!(payload["status"], "open");
        assert_eq!(payload["assignee_id"], serde_json::Value::Null);

        let unassigned_closed = scenario.closed(&org, &agent, "whatsapp", None);
        let updated_before =
            scenario.org_event_count(org.id, unassigned_closed.id, "conversation.updated");
        let assigned_before =
            scenario.org_event_count(org.id, unassigned_closed.id, "assignment.changed");
        scenario
            .reopen_customer(
                org.id,
                unassigned_closed.id,
                Some("msg-pub-2"),
                scenario.advance(),
                true,
            )
            .expect("reopens without an assignee change");
        assert_eq!(
            scenario.org_event_count(org.id, unassigned_closed.id, "conversation.updated"),
            updated_before + 1
        );
        assert_eq!(
            scenario.org_event_count(org.id, unassigned_closed.id, "assignment.changed"),
            assigned_before
        );

        let same_actor_closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let assigned_before =
            scenario.org_event_count(org.id, same_actor_closed.id, "assignment.changed");
        scenario
            .reopen_human(
                org.id,
                same_actor_closed.id,
                "user:attendant",
                Some("msg-pub-3"),
                scenario.advance(),
                true,
            )
            .expect("reopens to the same actor");
        assert_eq!(
            scenario.org_event_count(org.id, same_actor_closed.id, "assignment.changed"),
            assigned_before
        );

        let human_closed = scenario.closed(&org, &agent, "whatsapp", None);
        let assigned_before =
            scenario.org_event_count(org.id, human_closed.id, "assignment.changed");
        scenario
            .reopen_human(
                org.id,
                human_closed.id,
                "user:colleague",
                Some("msg-pub-4"),
                scenario.advance(),
                true,
            )
            .expect("reopens assigning the sender");
        assert_eq!(
            scenario.org_event_count(org.id, human_closed.id, "assignment.changed"),
            assigned_before + 1
        );
    }

    #[test]
    fn publish_false_emits_no_org_events_but_still_audits_and_reopens() {
        let scenario = Scenario::new("no-publish");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");
        let assigned_before = scenario.org_event_count(org.id, closed.id, "assignment.changed");

        let outcome = scenario
            .reopen_customer(
                org.id,
                closed.id,
                Some("msg-quiet"),
                scenario.advance(),
                false,
            )
            .expect("reopens without publishing");

        assert!(matches!(outcome, ReopenOutcome::Reopened { .. }));
        let reopened = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(reopened.status, ConversationStatus::Open);
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "conversation.updated"),
            updated_before
        );
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "assignment.changed"),
            assigned_before
        );
        assert_eq!(scenario.audit_count(org.id, closed.id, "reopen"), 1);
    }

    #[test]
    fn injected_failure_on_case_opened_insert_rolls_back_everything() {
        let scenario = Scenario::new("rollback");
        let org = scenario.org("a");
        let agent = scenario.agent(&org, "a");
        let closed = scenario.closed(&org, &agent, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org.id, closed.id).expect("the case");
        let events_before = scenario
            .store()
            .cases()
            .events(org.id, case_before.id, None, 50)
            .expect("case events");
        let updated_before = scenario.org_event_count(org.id, closed.id, "conversation.updated");
        let assigned_before = scenario.org_event_count(org.id, closed.id, "assignment.changed");
        let audit_close_before = scenario.audit_count(org.id, closed.id, "close");

        scenario
            .store()
            .write(|conn| {
                conn.execute_batch(
                    "CREATE TRIGGER injected_failure BEFORE INSERT ON case_events
                     WHEN NEW.kind = 'case_opened'
                     BEGIN SELECT RAISE(ABORT, 'injected failure in the test'); END;",
                )?;
                Ok(())
            })
            .expect("creates the failure trigger");

        let error = scenario
            .reopen_customer(
                org.id,
                closed.id,
                Some("msg-rollback"),
                scenario.advance(),
                true,
            )
            .expect_err("the reopening fails in the middle");
        assert!(
            format!("{error}").contains("injected failure"),
            "the trigger error appears: {error}"
        );

        scenario
            .store()
            .write(|conn| {
                conn.execute_batch("DROP TRIGGER injected_failure;")?;
                Ok(())
            })
            .expect("removes the trigger");

        let after = scenario
            .store()
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(after.status, ConversationStatus::Closed);
        assert_eq!(after.version, closed.version);
        assert_eq!(after.updated_at, closed.updated_at);
        let assignment = scenario.assignment(org.id, closed.id);
        assert_eq!(assignment.assignee_id.as_deref(), Some("user:attendant"));
        let case_after = scenario
            .store()
            .cases()
            .get(org.id, case_before.id)
            .expect("reads the case");
        assert_eq!(case_after, case_before);
        assert_eq!(scenario.audit_count(org.id, closed.id, "reopen"), 0);
        assert_eq!(
            scenario.audit_count(org.id, closed.id, "close"),
            audit_close_before
        );
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "conversation.updated"),
            updated_before
        );
        assert_eq!(
            scenario.org_event_count(org.id, closed.id, "assignment.changed"),
            assigned_before
        );
        let events_after = scenario
            .store()
            .cases()
            .events(org.id, case_before.id, None, 50)
            .expect("case events");
        assert_eq!(events_after, events_before);
        assert!(
            events_after
                .iter()
                .all(|event| !event.payload_json.contains("\"reopened\":true"))
        );
    }

    #[test]
    fn reopen_is_scoped_to_the_org() {
        let scenario = Scenario::new("org-scope");
        let org_a = scenario.org("a");
        let org_b = scenario.org("b");
        let agent_a = scenario.agent(&org_a, "a");
        let closed = scenario.closed(&org_a, &agent_a, "whatsapp", Some("user:attendant"));
        let case_before = scenario.case_of(org_a.id, closed.id).expect("the case");

        let outcome = scenario
            .reopen_customer(
                org_b.id,
                closed.id,
                Some("msg-other-org"),
                scenario.advance(),
                true,
            )
            .expect("answers without reopening in the other org");
        assert_eq!(outcome, ReopenOutcome::NotReopened);

        let after = scenario
            .store()
            .conversations()
            .get(org_a.id, closed.id)
            .expect("reads the conversation");
        assert_eq!(after.status, ConversationStatus::Closed);
        assert_eq!(after.version, closed.version);
        assert_eq!(after.updated_at, closed.updated_at);
        let case_after = scenario
            .store()
            .cases()
            .get(org_a.id, case_before.id)
            .expect("reads the case");
        assert_eq!(case_after, case_before);
        assert_eq!(scenario.audit_count(org_a.id, closed.id, "reopen"), 0);
        assert_eq!(scenario.audit_count(org_b.id, closed.id, "reopen"), 0);

        let outcome = scenario
            .reopen_customer(
                org_a.id,
                closed.id,
                Some("msg-own-org"),
                scenario.advance(),
                true,
            )
            .expect("reopens in the owning org");
        assert!(matches!(outcome, ReopenOutcome::Reopened { .. }));
    }

    #[test]
    fn automatic_reopen_of_missing_conversation_answers_not_reopened() {
        let scenario = Scenario::new("missing");
        let org = scenario.org("a");
        let missing = ConversationId::generate();

        let outcome = scenario
            .reopen_customer(
                org.id,
                missing,
                Some("msg-missing"),
                scenario.advance(),
                true,
            )
            .expect("answers without reopening");
        assert_eq!(outcome, ReopenOutcome::NotReopened);

        let manual = scenario.reopen_manual(org.id, missing, "token", 1, scenario.advance(), true);
        assert!(matches!(
            manual,
            Err(StoreError::Domain(DomainError::NotFound { .. }))
        ));
    }
}
