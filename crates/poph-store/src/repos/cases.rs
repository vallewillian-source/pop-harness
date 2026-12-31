use poph_types::{
    ClosedBy, ConversationId, EventActor, ExecutionId, ExecutionStatus, OrgId, RecordEventId,
    RecordEventKind, RecordId, RecordStatus,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::metrics::ExecutionMetrics;
use crate::model::{Case, NewRecord, NewRecordEvent, Page, RecordEvent, RecordFilter};
use crate::repos::conversations::{
    ConversationVisibility, operator_visibility_sql, personal_visibility_sql,
};
use crate::repos::{column_id, column_u64, id_optional, require};

const COLUMNS: &str =
    "id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at,
    closed_at, closed_by, closed_reason, version";

const COLUMNS_EVENT: &str = "id, org_id, case_id, execution_id, seq, kind, actor_kind, actor_ref,
    payload_json, idempotency_key, created_at";

pub const REASON_ABANDONMENT_SERVICE: &str = "atendimento_encerrado";

pub struct Cases<'a>(pub(crate) &'a Store);

impl Cases<'_> {
    pub fn create(&self, org: OrgId, fresh: NewRecord) -> TransitionOutcome<Case> {
        let id = RecordId::generate();
        let now = self.0.now();
        let text_org = org.to_string();
        let text_id = id.to_string();
        let conversation = fresh
            .conversation_id
            .map(|conversation| conversation.to_string());
        let agent = fresh.agent_id.to_string();
        let channel = fresh.channel;
        let peer = fresh.external_peer;
        self.0.write(move |conn| {
            conn.execute(
                "INSERT INTO cases
                    (id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at,
                     closed_at, closed_by, closed_reason, version)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', ?7, NULL, NULL, NULL, 1)",
                params![text_id, text_org, conversation, agent, channel, peer, now],
            )
            .map_err(|error| StoreError::from_write("conversation", error))?;
            register_event_conn(
                conn,
                &text_org,
                &text_id,
                &NewRecordEvent {
                    execution_id: None,
                    kind: RecordEventKind::RecordOpened,
                    actor_kind: EventActor::System,
                    actor_ref: None,
                    payload_json: "{}".to_owned(),
                    idempotency_key: None,
                },
                now,
            )?;
            Ok(())
        })?;
        self.get(org, id)
    }

    pub fn get(&self, org: OrgId, id: RecordId) -> TransitionOutcome<Case> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM cases WHERE org_id = ?1 AND id = ?2"),
                params![text_org, text_id],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        require(found, "case", &id.to_string())
    }

    pub fn by_conversation(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> TransitionOutcome<Option<Case>> {
        let text_org = org.to_string();
        let text_conversation = conversation.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM cases WHERE org_id = ?1 AND conversation_id = ?2"),
                params![text_org, text_conversation],
                row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn list(
        &self,
        org: OrgId,
        filter: &RecordFilter,
        page: Page,
    ) -> TransitionOutcome<Vec<Case>> {
        self.list_visible(org, filter, page, None)
    }

    pub fn list_visible(
        &self,
        org: OrgId,
        filter: &RecordFilter,
        page: Page,
        visibility: Option<&ConversationVisibility>,
    ) -> TransitionOutcome<Vec<Case>> {
        let mut conditions = vec!["org_id = ?1".to_owned()];
        let mut values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(org.to_string())];
        if let Some(status) = filter.status {
            values.push(rusqlite::types::Value::Text(status.as_text().to_owned()));
            conditions.push(format!("status = ?{}", values.len()));
        }
        if let Some(agent) = filter.agent {
            values.push(rusqlite::types::Value::Text(agent.to_string()));
            conditions.push(format!("agent_id = ?{}", values.len()));
        }
        if let Some(channel) = &filter.channel {
            values.push(rusqlite::types::Value::Text(channel.clone()));
            conditions.push(format!("channel = ?{}", values.len()));
        }
        if let Some(since) = filter.since {
            values.push(rusqlite::types::Value::Integer(since));
            conditions.push(format!("opened_at >= ?{}", values.len()));
        }
        if let Some(after) = page.after {
            values.push(rusqlite::types::Value::Text(after.to_string()));
            conditions.push(format!("id > ?{}", values.len()));
        }
        if let Some(visible) = visibility {
            values.push(rusqlite::types::Value::Text(visible.actor_id.clone()));
            let actor = format!("?{}", values.len());
            let departments = if visible.departments.is_empty() {
                None
            } else {
                let mut marks = Vec::with_capacity(visible.departments.len());
                for department in &visible.departments {
                    values.push(rusqlite::types::Value::Text(department.to_string()));
                    marks.push(format!("?{}", values.len()));
                }
                Some(marks.join(", "))
            };
            let condition = operator_visibility_sql("c", &actor, departments.as_deref());
            conditions.push(format!(
                "NOT EXISTS (
                    SELECT 1 FROM conversations c
                     WHERE c.org_id = cases.org_id
                       AND c.id = cases.conversation_id
                       AND NOT {condition}
                 )"
            ));
        }
        values.push(rusqlite::types::Value::Integer(i64::from(page.limit)));
        let sql = format!(
            "SELECT {COLUMNS} FROM cases WHERE {} ORDER BY id LIMIT ?{}",
            conditions.join(" AND "),
            values.len()
        );
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), row)?;
            let mut cases = Vec::new();
            for row in rows {
                cases.push(row?);
            }
            Ok(cases)
        })
    }

    pub fn list_query_visible(
        &self,
        org: OrgId,
        filter: &RecordFilter,
        search: Option<&str>,
        limit: u32,
        visibility: Option<&ConversationVisibility>,
        person: Option<&str>,
    ) -> TransitionOutcome<(Vec<Case>, u64)> {
        let mut conditions = vec!["org_id = ?1".to_owned()];
        let mut values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(org.to_string())];
        if let Some(status) = filter.status {
            values.push(rusqlite::types::Value::Text(status.as_text().to_owned()));
            conditions.push(format!("status = ?{}", values.len()));
        }
        if let Some(agent) = filter.agent {
            values.push(rusqlite::types::Value::Text(agent.to_string()));
            conditions.push(format!("agent_id = ?{}", values.len()));
        }
        if let Some(channel) = &filter.channel {
            values.push(rusqlite::types::Value::Text(channel.clone()));
            conditions.push(format!("channel = ?{}", values.len()));
        }
        if let Some(since) = filter.since {
            values.push(rusqlite::types::Value::Integer(since));
            conditions.push(format!("opened_at >= ?{}", values.len()));
        }
        if let Some(text) = search.map(str::trim).filter(|text| !text.is_empty()) {
            values.push(rusqlite::types::Value::Text(text.to_lowercase()));
            conditions.push(format!(
                "instr(lower(COALESCE(external_peer, '')), ?{}) > 0",
                values.len()
            ));
        }
        let role = match visibility {
            Some(visible) => {
                values.push(rusqlite::types::Value::Text(visible.actor_id.clone()));
                let actor = format!("?{}", values.len());
                let departments = if visible.departments.is_empty() {
                    None
                } else {
                    let mut marks = Vec::with_capacity(visible.departments.len());
                    for department in &visible.departments {
                        values.push(rusqlite::types::Value::Text(department.to_string()));
                        marks.push(format!("?{}", values.len()));
                    }
                    Some(marks.join(", "))
                };
                operator_visibility_sql("c", &actor, departments.as_deref())
            }
            None => "1".to_owned(),
        };
        values.push(match person {
            Some(person) => rusqlite::types::Value::Text(person.to_owned()),
            None => rusqlite::types::Value::Null,
        });
        let person = format!("?{}", values.len());
        let visible = personal_visibility_sql("c", &person, &role);
        conditions.push(format!(
            "NOT EXISTS (
                SELECT 1 FROM conversations c
                 WHERE c.org_id = cases.org_id
                   AND c.id = cases.conversation_id
                   AND NOT {visible}
            )"
        ));
        let where_clause = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM cases WHERE {where_clause}");
        let list_limit = limit.clamp(1, 20);
        let list_sql = format!(
            "SELECT {COLUMNS} FROM cases WHERE {where_clause}
              ORDER BY opened_at DESC, id DESC LIMIT {list_limit}"
        );
        self.0.read(move |conn| {
            let total: i64 = conn
                .query_row(
                    &count_sql,
                    rusqlite::params_from_iter(values.iter()),
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let mut statement = conn.prepare(&list_sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), row)?;
            let mut cases = Vec::new();
            for case in rows {
                cases.push(case?);
            }
            Ok((cases, u64::try_from(total).unwrap_or(0)))
        })
    }

    pub fn list_query(
        &self,
        org: OrgId,
        filter: &RecordFilter,
        search: Option<&str>,
        limit: u32,
    ) -> TransitionOutcome<(Vec<Case>, u64)> {
        let mut conditions = vec!["org_id = ?1".to_owned()];
        let mut values: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(org.to_string())];
        if let Some(status) = filter.status {
            values.push(rusqlite::types::Value::Text(status.as_text().to_owned()));
            conditions.push(format!("status = ?{}", values.len()));
        }
        if let Some(agent) = filter.agent {
            values.push(rusqlite::types::Value::Text(agent.to_string()));
            conditions.push(format!("agent_id = ?{}", values.len()));
        }
        if let Some(channel) = &filter.channel {
            values.push(rusqlite::types::Value::Text(channel.clone()));
            conditions.push(format!("channel = ?{}", values.len()));
        }
        if let Some(since) = filter.since {
            values.push(rusqlite::types::Value::Integer(since));
            conditions.push(format!("opened_at >= ?{}", values.len()));
        }
        if let Some(text) = search.map(str::trim).filter(|text| !text.is_empty()) {
            values.push(rusqlite::types::Value::Text(text.to_lowercase()));
            conditions.push(format!(
                "instr(lower(COALESCE(external_peer, '')), ?{}) > 0",
                values.len()
            ));
        }
        let where_clause = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM cases WHERE {where_clause}");
        let list_limit = limit.clamp(1, 20);
        let list_sql = format!(
            "SELECT {COLUMNS} FROM cases WHERE {where_clause}
              ORDER BY opened_at DESC, id DESC LIMIT {list_limit}"
        );
        self.0.read(move |conn| {
            let total: i64 = conn
                .query_row(
                    &count_sql,
                    rusqlite::params_from_iter(values.iter()),
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            let mut statement = conn.prepare(&list_sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), row)?;
            let mut cases = Vec::new();
            for case in rows {
                cases.push(case?);
            }
            Ok((cases, u64::try_from(total).unwrap_or(0)))
        })
    }

    pub fn events(
        &self,
        org: OrgId,
        case: RecordId,
        after: Option<i64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<RecordEvent>> {
        self.get(org, case)?;
        let text_org = org.to_string();
        let text_case = case.to_string();
        let limit = i64::from(limit.clamp(1, 500));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS_EVENT} FROM case_events
                  WHERE org_id = ?1 AND case_id = ?2 AND (?3 IS NULL OR seq > ?3)
                  ORDER BY seq LIMIT ?4"
            ))?;
            let rows =
                statement.query_map(params![text_org, text_case, after, limit], event_row)?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row?);
            }
            Ok(events)
        })
    }

    pub fn events_of_execution(
        &self,
        org: OrgId,
        case: RecordId,
        execution: ExecutionId,
        after: Option<i64>,
        limit: u32,
    ) -> TransitionOutcome<Vec<RecordEvent>> {
        let text_org = org.to_string();
        let text_case = case.to_string();
        let text_execution = execution.to_string();
        let limit = i64::from(limit.clamp(1, 50));
        self.0.read(move |conn| {
            if let Some(after) = after {
                let known: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM case_events
                          WHERE org_id = ?1 AND case_id = ?2 AND execution_id = ?3 AND seq = ?4",
                        params![text_org, text_case, text_execution, after],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                if known.is_none() {
                    return Err(StoreError::Domain(poph_types::DomainError::Validation {
                        field: "event_cursor",
                        reason: "the cursor does not belong to this run".to_owned(),
                    }));
                }
            }
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_EVENT} FROM case_events
                      WHERE org_id = ?1 AND case_id = ?2 AND execution_id = ?3
                        AND (?4 IS NULL OR seq > ?4)
                      ORDER BY seq LIMIT ?5"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(
                    params![text_org, text_case, text_execution, after, limit],
                    event_row,
                )
                .map_err(StoreError::from)?;
            let mut events = Vec::new();
            for row in rows {
                events.push(row.map_err(StoreError::from)?);
            }
            Ok(events)
        })
    }

    pub fn effect_sequence(
        &self,
        org: OrgId,
        case: RecordId,
        execution: ExecutionId,
        key: &str,
    ) -> TransitionOutcome<i64> {
        let text_org = org.to_string();
        let text_case = case.to_string();
        let text_execution = execution.to_string();
        let key = key.to_owned();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT COALESCE(MIN(seq), 0) FROM case_events
                  WHERE org_id = ?1 AND case_id = ?2 AND execution_id = ?3
                    AND kind = 'effect_created'
                    AND CASE WHEN json_valid(payload_json)
                             THEN json_extract(payload_json, '$.key') END = ?4",
                params![text_org, text_case, text_execution, key],
                |row| row.get(0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn close_without_conversation(
        &self,
        org: OrgId,
        case: RecordId,
        expected: u64,
        reason: &str,
    ) -> TransitionOutcome<()> {
        let text_org = org.to_string();
        let text_case = case.to_string();
        let now = self.0.now();
        let reason = reason.to_owned();
        let metrics = self.0.execution_metrics();
        self.0.write(move |conn| {
            let row: Option<(String, Option<String>, i64)> = conn
                .query_row(
                    "SELECT status, conversation_id, version FROM cases
                      WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_case],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((status, conversation, version)) = row else {
                return Err(StoreError::Domain(poph_types::DomainError::NotFound {
                    entity: "case",
                    id: text_case.clone(),
                }));
            };
            if RecordStatus::from_text(&status).map_err(StoreError::from)? == RecordStatus::Closed {
                return Err(StoreError::Domain(poph_types::DomainError::RecordClosed {
                    id: text_case.clone(),
                }));
            }
            if conversation.is_some() {
                return Err(StoreError::Domain(poph_types::DomainError::Conflict {
                    entity: "case",
                    id: text_case.clone(),
                    reason: "the case has a linked conversation: close the interaction through the conversation"
                        .to_owned(),
                }));
            }
            let current = u64::try_from(version).unwrap_or(0);
            if current != expected {
                return Err(StoreError::Domain(
                    poph_types::DomainError::VersionConflict {
                        entity: "case",
                        id: text_case.clone(),
                        expected,
                        current,
                    },
                ));
            }
            close_case_by_id(
                conn,
                &text_org,
                &text_case,
                ClosedBy::Admin,
                &reason,
                now,
                metrics.as_ref(),
            )?;
            Ok(())
        })
    }

    pub fn register_event(
        &self,
        org: OrgId,
        case: RecordId,
        new: NewRecordEvent<'_>,
    ) -> TransitionOutcome<RecordEvent> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_case = case.to_string();
        let execution = new.execution_id;
        let kind = new.kind;
        let actor_kind = new.actor_kind;
        let actor_ref = new.actor_ref.map(str::to_owned);
        let payload_json = new.payload_json;
        let key = new.idempotency_key.map(str::to_owned);
        let id = self.0.write(move |conn| {
            let situation = case_situation(conn, &text_org, &text_case)?;
            if situation.is_none() {
                return Err(StoreError::Domain(poph_types::DomainError::NotFound {
                    entity: "case",
                    id: text_case.clone(),
                }));
            }
            if let Some(key) = key.as_deref()
                && let Some(event) = event_by_key(conn, &text_org, &text_case, key)?
            {
                return Ok(event.id.to_string());
            }
            if situation == Some(RecordStatus::Closed) {
                return Err(StoreError::Domain(poph_types::DomainError::RecordClosed {
                    id: text_case.clone(),
                }));
            }
            register_event_conn(
                conn,
                &text_org,
                &text_case,
                &NewRecordEvent {
                    execution_id: execution,
                    kind,
                    actor_kind,
                    actor_ref: actor_ref.as_deref(),
                    payload_json,
                    idempotency_key: key.as_deref(),
                },
                now,
            )
        })?;
        let text_org = org.to_string();
        let event_id: RecordEventId = id
            .parse()
            .map_err(|error: poph_types::DomainError| StoreError::Domain(error))?;
        self.0.read(move |conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS_EVENT} FROM case_events WHERE org_id = ?1 AND id = ?2"),
                params![text_org, event_id.to_string()],
                event_row,
            )
            .optional()
            .map_err(StoreError::from)?
            .ok_or_else(|| {
                StoreError::Internal(
                    "the event was written but did not come back on read".to_owned(),
                )
            })
        })
    }
}

fn case_situation(
    conn: &Connection,
    org: &str,
    case: &str,
) -> TransitionOutcome<Option<RecordStatus>> {
    let text: Option<String> = conn
        .query_row(
            "SELECT status FROM cases WHERE org_id = ?1 AND id = ?2",
            params![org, case],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    text.map(|text| RecordStatus::from_text(&text).map_err(StoreError::from))
        .transpose()
}

pub(crate) fn event_by_key(
    conn: &Connection,
    org: &str,
    case: &str,
    key: &str,
) -> TransitionOutcome<Option<RecordEvent>> {
    conn.query_row(
        &format!(
            "SELECT {COLUMNS_EVENT} FROM case_events
              WHERE org_id = ?1 AND case_id = ?2 AND idempotency_key = ?3"
        ),
        params![org, case, key],
        event_row,
    )
    .optional()
    .map_err(StoreError::from)
}

pub(crate) fn read_events_conn(
    conn: &Connection,
    org: &str,
    case: &str,
    after: i64,
) -> TransitionOutcome<Vec<RecordEvent>> {
    let mut statement = conn
        .prepare(&format!(
            "SELECT {COLUMNS_EVENT} FROM case_events
              WHERE org_id = ?1 AND case_id = ?2 AND seq > ?3
              ORDER BY seq"
        ))
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, case, after], event_row)
        .map_err(StoreError::from)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row.map_err(StoreError::from)?);
    }
    Ok(events)
}

pub(crate) fn last_seq(conn: &Connection, org: &str, case: &str) -> TransitionOutcome<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM case_events WHERE org_id = ?1 AND case_id = ?2",
        params![org, case],
        |row| row.get(0),
    )
    .map_err(StoreError::from)
}

pub(crate) fn create_case_for_conversation(
    conn: &Connection,
    org: &str,
    conversation: &str,
    agent_id: &str,
    channel: &str,
    peer: Option<&str>,
    now: i64,
) -> TransitionOutcome<String> {
    let case = RecordId::generate().to_string();
    conn.execute(
        "INSERT INTO cases
            (id, org_id, conversation_id, agent_id, channel, external_peer, status, opened_at,
             closed_at, closed_by, closed_reason, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'open', ?7, NULL, NULL, NULL, 1)",
        params![case, org, conversation, agent_id, channel, peer, now],
    )
    .map_err(|error| StoreError::from_write("conversation", error))?;
    register_event_conn(
        conn,
        org,
        &case,
        &NewRecordEvent {
            execution_id: None,
            kind: RecordEventKind::RecordOpened,
            actor_kind: EventActor::System,
            actor_ref: None,
            payload_json: "{}".to_owned(),
            idempotency_key: None,
        },
        now,
    )?;
    Ok(case)
}

pub(crate) fn close_case_for_conversation(
    conn: &Connection,
    org: &str,
    conversation: &str,
    by: ClosedBy,
    reason: &str,
    now: i64,
    metrics: Option<&ExecutionMetrics>,
) -> TransitionOutcome<bool> {
    let situation: Option<(String, String)> = conn
        .query_row(
            "SELECT id, status FROM cases WHERE org_id = ?1 AND conversation_id = ?2",
            params![org, conversation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let case = match situation {
        Some((id, status)) => {
            if RecordStatus::from_text(&status).map_err(StoreError::from)? == RecordStatus::Closed {
                return Ok(false);
            }
            id
        }
        None => {
            let without_case: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM adapter_conversations
                                     WHERE org_id = ?1 AND id = ?2 AND create_case = 0)",
                    params![org, conversation],
                    |row| row.get(0),
                )
                .map_err(StoreError::from)?;
            if without_case {
                return Ok(false);
            }
            let case = RecordId::generate().to_string();
            let inserted = conn
                .execute(
                    "INSERT INTO cases
                        (id, org_id, conversation_id, agent_id, channel, external_peer, status,
                         opened_at, closed_at, closed_by, closed_reason, version)
                     SELECT ?1, org_id, id, agent_id, channel, external_peer, 'closed', created_at,
                            ?3, ?4, ?5, 1
                       FROM conversations WHERE org_id = ?2 AND id = ?6",
                    params![case, org, now, by.as_text(), reason, conversation],
                )
                .map_err(|error| StoreError::from_write("conversation", error))?;
            if inserted == 0 {
                return Ok(false);
            }
            register_event_conn(conn, org, &case, &event_of_closing(by, reason), now)?;
            return Ok(true);
        }
    };

    close_case_by_id(conn, org, &case, by, reason, now, metrics)
}

pub(crate) fn reopen_case_for_conversation(
    conn: &Connection,
    org: &str,
    conversation: &str,
    trigger: &str,
    message_id: Option<&str>,
    now: i64,
) -> TransitionOutcome<bool> {
    let situation: Option<(String, String)> = conn
        .query_row(
            "SELECT id, status FROM cases WHERE org_id = ?1 AND conversation_id = ?2",
            params![org, conversation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((case, status)) = situation else {
        return Ok(false);
    };
    if RecordStatus::from_text(&status).map_err(StoreError::from)? != RecordStatus::Closed {
        return Ok(false);
    }
    let actor_kind = match trigger {
        "human" => EventActor::Attendant,
        "manual" => EventActor::Admin,
        _ => EventActor::System,
    };
    let payload = serde_json::json!({
        "reopened": true,
        "trigger": trigger,
        "message_id": message_id,
    })
    .to_string();
    register_event_conn(
        conn,
        org,
        &case,
        &NewRecordEvent {
            execution_id: None,
            kind: RecordEventKind::RecordOpened,
            actor_kind,
            actor_ref: None,
            payload_json: payload,
            idempotency_key: None,
        },
        now,
    )?;
    let changed = conn
        .execute(
            "UPDATE cases
                SET status = 'open', closed_at = NULL, closed_by = NULL, closed_reason = NULL,
                    version = version + 1
              WHERE org_id = ?1 AND id = ?2 AND status = 'closed'",
            params![org, case],
        )
        .map_err(|error| StoreError::from_write("conversation", error))?;
    Ok(changed > 0)
}

pub(crate) fn close_case_by_id(
    conn: &Connection,
    org: &str,
    case: &str,
    by: ClosedBy,
    reason: &str,
    now: i64,
    metrics: Option<&ExecutionMetrics>,
) -> TransitionOutcome<bool> {
    let situation: Option<String> = conn
        .query_row(
            "SELECT status FROM cases WHERE org_id = ?1 AND id = ?2",
            params![org, case],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some(situation) = situation else {
        return Err(StoreError::Domain(poph_types::DomainError::NotFound {
            entity: "case",
            id: case.to_owned(),
        }));
    };
    if RecordStatus::from_text(&situation).map_err(StoreError::from)? == RecordStatus::Closed {
        return Ok(false);
    }

    let active_list = executions_active(conn, org, case)?;
    let abandoned = ExecutionStatus::Abandoned.as_text();
    for execution in &active_list {
        conn.execute(
            "UPDATE flow_executions
                SET status = ?3, end_reason = ?4, completed_at = ?5, version = version + 1
              WHERE org_id = ?1 AND id = ?2",
            params![org, execution, abandoned, REASON_ABANDONMENT_SERVICE, now],
        )
        .map_err(StoreError::from)?;
        register_event_conn(
            conn,
            org,
            case,
            &NewRecordEvent {
                execution_id: execution.parse::<ExecutionId>().ok(),
                kind: RecordEventKind::ExecutionAbandoned,
                actor_kind: EventActor::System,
                actor_ref: None,
                payload_json: format!("{{\"motivo\":{}}}", json_string(REASON_ABANDONMENT_SERVICE)),
                idempotency_key: None,
            },
            now,
        )?;
    }
    if let Some(metrics) = metrics {
        metrics.outcome(ExecutionStatus::Abandoned, active_list.len() as u64);
    }

    register_event_conn(conn, org, case, &event_of_closing(by, reason), now)?;

    let changed = conn
        .execute(
            "UPDATE cases
                SET status = 'closed', closed_at = ?3, closed_by = ?4, closed_reason = ?5,
                    version = version + 1
              WHERE org_id = ?1 AND id = ?2 AND status = 'open'",
            params![org, case, now, by.as_text(), reason],
        )
        .map_err(|error| StoreError::from_write("closed_by", error))?;
    Ok(changed > 0)
}

fn event_of_closing(by: ClosedBy, reason: &str) -> NewRecordEvent<'static> {
    NewRecordEvent {
        execution_id: None,
        kind: RecordEventKind::RecordClosed,
        actor_kind: match by {
            ClosedBy::Admin => EventActor::Admin,
            ClosedBy::Agent => EventActor::Agent,
            ClosedBy::Attendant => EventActor::Attendant,
            ClosedBy::Customer | ClosedBy::Flow | ClosedBy::System | ClosedBy::Migration => {
                EventActor::System
            }
        },
        actor_ref: None,
        payload_json: format!("{{\"motivo\":{}}}", json_string(reason)),
        idempotency_key: None,
    }
}

fn executions_active(conn: &Connection, org: &str, case: &str) -> TransitionOutcome<Vec<String>> {
    let mut statement = conn
        .prepare(
            "SELECT id FROM flow_executions
              WHERE org_id = ?1 AND case_id = ?2 AND status = 'active'",
        )
        .map_err(StoreError::from)?;
    let rows = statement
        .query_map(params![org, case], |row| row.get::<_, String>(0))
        .map_err(StoreError::from)?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(row.map_err(StoreError::from)?);
    }
    Ok(ids)
}

fn json_string(text: &str) -> String {
    let mut output = String::with_capacity(text.len() + 2);
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            another => output.push(another),
        }
    }
    output.push('"');
    output
}

pub(crate) fn register_event_conn(
    conn: &Connection,
    org: &str,
    case: &str,
    new: &NewRecordEvent<'_>,
    now: i64,
) -> TransitionOutcome<String> {
    if let Some(execution) = new.execution_id {
        belongs_to_case(conn, org, case, &execution.to_string())?;
    }
    let id = RecordEventId::generate().to_string();
    conn.execute(
        "INSERT INTO case_events
            (id, org_id, case_id, execution_id, seq, kind, actor_kind, actor_ref, payload_json,
             idempotency_key, created_at)
         VALUES (?1, ?2, ?3, ?4,
                 (SELECT COALESCE(MAX(seq), 0) + 1 FROM case_events
                   WHERE org_id = ?2 AND case_id = ?3),
                 ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            id,
            org,
            case,
            new.execution_id.map(|execution| execution.to_string()),
            new.kind.as_text(),
            new.actor_kind.as_text(),
            new.actor_ref,
            new.payload_json,
            new.idempotency_key,
            now
        ],
    )
    .map_err(|error| StoreError::from_write("kind", error))?;
    Ok(id)
}

fn belongs_to_case(
    conn: &Connection,
    org: &str,
    case: &str,
    execution: &str,
) -> TransitionOutcome<()> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM flow_executions WHERE org_id = ?1 AND case_id = ?2 AND id = ?3",
            params![org, case, execution],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)?;
    match exists {
        Some(_) => Ok(()),
        None => Err(StoreError::Domain(poph_types::DomainError::NotFound {
            entity: "flow execution",
            id: execution.to_owned(),
        })),
    }
}

fn row(row: &Row<'_>) -> rusqlite::Result<Case> {
    Ok(Case {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        conversation_id: id_optional(row, 2)?,
        agent_id: column_id(row, 3)?,
        channel: row.get(4)?,
        external_peer: row.get(5)?,
        status: RecordStatus::from_text(&row.get::<_, String>(6)?)
            .map_err(|error| conversao(6, error))?,
        opened_at: row.get(7)?,
        closed_at: row.get(8)?,
        closed_by: match row.get::<_, Option<String>>(9)? {
            Some(text) => Some(ClosedBy::from_text(&text).map_err(|error| conversao(9, error))?),
            None => None,
        },
        closed_reason: row.get(10)?,
        version: column_u64(row, 11)?,
    })
}

fn event_row(row: &Row<'_>) -> rusqlite::Result<RecordEvent> {
    Ok(RecordEvent {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        case_id: column_id(row, 2)?,
        execution_id: id_optional(row, 3)?,
        seq: row.get(4)?,
        kind: RecordEventKind::from_text(&row.get::<_, String>(5)?)
            .map_err(|error| conversao(5, error))?,
        actor_kind: EventActor::from_text(&row.get::<_, String>(6)?)
            .map_err(|error| conversao(6, error))?,
        actor_ref: row.get(7)?,
        payload_json: row.get(8)?,
        idempotency_key: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn conversao(index: usize, error: poph_types::DomainError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(error))
}
