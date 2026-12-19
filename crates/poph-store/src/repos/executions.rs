use poph_types::{
    ActionActor, ClosedBy, DomainError, EffectId, EffectState, EventActor, ExecutionId,
    ExecutionStatus, FlowId, OrgId, RecordEventKind, RecordId, RecordStatus, RevisionId,
    StepStatus,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Map, Value as Json};

use super::cases::{
    close_case_by_id, event_by_key, last_seq, read_events_conn, register_event_conn,
};
use super::conversations::{ConversationVisibility, operator_visibility_sql};
use super::{column_id, column_u32, column_u64, conflict_or_missing};
use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    Execution, ExecutionStart, ExecutionState, ExecutionStep, FlowEffect, FlowRun, FlowTransition,
    NewRecordEvent, Page, RunFilter, StoredExecution, TransitionEffect, TransitionEvent,
    TransitionExtras,
};

const COLUMNS: &str = "id, org_id, case_id, flow_id, revision_id, status, current_node, data_json,
    result, end_reason, started_at, completed_at, version";

const COLUMNS_STEP: &str = "id, org_id, execution_id, node_id, [order], status, data_json,
    actors_that_acted_json, entered_at, finished_at";

const COLUMNS_RUN: &str = "e.id, e.org_id, e.case_id, e.flow_id, e.revision_id, e.status,
    e.current_node, e.data_json, e.result, e.end_reason, e.started_at, e.completed_at, e.version";

pub(crate) const COLUMNS_EFFECT: &str =
    "id, org_id, case_id, execution_id, key, kind, payload_json, state,
    attempts, last_error, next_attempt_at, sent_at, created_at";

pub const LIMIT_EXECUTIONS: u32 = 50;

pub struct Executions<'a>(pub(crate) &'a Store);

impl Executions<'_> {
    pub fn start_execution(
        &self,
        org: OrgId,
        beginning: ExecutionStart<'_>,
    ) -> TransitionOutcome<StoredExecution> {
        let now = self.0.now();
        let text_org = org.to_string();
        let text_case = beginning.case.to_string();
        let text_flow = beginning.flow.to_string();
        let text_revision = beginning.revision.to_string();
        let actor = beginning.actor;
        let actor_ref = beginning.actor_ref.map(str::to_owned);
        let decision = beginning
            .jev_decision
            .as_ref()
            .map(|decision| (decision.choice.to_owned(), decision.confidence));
        let state_initial = beginning.initial_state;
        let effects_entry = beginning.inbound_effects;
        let start_key = match beginning.idempotency_key.map(str::trim) {
            None => None,
            Some("") => {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "idempotency_key",
                    reason: "the opening needs a key: repeating the same one must return the \
                             same execution"
                        .to_owned(),
                }));
            }
            Some(key) => Some(format!("inicio:{key}")),
        };

        let stored = self.0.write(move |conn| {
            if let Some(marker) = start_key.as_deref()
                && let Some(event) = event_by_key(conn, &text_org, &text_case, marker)?
            {
                let Some(execution_id) = event.execution_id else {
                    return Err(StoreError::Internal(
                        "the marked opening has no execution linked".to_owned(),
                    ));
                };
                let execution = read_execution(conn, &text_org, &execution_id.to_string())?
                    .ok_or_else(|| {
                        StoreError::Internal(
                            "the execution of the marked opening disappeared".to_owned(),
                        )
                    })?;
                if execution.flow_id.to_string() != text_flow {
                    return Err(StoreError::Domain(DomainError::Conflict {
                        entity: "flow execution",
                        id: execution.id.to_string(),
                        reason: "this idempotency key already opened another flow in this case"
                            .to_owned(),
                    }));
                }
                return Ok(StoredExecution {
                    execution,
                    events: Vec::new(),
                    effects: Vec::new(),
                    closed_service: false,
                    repeated: true,
                });
            }

            let case_row: Option<(String, String)> = conn
                .query_row(
                    "SELECT status, agent_id FROM cases WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_case],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((situation_case, agent_id)) = case_row else {
                return Err(not_found("case", &text_case));
            };
            if RecordStatus::from_text(&situation_case).map_err(StoreError::from)?
                == RecordStatus::Closed
            {
                return Err(StoreError::Domain(DomainError::RecordClosed {
                    id: text_case.clone(),
                }));
            }

            let flow_row: Option<(String, String)> = conn
                .query_row(
                    "SELECT status, slug FROM flows WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_flow],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((situation_flow, slug)) = flow_row else {
                return Err(not_found("flow", &text_flow));
            };
            if situation_flow != "active" {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "flow",
                    id: text_flow.clone(),
                    reason: "the flow is inactive: it does not start a new execution".to_owned(),
                }));
            }

            let released: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM agent_flows
                      WHERE org_id = ?1 AND agent_id = ?2 AND flow_id = ?3",
                    params![text_org, agent_id, text_flow],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if released.is_none() {
                return Err(StoreError::Domain(DomainError::FlowNotAllowed {
                    flow_id: text_flow.clone(),
                    agent_id,
                }));
            }

            let active: Option<String> = conn
                .query_row(
                    "SELECT id FROM flow_executions
                      WHERE org_id = ?1 AND case_id = ?2 AND status = 'active'",
                    params![text_org, text_case],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if let Some(active) = active {
                return Err(StoreError::Domain(DomainError::ExecutionAlreadyActive {
                    case_id: text_case.clone(),
                    execution_id: active,
                }));
            }

            let revision_from_flow: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM flow_revisions WHERE org_id = ?1 AND id = ?2 AND flow_id = ?3",
                    params![text_org, text_revision, text_flow],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if revision_from_flow.is_none() {
                return Err(not_found("flow revision", &text_revision));
            }

            if state_initial.status != ExecutionStatus::Active {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "initial_state",
                    reason: "an execution is born `active`; opening state refused".to_owned(),
                }));
            }

            let execution = ExecutionId::generate().to_string();
            conn.execute(
                "INSERT INTO flow_executions
                    (id, org_id, case_id, flow_id, revision_id, status, current_node, data_json,
                     result, end_reason, started_at, completed_at, version)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6, ?7, NULL, NULL, ?8, NULL, 1)",
                params![
                    execution,
                    text_org,
                    text_case,
                    text_flow,
                    text_revision,
                    state_initial.current_node,
                    state_initial.data_json,
                    now
                ],
            )
            .map_err(|error| StoreError::from_write("flow_executions", error))?;

            conn.execute(
                "INSERT INTO flow_execution_steps
                    (id, org_id, execution_id, node_id, [order], status, data_json,
                     actors_that_acted_json, entered_at, finished_at)
                 VALUES (?1, ?2, ?3, ?4, 1, 'pending', ?5, '[]', ?6, NULL)",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    text_org,
                    execution,
                    state_initial.current_node,
                    data_of_step(&state_initial.data_json, &state_initial.current_node),
                    now
                ],
            )
            .map_err(|error| StoreError::from_write("flow_execution_steps", error))?;

            let mut detail = Map::new();
            detail.insert("flow".to_owned(), Json::String(slug));
            detail.insert(
                "step".to_owned(),
                Json::String(state_initial.current_node.clone()),
            );
            detail.insert("actor".to_owned(), Json::String(actor.as_text().to_owned()));
            if let Some((choice, confidence)) = decision {
                let mut jev = Map::new();
                jev.insert("choice".to_owned(), Json::String(choice));
                if let Some(confidence) = confidence {
                    jev.insert(
                        "confidence".to_owned(),
                        serde_json::Number::from_f64(confidence)
                            .map(Json::Number)
                            .unwrap_or(Json::Null),
                    );
                }
                detail.insert("jev".to_owned(), Json::Object(jev));
            }

            let seq_before = last_seq(conn, &text_org, &text_case)?;
            let execution_id: ExecutionId = execution
                .parse()
                .map_err(|error: DomainError| StoreError::Domain(error))?;
            register_event_conn(
                conn,
                &text_org,
                &text_case,
                &NewRecordEvent {
                    execution_id: Some(execution_id),
                    kind: RecordEventKind::FlowStarted,
                    actor_kind: actor,
                    actor_ref: actor_ref.as_deref(),
                    payload_json: Json::Object(detail).to_string(),
                    idempotency_key: start_key.as_deref(),
                },
                now,
            )?;
            let events = read_events_conn(conn, &text_org, &text_case, seq_before)?;

            let effects =
                write_effects(conn, &text_org, &text_case, &execution, &effects_entry, now)?;
            for effect in &effects {
                let creation_key = format!("effect_created:{execution}:{}", effect.key);
                let node = effect
                    .key
                    .rsplit_once('/')
                    .map_or(effect.key.as_str(), |(node, _)| node);
                register_event_conn(
                    conn,
                    &text_org,
                    &text_case,
                    &NewRecordEvent {
                        execution_id: Some(execution_id),
                        kind: RecordEventKind::EffectCreated,
                        actor_kind: EventActor::System,
                        actor_ref: actor_ref.as_deref(),
                        payload_json: serde_json::json!({
                            "key": effect.key,
                            "kind": effect.kind,
                            "node": node,
                        })
                        .to_string(),
                        idempotency_key: Some(&creation_key),
                    },
                    now,
                )?;
            }

            let stored = read_execution(conn, &text_org, &execution)?.ok_or_else(|| {
                StoreError::Internal("the execution was written and did not come back".to_owned())
            })?;
            Ok(StoredExecution {
                execution: stored,
                events,
                effects,
                closed_service: false,
                repeated: false,
            })
        })?;
        if !stored.repeated {
            self.0.count_opened_execution();
        }
        Ok(stored)
    }

    pub fn transition_already_applied(
        &self,
        org: OrgId,
        execution: ExecutionId,
        idempotency_key: &str,
    ) -> TransitionOutcome<bool> {
        let key = idempotency_key.trim();
        if key.is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "idempotency_key",
                reason: "provide the idempotency key of the operation".to_owned(),
            }));
        }
        let marker = event_key(&execution.to_string(), key, 0);
        let text_org = org.to_string();
        self.0.read(move |conn| {
            let finding: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM case_events WHERE org_id = ?1 AND idempotency_key = ?2",
                    params![text_org, marker],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            Ok(finding.is_some())
        })
    }

    pub fn opening_already_done(
        &self,
        org: OrgId,
        case: RecordId,
        flow: FlowId,
        idempotency_key: &str,
    ) -> TransitionOutcome<Option<Execution>> {
        let key = idempotency_key.trim();
        if key.is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "idempotency_key",
                reason: "the opening needs a key".to_owned(),
            }));
        }
        let marker = format!("inicio:{key}");
        let text_org = org.to_string();
        let text_case = case.to_string();
        let text_flow = flow.to_string();
        self.0.read(move |conn| {
            let Some(event) = event_by_key(conn, &text_org, &text_case, &marker)? else {
                return Ok(None);
            };
            let Some(execution_id) = event.execution_id else {
                return Err(StoreError::Internal(
                    "the marked opening has no execution linked".to_owned(),
                ));
            };
            let execution = read_execution(conn, &text_org, &execution_id.to_string())?
                .ok_or_else(|| {
                    StoreError::Internal(
                        "the execution of the marked opening disappeared".to_owned(),
                    )
                })?;
            if execution.flow_id.to_string() != text_flow {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "flow execution",
                    id: execution.id.to_string(),
                    reason: "this idempotency key already opened another flow in this case"
                        .to_owned(),
                }));
            }
            Ok(Some(execution))
        })
    }

    pub fn apply_transition(
        &self,
        org: OrgId,
        execution: ExecutionId,
        expected: u64,
        transition: &FlowTransition,
        idempotency_key: &str,
        extras: TransitionExtras<'_>,
    ) -> TransitionOutcome<StoredExecution> {
        let key = idempotency_key.trim();
        if key.is_empty() {
            return Err(StoreError::Domain(DomainError::Validation {
                field: "idempotency_key",
                reason: "the transition needs a key: repeating the same one must return the same \
                         outcome, not record something else"
                    .to_owned(),
            }));
        }
        let now = self.0.now();
        let text_org = org.to_string();
        let text_execution = execution.to_string();
        let error_of_rule = transition.rule_error;
        let transition = transition.clone();
        let metrics = self.0.execution_metrics();
        let key = key.to_owned();
        let actor_ref = extras.actor_ref.map(str::to_owned);
        let closed_by = extras.closed_by.unwrap_or(ClosedBy::Flow);
        let request_reason = extras.close_reason.map(str::to_owned);
        let expected_i64 = i64::try_from(expected).unwrap_or(i64::MAX);

        let stored = self.0.write(move |conn| {
            let Some(current) = read_execution(conn, &text_org, &text_execution)? else {
                return Err(not_found("flow execution", &text_execution));
            };
            let text_case = current.case_id.to_string();
            let new = &transition.new_state;

            if transition.repeated {
                return Ok(StoredExecution {
                    execution: current,
                    events: Vec::new(),
                    effects: Vec::new(),
                    closed_service: false,
                    repeated: true,
                });
            }
            let marker = event_key(&text_execution, &key, 0);
            let applied: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM case_events
                      WHERE org_id = ?1 AND case_id = ?2 AND idempotency_key = ?3",
                    params![text_org, text_case, marker],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if applied.is_some() {
                return Ok(StoredExecution {
                    execution: current,
                    events: Vec::new(),
                    effects: Vec::new(),
                    closed_service: false,
                    repeated: true,
                });
            }

            if current.version != expected {
                return Err(StoreError::Domain(DomainError::VersionConflict {
                    entity: "flow execution",
                    id: text_execution.clone(),
                    expected,
                    current: current.version,
                }));
            }

            if current.status != ExecutionStatus::Active {
                return Err(StoreError::Domain(DomainError::Conflict {
                    entity: "flow execution",
                    id: text_execution.clone(),
                    reason: format!(
                        "the execution is {} and does not accept a transition",
                        current.status
                    ),
                }));
            }

            let case_row: Option<(String, Option<String>)> = conn
                .query_row(
                    "SELECT status, conversation_id FROM cases WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_case],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((situation_case, conversation)) = case_row else {
                return Err(not_found("case", &text_case));
            };
            if RecordStatus::from_text(&situation_case).map_err(StoreError::from)?
                == RecordStatus::Closed
            {
                return Err(StoreError::Domain(DomainError::RecordClosed {
                    id: text_case.clone(),
                }));
            }

            if transition.closes_service && new.status != ExecutionStatus::Completed {
                return Err(StoreError::Domain(DomainError::Validation {
                    field: "closes_case",
                    reason: "only an execution completed at an end may close the case".to_owned(),
                }));
            }

            let finalised = match new.status {
                ExecutionStatus::Active => None,
                _ => Some(now),
            };
            let changed = conn
                .execute(
                    "UPDATE flow_executions
                        SET status = ?3, current_node = ?4, data_json = ?5, result = ?6,
                            end_reason = ?7, completed_at = ?8, version = version + 1
                      WHERE org_id = ?1 AND id = ?2 AND version = ?9",
                    params![
                        text_org,
                        text_execution,
                        new.status.as_text(),
                        new.current_node,
                        new.data_json,
                        new.result,
                        new.reason,
                        finalised,
                        expected_i64
                    ],
                )
                .map_err(StoreError::from)?;
            if changed == 0 {
                return Err(conflict_or_missing(
                    conn,
                    "flow_executions",
                    "flow execution",
                    &text_execution,
                    &text_org,
                    expected,
                ));
            }

            write_steps(
                conn,
                &text_org,
                &text_execution,
                new,
                &transition.events,
                now,
            )?;

            let seq_before = last_seq(conn, &text_org, &text_case)?;
            for (index, event) in transition.events.iter().enumerate() {
                register_event_conn(
                    conn,
                    &text_org,
                    &text_case,
                    &NewRecordEvent {
                        execution_id: Some(execution),
                        kind: event.kind,
                        actor_kind: event.actor_kind,
                        actor_ref: actor_ref.as_deref(),
                        payload_json: event.payload_json.clone(),
                        idempotency_key: Some(&event_key(&text_execution, &key, index)),
                    },
                    now,
                )?;
            }
            let events = read_events_conn(conn, &text_org, &text_case, seq_before)?;

            let effects = write_effects(
                conn,
                &text_org,
                &text_case,
                &text_execution,
                &transition.effects,
                now,
            )?;

            let mut closed = false;
            if transition.closes_service {
                if let Some(conversation) = conversation {
                    conn.execute(
                        "UPDATE conversations
                            SET status = 'closed', version = version + 1, updated_at = ?3
                          WHERE org_id = ?1 AND id = ?2 AND status <> 'closed'",
                        params![text_org, conversation, now],
                    )
                    .map_err(|error| StoreError::from_write("conversation", error))?;
                }
                let reason = request_reason
                    .or_else(|| new.result.clone())
                    .unwrap_or_else(|| "end of the flow".to_owned());
                closed = close_case_by_id(
                    conn,
                    &text_org,
                    &text_case,
                    closed_by,
                    &reason,
                    now,
                    metrics.as_ref(),
                )?;
            }

            let stored = read_execution(conn, &text_org, &text_execution)?.ok_or_else(|| {
                StoreError::Internal("the execution was written and did not come back".to_owned())
            })?;
            Ok(StoredExecution {
                execution: stored,
                events,
                effects,
                closed_service: closed,
                repeated: false,
            })
        })?;
        if !stored.repeated {
            self.0.count_execution_outcome(stored.execution.status);
            if error_of_rule && stored.execution.status == ExecutionStatus::Failed {
                self.0.count_rule_error();
            }
        }
        Ok(stored)
    }

    pub fn get(&self, org: OrgId, id: ExecutionId) -> TransitionOutcome<Execution> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        let found = self
            .0
            .read(move |conn| read_execution(conn, &text_org, &text_id))?;
        match found {
            Some(execution) => Ok(execution),
            None => Err(not_found("flow execution", &id.to_string())),
        }
    }

    pub fn active_of_case(
        &self,
        org: OrgId,
        case: RecordId,
    ) -> TransitionOutcome<Option<Execution>> {
        let text_org = org.to_string();
        let text_case = case.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM flow_executions
                      WHERE org_id = ?1 AND case_id = ?2 AND status = 'active'"
                ),
                params![text_org, text_case],
                execution_row,
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn from_case(
        &self,
        org: OrgId,
        case: RecordId,
        limit: u32,
    ) -> TransitionOutcome<Vec<Execution>> {
        let text_org = org.to_string();
        let text_case = case.to_string();
        let limit = i64::from(limit.clamp(1, 500));
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS} FROM flow_executions
                      WHERE org_id = ?1 AND case_id = ?2
                      ORDER BY started_at, id LIMIT ?3"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_case, limit], execution_row)
                .map_err(StoreError::from)?;
            let mut executions = Vec::new();
            for row in rows {
                executions.push(row.map_err(StoreError::from)?);
            }
            Ok(executions)
        })
    }

    pub fn active_by_revision(
        &self,
        org: OrgId,
        flow: FlowId,
    ) -> TransitionOutcome<Vec<(RevisionId, u64)>> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(
                    "SELECT revision_id, COUNT(*) FROM flow_executions
                      WHERE org_id = ?1 AND flow_id = ?2 AND status = 'active'
                      GROUP BY revision_id ORDER BY revision_id",
                )
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_flow], |row| {
                    Ok((column_id::<RevisionId>(row, 0)?, column_u64(row, 1)?))
                })
                .map_err(StoreError::from)?;
            let mut counts = Vec::new();
            for row in rows {
                counts.push(row.map_err(StoreError::from)?);
            }
            Ok(counts)
        })
    }

    pub fn get_in_flow(
        &self,
        org: OrgId,
        flow: FlowId,
        id: ExecutionId,
    ) -> TransitionOutcome<Execution> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        let text_id = id.to_string();
        let found = self.0.read(move |conn| {
            conn.query_row(
                &format!(
                    "SELECT {COLUMNS} FROM flow_executions
                      WHERE org_id = ?1 AND flow_id = ?2 AND id = ?3"
                ),
                params![text_org, text_flow, text_id],
                execution_row,
            )
            .optional()
            .map_err(StoreError::from)
        })?;
        match found {
            Some(execution) => Ok(execution),
            None => Err(not_found("flow execution", &id.to_string())),
        }
    }

    pub fn list_by_flow(
        &self,
        org: OrgId,
        flow: FlowId,
        filter: &RunFilter,
        page: Page,
    ) -> TransitionOutcome<Vec<FlowRun>> {
        self.list_by_flow_visible(org, flow, filter, page, None)
    }

    pub fn list_by_flow_visible(
        &self,
        org: OrgId,
        flow: FlowId,
        filter: &RunFilter,
        page: Page,
        visibility: Option<&ConversationVisibility>,
    ) -> TransitionOutcome<Vec<FlowRun>> {
        let text_org = org.to_string();
        let text_flow = flow.to_string();
        let situation = filter.status.map(|status| status.as_text().to_owned());
        let revision = filter.revision.map(|revision| revision.to_string());
        let cursor = page.after.map(|after| after.to_string());
        let limit = i64::from(page.limit.clamp(1, 50));
        let visibility = visibility.cloned();
        self.0.read(move |conn| {
            let exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM flows WHERE org_id = ?1 AND id = ?2",
                    params![text_org, text_flow],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StoreError::from)?;
            if exists.is_none() {
                return Err(not_found("flow", &text_flow));
            }
            let mut cursor_started: Option<i64> = None;
            let mut cursor_id: Option<String> = None;
            if let Some(after) = cursor.as_deref() {
                let mut cursor_values: Vec<rusqlite::types::Value> = vec![
                    rusqlite::types::Value::Text(text_org.clone()),
                    rusqlite::types::Value::Text(text_flow.clone()),
                    rusqlite::types::Value::Text(after.to_owned()),
                ];
                let visible_cursor = match visibility.as_ref() {
                    Some(visible) => {
                        cursor_values.push(rusqlite::types::Value::Text(visible.actor_id.clone()));
                        let actor = format!("?{}", cursor_values.len());
                        let departments = if visible.departments.is_empty() {
                            None
                        } else {
                            let mut marks = Vec::with_capacity(visible.departments.len());
                            for department in &visible.departments {
                                cursor_values
                                    .push(rusqlite::types::Value::Text(department.to_string()));
                                marks.push(format!("?{}", cursor_values.len()));
                            }
                            Some(marks.join(", "))
                        };
                        let condition =
                            operator_visibility_sql("c", &actor, departments.as_deref());
                        format!(
                            " AND NOT EXISTS (
                                SELECT 1 FROM cases k
                                JOIN conversations c
                                  ON c.org_id = k.org_id AND c.id = k.conversation_id
                                WHERE k.org_id = e.org_id AND k.id = e.case_id
                                  AND NOT {condition}
                              )"
                        )
                    }
                    None => String::new(),
                };
                let found: Option<(i64, String)> = conn
                    .query_row(
                        &format!(
                            "SELECT e.started_at, e.id FROM flow_executions e
                              WHERE e.org_id = ?1 AND e.flow_id = ?2 AND e.id = ?3{visible_cursor}"
                        ),
                        rusqlite::params_from_iter(cursor_values.iter()),
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let Some((started_at, id)) = found else {
                    return Err(StoreError::Domain(DomainError::Validation {
                        field: "cursor",
                        reason: "the cursor does not belong to this flow".to_owned(),
                    }));
                };
                cursor_started = Some(started_at);
                cursor_id = Some(id);
            }
            let mut query_values: Vec<rusqlite::types::Value> = vec![
                rusqlite::types::Value::Text(text_org),
                rusqlite::types::Value::Text(text_flow),
                situation
                    .map(rusqlite::types::Value::Text)
                    .unwrap_or(rusqlite::types::Value::Null),
                revision
                    .map(rusqlite::types::Value::Text)
                    .unwrap_or(rusqlite::types::Value::Null),
                cursor_started
                    .map(rusqlite::types::Value::Integer)
                    .unwrap_or(rusqlite::types::Value::Null),
                cursor_id
                    .map(rusqlite::types::Value::Text)
                    .unwrap_or(rusqlite::types::Value::Null),
                rusqlite::types::Value::Integer(limit),
            ];
            let visible_clause = match visibility.as_ref() {
                Some(visible) => {
                    query_values.push(rusqlite::types::Value::Text(visible.actor_id.clone()));
                    let actor = format!("?{}", query_values.len());
                    let departments = if visible.departments.is_empty() {
                        None
                    } else {
                        let mut marks = Vec::with_capacity(visible.departments.len());
                        for department in &visible.departments {
                            query_values.push(rusqlite::types::Value::Text(department.to_string()));
                            marks.push(format!("?{}", query_values.len()));
                        }
                        Some(marks.join(", "))
                    };
                    let condition = operator_visibility_sql("c", &actor, departments.as_deref());
                    format!(
                        " AND NOT EXISTS (
                            SELECT 1 FROM cases k
                            JOIN conversations c
                              ON c.org_id = k.org_id AND c.id = k.conversation_id
                            WHERE k.org_id = e.org_id AND k.id = e.case_id
                              AND NOT {condition}
                          )"
                    )
                }
                None => String::new(),
            };
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_RUN}, r.number, r.definition_json
                       FROM flow_executions e
                       JOIN flow_revisions r
                         ON r.org_id = e.org_id
                        AND r.id = e.revision_id
                        AND r.flow_id = e.flow_id
                      WHERE e.org_id = ?1 AND e.flow_id = ?2
                        AND (?3 IS NULL OR e.status = ?3)
                        AND (?4 IS NULL OR e.revision_id = ?4)
                        AND (?5 IS NULL OR e.started_at < ?5
                             OR (e.started_at = ?5 AND e.id < ?6)){visible_clause}
                      ORDER BY e.started_at DESC, e.id DESC
                      LIMIT ?7"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(query_values.iter()), |row| {
                    let execution = execution_row(row)?;
                    let number: i64 = row.get(13)?;
                    Ok(FlowRun {
                        execution,
                        revision_number: u64::try_from(number).unwrap_or(0),
                        definition_json: row.get(14)?,
                    })
                })
                .map_err(StoreError::from)?;
            let mut runs = Vec::new();
            for row in rows {
                runs.push(row.map_err(StoreError::from)?);
            }
            Ok(runs)
        })
    }

    pub fn stages(
        &self,
        org: OrgId,
        execution: ExecutionId,
    ) -> TransitionOutcome<Vec<ExecutionStep>> {
        self.get(org, execution)?;
        let text_org = org.to_string();
        let text_execution = execution.to_string();
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_STEP} FROM flow_execution_steps
                      WHERE org_id = ?1 AND execution_id = ?2 ORDER BY [order]"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_execution], step_row)
                .map_err(StoreError::from)?;
            let mut stages = Vec::new();
            for row in rows {
                stages.push(row.map_err(StoreError::from)?);
            }
            Ok(stages)
        })
    }

    pub fn effects(
        &self,
        org: OrgId,
        execution: ExecutionId,
    ) -> TransitionOutcome<Vec<FlowEffect>> {
        self.get(org, execution)?;
        let text_org = org.to_string();
        let text_execution = execution.to_string();
        self.0.read(move |conn| {
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_EFFECT} FROM flow_effects
                      WHERE org_id = ?1 AND execution_id = ?2 ORDER BY created_at, id"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(params![text_org, text_execution], effect_row)
                .map_err(StoreError::from)?;
            let mut effects = Vec::new();
            for row in rows {
                effects.push(row.map_err(StoreError::from)?);
            }
            Ok(effects)
        })
    }

    pub fn effects_page(
        &self,
        org: OrgId,
        case: RecordId,
        execution: ExecutionId,
        after: Option<EffectId>,
        limit: u32,
    ) -> TransitionOutcome<Vec<FlowEffect>> {
        let run = self.get(org, execution)?;
        if run.case_id != case {
            return Err(not_found("flow execution", &execution.to_string()));
        }
        let text_org = org.to_string();
        let text_case = case.to_string();
        let text_execution = execution.to_string();
        let after_text = after.map(|id| id.to_string());
        let limit = i64::from(limit.clamp(1, 50));
        self.0.read(move |conn| {
            let mut cursor_created: Option<i64> = None;
            let mut cursor_id: Option<String> = None;
            if let Some(after) = after_text.as_deref() {
                let found: Option<(i64, String)> = conn
                    .query_row(
                        "SELECT created_at, id FROM flow_effects
                          WHERE org_id = ?1 AND case_id = ?2 AND execution_id = ?3 AND id = ?4",
                        params![text_org, text_case, text_execution, after],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let Some((created, id)) = found else {
                    return Err(StoreError::Domain(DomainError::Validation {
                        field: "effect_cursor",
                        reason: "the cursor does not belong to this run".to_owned(),
                    }));
                };
                cursor_created = Some(created);
                cursor_id = Some(id);
            }
            let mut statement = conn
                .prepare(&format!(
                    "SELECT {COLUMNS_EFFECT} FROM flow_effects
                      WHERE org_id = ?1 AND case_id = ?2 AND execution_id = ?3
                        AND (?4 IS NULL OR created_at > ?4
                             OR (created_at = ?4 AND id > ?5))
                      ORDER BY created_at, id LIMIT ?6"
                ))
                .map_err(StoreError::from)?;
            let rows = statement
                .query_map(
                    params![
                        text_org,
                        text_case,
                        text_execution,
                        cursor_created,
                        cursor_id,
                        limit
                    ],
                    effect_row,
                )
                .map_err(StoreError::from)?;
            let mut effects = Vec::new();
            for row in rows {
                effects.push(row.map_err(StoreError::from)?);
            }
            Ok(effects)
        })
    }
}

fn event_key(execution: &str, key: &str, index: usize) -> String {
    format!("flow:{execution}:{key}#{index}")
}

fn not_found(entity: &'static str, id: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity,
        id: id.to_owned(),
    })
}

fn write_steps(
    conn: &Connection,
    org: &str,
    execution: &str,
    new: &ExecutionState,
    events: &[TransitionEvent],
    now: i64,
) -> TransitionOutcome<()> {
    for event in events {
        match event.kind {
            RecordEventKind::StepCompleted => {
                let Some(step) = step_from_payload(&event.payload_json) else {
                    continue;
                };
                let actors_json: Option<String> = conn
                    .query_row(
                        "SELECT actors_that_acted_json FROM flow_execution_steps
                      WHERE org_id = ?1 AND execution_id = ?2 AND node_id = ?3
                        AND status <> 'completed' ORDER BY [order] DESC LIMIT 1",
                        params![org, execution, step],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(StoreError::from)?;
                let mut actors: Vec<String> = actors_json
                    .as_deref()
                    .and_then(|json| serde_json::from_str(json).ok())
                    .unwrap_or_default();
                if let Some(action) = events.iter().find(|action| {
                    action.kind == RecordEventKind::ActionExecuted
                        && step_from_payload(&action.payload_json).as_deref() == Some(&step)
                }) {
                    let actor = action.actor_kind.as_text();
                    if (actor == "agent" || actor == "attendant")
                        && !actors.iter().any(|a| a == actor)
                    {
                        actors.push(actor.to_owned());
                        actors.sort();
                    }
                }
                let actors = serde_json::to_string(&actors).unwrap_or_else(|_| "[]".to_owned());
                conn.execute(
                    "UPDATE flow_execution_steps
                        SET status = 'completed', finished_at = ?4, data_json = ?5, actors_that_acted_json = ?6
                      WHERE org_id = ?1 AND execution_id = ?2 AND node_id = ?3
                        AND status <> 'completed'
                        AND [order] = (SELECT MAX([order]) FROM flow_execution_steps
                                      WHERE org_id = ?1 AND execution_id = ?2 AND node_id = ?3)",
                    params![org, execution, step, now, data_of_step(&new.data_json, &step), actors],
                )
                .map_err(StoreError::from)?;
            }
            RecordEventKind::StepEntered => {
                let Some(step) = step_from_payload(&event.payload_json) else {
                    continue;
                };
                let order: i64 = conn
                    .query_row(
                        "SELECT COALESCE(MAX([order]), 0) + 1 FROM flow_execution_steps
                          WHERE org_id = ?1 AND execution_id = ?2",
                        params![org, execution],
                        |row| row.get(0),
                    )
                    .map_err(StoreError::from)?;
                conn.execute(
                    "INSERT INTO flow_execution_steps
                        (id, org_id, execution_id, node_id, [order], status, data_json,
                         actors_that_acted_json, entered_at, finished_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, '[]', ?7, NULL)",
                    params![
                        uuid::Uuid::now_v7().to_string(),
                        org,
                        execution,
                        step,
                        order,
                        data_of_step(&new.data_json, &step),
                        now
                    ],
                )
                .map_err(|error| StoreError::from_write("flow_execution_steps", error))?;
            }
            _ => {}
        }
    }

    if new.status != ExecutionStatus::Active {
        return Ok(());
    }
    let data = data_of_step(&new.data_json, &new.current_node);
    let actors = serde_json::to_string(&new.acting_actors).unwrap_or_else(|_| "[]".to_owned());
    let status = if data == "{}" && new.acting_actors.is_empty() {
        StepStatus::Pending
    } else {
        StepStatus::Partial
    };
    conn.execute(
        "UPDATE flow_execution_steps
            SET data_json = ?3, actors_that_acted_json = ?4, status = ?5
          WHERE org_id = ?1 AND execution_id = ?2 AND node_id = ?6 AND status <> 'completed'
            AND [order] = (SELECT MAX([order]) FROM flow_execution_steps
                          WHERE org_id = ?1 AND execution_id = ?2)",
        params![
            org,
            execution,
            data,
            actors,
            status.as_text(),
            new.current_node
        ],
    )
    .map_err(StoreError::from)?;
    Ok(())
}

fn write_effects(
    conn: &Connection,
    org: &str,
    case: &str,
    execution: &str,
    effects: &[TransitionEffect],
    now: i64,
) -> TransitionOutcome<Vec<FlowEffect>> {
    let case_id: RecordId = case.parse().map_err(StoreError::Domain)?;
    let execution_id: ExecutionId = execution.parse().map_err(StoreError::Domain)?;
    let org_id: OrgId = org.parse().map_err(StoreError::Domain)?;
    let mut stored_rows = Vec::new();
    for effect in effects {
        let id = EffectId::generate();
        let inserted = conn
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, payload_json, state,
                     attempts, last_error, next_attempt_at, sent_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, NULL, NULL, ?8)
                 ON CONFLICT (org_id, execution_id, key) DO NOTHING",
                params![
                    id.to_string(),
                    org,
                    case,
                    execution,
                    effect.key,
                    effect.kind,
                    effect.payload_json,
                    now
                ],
            )
            .map_err(|error| StoreError::from_write("flow_effects", error))?;
        if inserted == 1 {
            stored_rows.push(FlowEffect {
                id,
                org_id,
                case_id,
                execution_id,
                key: effect.key.clone(),
                kind: effect.kind.clone(),
                payload_json: effect.payload_json.clone(),
                state: EffectState::Pending,
                attempts: 0,
                last_error: None,
                next_attempt: None,
                sent_at: None,
                created_at: now,
            });
        }
    }
    Ok(stored_rows)
}

fn read_execution(
    conn: &Connection,
    org: &str,
    execution: &str,
) -> TransitionOutcome<Option<Execution>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM flow_executions WHERE org_id = ?1 AND id = ?2"),
        params![org, execution],
        execution_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn data_of_step(data_json: &str, no: &str) -> String {
    let Ok(Json::Object(map)) = serde_json::from_str::<Json>(data_json) else {
        return "{}".to_owned();
    };
    match map.get(no) {
        Some(Json::Object(_)) => {
            serde_json::to_string(&map[no]).unwrap_or_else(|_| "{}".to_owned())
        }
        _ => "{}".to_owned(),
    }
}

fn step_from_payload(payload_json: &str) -> Option<String> {
    let value: Json = serde_json::from_str(payload_json).ok()?;
    value.get("step")?.as_str().map(str::to_owned)
}

fn execution_row(row: &Row<'_>) -> rusqlite::Result<Execution> {
    Ok(Execution {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        case_id: column_id(row, 2)?,
        flow_id: column_id(row, 3)?,
        revision_id: column_id(row, 4)?,
        status: ExecutionStatus::from_text(&row.get::<_, String>(5)?)
            .map_err(|error| conversao(5, error))?,
        current_node: row.get(6)?,
        data_json: row.get(7)?,
        result: row.get(8)?,
        end_reason: row.get(9)?,
        started_at: row.get(10)?,
        finished_at: row.get(11)?,
        version: column_u64(row, 12)?,
    })
}

fn step_row(row: &Row<'_>) -> rusqlite::Result<ExecutionStep> {
    let actors_json: String = row.get(7)?;
    let actors: Vec<ActionActor> = serde_json::from_str(&actors_json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(ExecutionStep {
        id: row.get(0)?,
        org_id: column_id(row, 1)?,
        execution_id: column_id(row, 2)?,
        node_id: row.get(3)?,
        order: row.get(4)?,
        status: StepStatus::from_text(&row.get::<_, String>(5)?)
            .map_err(|error| conversao(5, error))?,
        data_json: row.get(6)?,
        acting_actors: actors,
        entered_at: row.get(8)?,
        completed_at: row.get(9)?,
    })
}

pub(crate) fn effect_row(row: &Row<'_>) -> rusqlite::Result<FlowEffect> {
    Ok(FlowEffect {
        id: column_id(row, 0)?,
        org_id: column_id(row, 1)?,
        case_id: column_id(row, 2)?,
        execution_id: column_id(row, 3)?,
        key: row.get(4)?,
        kind: row.get(5)?,
        payload_json: row.get(6)?,
        state: EffectState::from_text(&row.get::<_, String>(7)?)
            .map_err(|error| conversao(7, error))?,
        attempts: column_u32(row, 8)?,
        last_error: row.get(9)?,
        next_attempt: row.get(10)?,
        sent_at: row.get(11)?,
        created_at: row.get(12)?,
    })
}

fn conversao(index: usize, error: DomainError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(index, rusqlite::types::Type::Text, Box::new(error))
}
