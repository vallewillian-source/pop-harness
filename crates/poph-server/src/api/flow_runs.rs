use std::collections::{BTreeMap, BTreeSet};

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use poph_flows::Ir;
use poph_flows::ir::Effect;
use poph_store::{Case, FlowEffect, FlowRun, RecordEvent, RunFilter};
use poph_types::{
    EffectId, EffectState, ExecutionId, ExecutionStatus, FlowId, OrgId, RecordEventKind, RevisionId,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::cases::require_case_visible;
use super::members::visibility_of;
use super::{ListJson, next_cursor};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const LIMIT_DEFAULT: u32 = 50;
const LIMIT_MAXIMUM: u32 = 50;

#[derive(Deserialize)]
pub struct FlowPath {
    org_id: String,
    flow_id: String,
}

#[derive(Deserialize)]
pub struct RunPath {
    org_id: String,
    flow_id: String,
    #[serde(rename = "run_id")]
    run_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct RunsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    status: Option<String>,
    revision: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RunDetailQuery {
    limit: Option<u32>,
    event_cursor: Option<String>,
    effect_cursor: Option<String>,
}

#[doc = " One run of a flow as it appears in the recent list."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunSummary)]
pub struct RunSummaryJson {
    #[doc = " Execution id."]
    pub id: String,
    #[doc = " Flow the run belongs to."]
    pub flow_id: String,
    #[doc = " Case the run belongs to."]
    pub case_id: String,
    #[doc = " Exact immutable revision the run started on."]
    pub revision_id: String,
    #[doc = " Number of that revision."]
    pub revision_number: u64,
    #[doc = " `active`, `completed`, `abandoned` or `failed`."]
    pub status: String,
    #[doc = " Current step, decision or end id, only when the immutable revision declares it."]
    pub current_node: Option<String>,
    #[doc = " Start instant, in milliseconds since 1970."]
    pub started_at: i64,
    #[doc = " Completion instant; `null` while the run is active."]
    pub completed_at: Option<i64>,
    #[doc = " Optimistic version of the execution row."]
    pub version: u64,
}

#[doc = " Case summary attached to a run; the id is the normal authorized Case destination."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunCase)]
pub struct RunCaseJson {
    pub id: String,
    pub status: String,
    pub channel: String,
    pub opened_at: i64,
    pub closed_at: Option<i64>,
}

#[doc = " Flow summary attached to a run."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunFlow)]
pub struct RunFlowJson {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub status: String,
}

#[doc = " Exact immutable revision the run started on."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunRevision)]
pub struct RunRevisionJson {
    pub id: String,
    pub number: u64,
    pub source_sha256: String,
    pub schema_version: u32,
    pub published_at: i64,
}

#[doc = " Effect reference projected from a timeline entry; the recipient and the payload stay out."]
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[schema(as = FlowRunEventEffect)]
pub struct RunEventEffectJson {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[doc = " Component id, only for a verified `send_document` effect."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[doc = " Closed failure code, only for a `send_document` effect that failed."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u32>,
}

#[doc = " One redacted entry of the stored execution timeline."]
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[schema(as = FlowRunEvent)]
pub struct RunEventJson {
    #[doc = " Case event sequence."]
    pub seq: i64,
    #[doc = " Stable event kind, for example `step_entered` or `decision_resolved`."]
    pub kind: String,
    #[doc = " `agent`, `attendant`, `system`, `jev` or `admin`."]
    pub actor_kind: String,
    #[doc = " When the event was recorded, in milliseconds since 1970."]
    pub created_at: i64,
    #[doc = " Step, decision or end id declared by the exact revision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[doc = " Action id declared by the step of the exact revision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[doc = " Decision id declared by the exact revision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    #[doc = " Destination id declared by the exact revision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    #[doc = " Decision result, when the event resolved a decision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<bool>,
    #[doc = " Whether the reached end also closes the service."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closes_service: Option<bool>,
    #[doc = " Effect reference, without recipient or payload."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<RunEventEffectJson>,
}

#[doc = " A visited action, with the step that declared it."]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = FlowRunVisitedAction)]
pub struct RunVisitedActionJson {
    pub step: String,
    pub action: String,
}

#[doc = " Step, action, decision and component ids the run visited, in first-visit order."]
#[derive(Debug, Clone, Default, Serialize, ToSchema)]
#[schema(as = FlowRunVisited)]
pub struct RunVisitedJson {
    pub steps: Vec<String>,
    pub actions: Vec<RunVisitedActionJson>,
    pub decisions: Vec<String>,
    #[doc = " Component ids the run passed through, first-visit order; omitted when the revision declares no component."]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<String>,
}

#[doc = " Typed effect outcome of a run; the payload, the recipient and the last error stay out."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunEffect)]
pub struct RunEffectJson {
    pub id: String,
    #[doc = " Effect key, only when the exact revision declares it."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[doc = " Effect kind, only when it matches the declaration of the exact revision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub state: String,
    pub attempts: u32,
    pub sent_at: Option<i64>,
    pub created_at: i64,
    #[doc = " Component id, only for a verified `send_document` effect."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    #[doc = " Delivery mode once sent: `file` or `link`; omitted until the delivery record is found."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[doc = " Closed failure code (`text_does_not_fit`, `no_file_output`, `no_public_base_url`, `attempts_exhausted`, `effect_unavailable` or `delivery_failed`), only for a `send_document` effect with a recorded failure."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[doc = " Authorized destinations attached to a run."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunLinks)]
pub struct RunLinksJson {
    #[doc = " Normal Case route of this tenant."]
    pub case: String,
}

#[doc = " One run with its redacted timeline, pinned to the exact immutable revision."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowRunDetail)]
pub struct RunDetailJson {
    pub run: RunSummaryJson,
    pub case: RunCaseJson,
    pub flow: RunFlowJson,
    pub revision: RunRevisionJson,
    pub visited: RunVisitedJson,
    pub events: ListJson<RunEventJson>,
    pub effects: ListJson<RunEffectJson>,
    pub links: RunLinksJson,
}

#[doc = " `GET /flows/{flow_id}/runs`: recent executions of one flow, newest first, with a bounded cursor and optional status and revision filters. It returns identifiers and typed outcomes only."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs",
    tag = "flows",
    operation_id = "flows_runs_list",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("status" = Option<String>, Query, description = "`active`, `completed`, `abandoned` or `failed`"),
        ("revision" = Option<String>, Query, description = "Exact revision id or revision number"),
        ("limit" = Option<u32>, Query, description = "From 1 to 50; default 50"),
        ("cursor" = Option<String>, Query, description = "`next_cursor` of the previous page"),
    ),
    responses(
        (status = 200, description = "Runs in descending start time and id order: `items` and `next_cursor`", body = ListJson<RunSummaryJson>),
        (status = 400, description = "Invalid `status`, `revision`, `limit` or `cursor`", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow or revision does not exist or belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<FlowPath>,
    Query(query): Query<RunsQuery>,
) -> Result<Json<ListJson<RunSummaryJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let flow = parse_path_id::<FlowId>(&path.flow_id)?;
    state.store.flows().get(org, flow)?;
    let filter = RunFilter {
        status: situation(query.status.as_deref())?,
        revision: revision_filter(&state, org, flow, query.revision.as_deref())?,
    };
    let limit = query.limit.unwrap_or(LIMIT_DEFAULT).clamp(1, LIMIT_MAXIMUM);
    let after = match query.cursor.as_deref() {
        None | Some("") => None,
        Some(text) => Some(text.parse::<ExecutionId>().map_err(|_| {
            ApiError::invalid("invalid cursor: use the `next_cursor` of the previous response")
                .with_details(serde_json::json!({ "field": "cursor", "value": text }))
        })?),
    };
    let visibility = visibility_of(&state, org, &identity)?;
    let restriction = visibility.restriction();
    let runs = state.store.executions().list_by_flow_visible(
        org,
        flow,
        &filter,
        poph_store::Page {
            after: after.map(|id| id.as_uuid()),
            limit,
        },
        restriction.as_ref(),
    )?;
    let next_cursor = next_cursor(&runs, limit, |run| run.execution.id.to_string());
    let items: Vec<RunSummaryJson> = runs
        .iter()
        .map(|run| summary(run, &graph_of(&run.definition_json)))
        .collect();
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `GET /flows/{flow_id}/runs/{run_id}`: one run of the flow with its Case, flow, exact revision, state, visited ids, bounded redacted timeline and typed effect outcomes."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}",
    tag = "flows",
    operation_id = "flows_runs_show",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("flow_id" = String, Path),
        ("run_id" = String, Path),
        ("limit" = Option<u32>, Query, description = "Events and effects per page, from 1 to 50; default 50"),
        ("event_cursor" = Option<String>, Query, description = "`next_cursor` of the previous event page (the last `seq`)"),
        ("effect_cursor" = Option<String>, Query, description = "`next_cursor` of the previous effect page (the last effect id)"),
    ),
    responses(
        (status = 200, description = "Run with the exact revision, the visited ids, the bounded redacted timeline and the typed effect outcomes", body = RunDetailJson),
        (status = 400, description = "Invalid `limit`, `event_cursor` or `effect_cursor`", body = crate::error::ErrorResponse),
        (status = 404, description = "Flow, run or revision does not exist, or the run belongs to another flow or org", body = crate::error::ErrorResponse),
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<RunPath>,
    Query(query): Query<RunDetailQuery>,
) -> Result<Json<RunDetailJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let flow = parse_path_id::<FlowId>(&path.flow_id)?;
    let run_id = execution_id(&path.run_id)?;
    let flow_row = state.store.flows().get(org, flow)?;
    let execution = state.store.executions().get_in_flow(org, flow, run_id)?;
    let revision = state
        .store
        .revisions()
        .get_by_id(org, execution.revision_id)?;
    if revision.flow_id != flow {
        return Err(ApiError::not_found(
            "flow revision",
            &execution.revision_id.to_string(),
        ));
    }
    let case = match state.store.cases().get(org, execution.case_id) {
        Ok(case) => case,
        Err(error) => {
            let error = ApiError::from(error);
            return if error.status() == StatusCode::NOT_FOUND {
                Err(ApiError::not_found("flow execution", &run_id.to_string()))
            } else {
                Err(error)
            };
        }
    };
    if let Err(error) = require_case_visible(&state, &identity, org, &case) {
        return if error.status() == StatusCode::NOT_FOUND {
            Err(ApiError::not_found("flow execution", &run_id.to_string()))
        } else {
            Err(error)
        };
    }
    let graph = graph_of(&revision.definition_json);
    let limit = query.limit.unwrap_or(LIMIT_DEFAULT).clamp(1, LIMIT_MAXIMUM);
    let event_after = event_cursor(query.event_cursor.as_deref())?;
    let effect_after = effect_cursor(query.effect_cursor.as_deref())?;
    let events =
        state
            .store
            .cases()
            .events_of_execution(org, case.id, execution.id, event_after, limit)?;
    let effects =
        state
            .store
            .executions()
            .effects_page(org, case.id, execution.id, effect_after, limit)?;
    let modes = document_modes(&state, org, &case, &effects);
    let (projected, visited) = project_events(&events, &graph);
    let event_next = if events.len() == limit as usize {
        events.last().map(|event| event.seq.to_string())
    } else {
        None
    };
    let effect_next = if effects.len() == limit as usize {
        effects.last().map(|effect| effect.id.to_string())
    } else {
        None
    };
    let run = FlowRun {
        revision_number: revision.number,
        definition_json: revision.definition_json.clone(),
        execution,
    };
    Ok(Json(RunDetailJson {
        run: summary(&run, &graph),
        case: RunCaseJson {
            id: case.id.to_string(),
            status: case.status.as_text().to_owned(),
            channel: case.channel,
            opened_at: case.opened_at,
            closed_at: case.closed_at,
        },
        flow: RunFlowJson {
            id: flow_row.id.to_string(),
            slug: flow_row.slug,
            name: flow_row.name,
            status: flow_row.status.as_text().to_owned(),
        },
        revision: RunRevisionJson {
            id: revision.id.to_string(),
            number: revision.number,
            source_sha256: revision.source_sha256,
            schema_version: revision.schema_version,
            published_at: revision.published_at,
        },
        visited,
        events: ListJson {
            items: projected,
            next_cursor: event_next,
        },
        effects: ListJson {
            items: effects
                .iter()
                .map(|effect| effect_json(effect, &graph, modes.get(&effect.id)))
                .collect(),
            next_cursor: effect_next,
        },
        links: RunLinksJson {
            case: format!("/admin/v1/orgs/{org}/cases/{}", case.id),
        },
    }))
}

fn execution_id(text: &str) -> Result<ExecutionId, ApiError> {
    text.parse::<ExecutionId>().map_err(|_| {
        ApiError::invalid_id(
            "flow execution",
            text,
            "use the id of an execution (UUID v7)",
        )
    })
}

fn event_cursor(text: Option<&str>) -> Result<Option<i64>, ApiError> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        None => Ok(None),
        Some(value) => value
            .parse::<i64>()
            .ok()
            .filter(|value| *value >= 0)
            .map(Some)
            .ok_or_else(|| {
                ApiError::validation("event_cursor", "use the `next_cursor` of the previous page")
            }),
    }
}

fn effect_cursor(text: Option<&str>) -> Result<Option<EffectId>, ApiError> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        None => Ok(None),
        Some(value) => value.parse::<EffectId>().map(Some).map_err(|_| {
            ApiError::validation(
                "effect_cursor",
                "use the `next_cursor` of the previous page",
            )
        }),
    }
}

fn summary(run: &FlowRun, graph: &RevisionGraph) -> RunSummaryJson {
    let execution = &run.execution;
    RunSummaryJson {
        id: execution.id.to_string(),
        flow_id: execution.flow_id.to_string(),
        case_id: execution.case_id.to_string(),
        revision_id: execution.revision_id.to_string(),
        revision_number: run.revision_number,
        status: execution.status.as_text().to_owned(),
        current_node: graph.node(Some(execution.current_node.clone())),
        started_at: execution.started_at,
        completed_at: execution.finished_at,
        version: execution.version,
    }
}

fn effect_json(
    effect: &FlowEffect,
    graph: &RevisionGraph,
    mode: Option<&&'static str>,
) -> RunEffectJson {
    if let Some(component) = graph.document_component(&effect.key, Some(&effect.kind)) {
        return RunEffectJson {
            id: effect.id.to_string(),
            key: Some(effect.key.clone()),
            kind: Some("send_document".to_owned()),
            state: effect.state.as_text().to_owned(),
            attempts: effect.attempts,
            sent_at: effect.sent_at,
            created_at: effect.created_at,
            component: Some(component),
            mode: mode.map(ToString::to_string),
            reason: effect
                .last_error
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(reason_code)
                .map(ToString::to_string),
        };
    }
    let declared = graph.effect(&effect.key, Some(&effect.kind));
    RunEffectJson {
        id: effect.id.to_string(),
        key: declared
            .as_ref()
            .map(|(node, index, _)| format!("{node}/{index}")),
        kind: declared.map(|(_, _, kind)| kind.to_owned()),
        state: effect.state.as_text().to_owned(),
        attempts: effect.attempts,
        sent_at: effect.sent_at,
        created_at: effect.created_at,
        component: None,
        mode: None,
        reason: None,
    }
}

fn document_modes(
    state: &ServerState,
    org: OrgId,
    case: &Case,
    effects: &[FlowEffect],
) -> BTreeMap<EffectId, &'static str> {
    let mut modes = BTreeMap::new();
    let Some(conversation_id) = case.conversation_id else {
        return modes;
    };
    if !effects
        .iter()
        .any(|effect| effect.kind == "send_document" && effect.state == EffectState::Sent)
    {
        return modes;
    }
    let Ok(messages) = state.store.messages().last_set(org, conversation_id, 1000) else {
        return modes;
    };
    let mut by_external: BTreeMap<String, &'static str> = BTreeMap::new();
    for message in &messages {
        let Some(external_id) = message.external_id.as_deref() else {
            continue;
        };
        let mode = if message.text.contains("/d/") {
            "link"
        } else {
            "file"
        };
        by_external.entry(external_id.to_owned()).or_insert(mode);
    }
    for effect in effects {
        if effect.kind != "send_document" || effect.state != EffectState::Sent {
            continue;
        }
        let external_id = format!("flow-effect:{}:{}", effect.id, effect.key);
        if let Some(mode) = by_external.get(&external_id) {
            modes.insert(effect.id, *mode);
        }
    }
    modes
}

fn reason_code(text: &str) -> &'static str {
    if text.contains("text_does_not_fit") {
        "text_does_not_fit"
    } else if text.contains("public_base_url") {
        "no_public_base_url"
    } else if text.contains("does not accept file delivery") {
        "no_file_output"
    } else if text.contains("attempts exhausted") {
        "attempts_exhausted"
    } else if text.contains("not available") {
        "effect_unavailable"
    } else {
        "delivery_failed"
    }
}

fn situation(text: Option<&str>) -> Result<Option<ExecutionStatus>, ApiError> {
    match text {
        None | Some("") => Ok(None),
        Some(value) => ExecutionStatus::from_text(value).map(Some).map_err(|_| {
            ApiError::validation("status", "use active, completed, abandoned or failed")
        }),
    }
}

fn revision_filter(
    state: &ServerState,
    org: OrgId,
    flow: FlowId,
    text: Option<&str>,
) -> Result<Option<RevisionId>, ApiError> {
    let Some(value) = text.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let revision = if let Ok(id) = value.parse::<RevisionId>() {
        state.store.revisions().get_by_id(org, id)?
    } else if let Ok(number) = value.parse::<u64>() {
        state.store.revisions().get(org, flow, number)?
    } else {
        return Err(ApiError::validation(
            "revision",
            "use the revision id or the revision number",
        ));
    };
    if revision.flow_id != flow {
        return Err(ApiError::not_found("flow revision", value));
    }
    Ok(Some(revision.id))
}

fn graph_of(definition_json: &str) -> RevisionGraph {
    RevisionGraph::from_definition(definition_json).unwrap_or_default()
}

fn project_events(
    events: &[RecordEvent],
    graph: &RevisionGraph,
) -> (Vec<RunEventJson>, RunVisitedJson) {
    let mut timeline = Vec::with_capacity(events.len());
    let mut visited = RunVisitedJson::default();
    for event in events {
        let entry = project_event(event, graph);
        if event.kind == RecordEventKind::StepEntered
            && let Some(node) = entry.node.as_ref()
            && !visited.steps.contains(node)
        {
            visited.steps.push(node.clone());
        }
        if event.kind == RecordEventKind::ActionExecuted
            && let (Some(step), Some(action)) = (entry.node.as_ref(), entry.action.as_ref())
        {
            let pair = RunVisitedActionJson {
                step: step.clone(),
                action: action.clone(),
            };
            if !visited.actions.contains(&pair) {
                visited.actions.push(pair);
            }
        }
        if event.kind == RecordEventKind::DecisionResolved
            && let Some(decision) = entry.decision.as_ref()
            && !visited.decisions.contains(decision)
        {
            visited.decisions.push(decision.clone());
        }
        if event.kind == RecordEventKind::EffectCreated
            && let Some(component) = entry
                .effect
                .as_ref()
                .and_then(|effect| effect.component.as_ref())
            && !visited.components.contains(component)
        {
            visited.components.push(component.clone());
        }
        if matches!(
            event.kind,
            RecordEventKind::ActionExecuted | RecordEventKind::DecisionResolved
        ) && let Some(destination) = entry.destination.as_ref()
            && graph.is_component(destination)
            && !visited.components.contains(destination)
        {
            visited.components.push(destination.clone());
        }
        timeline.push(entry);
    }
    (timeline, visited)
}

fn project_event(event: &RecordEvent, graph: &RevisionGraph) -> RunEventJson {
    let payload: Value = serde_json::from_str(&event.payload_json).unwrap_or(Value::Null);
    let mut entry = RunEventJson {
        seq: event.seq,
        kind: event.kind.as_text().to_owned(),
        actor_kind: event.actor_kind.as_text().to_owned(),
        created_at: event.created_at,
        ..RunEventJson::default()
    };
    match event.kind {
        RecordEventKind::FlowStarted | RecordEventKind::StepEntered => {
            entry.node = graph.step(text_of(&payload, "step"));
        }
        RecordEventKind::FieldsFilled => {
            entry.node = graph.step(text_of(&payload, "step"));
        }
        RecordEventKind::ActionExecuted => {
            if let (Some(step), Some(action)) = (
                graph.step(text_of(&payload, "step")),
                text_of(&payload, "action"),
            ) && graph.has_action(&step, &action)
            {
                entry.node = Some(step);
                entry.action = Some(action);
            }
            entry.destination = destination_of(&payload, graph);
        }
        RecordEventKind::StepCompleted => {
            if let (Some(step), Some(action)) = (
                graph.step(text_of(&payload, "step")),
                text_of(&payload, "action"),
            ) && graph.has_action(&step, &action)
            {
                entry.node = Some(step);
                entry.action = Some(action);
            }
        }
        RecordEventKind::DecisionResolved => {
            entry.node = graph.decision(text_of(&payload, "decision"));
            entry.decision = entry.node.clone();
            entry.destination = destination_of(&payload, graph);
            entry.result = payload.get("result").and_then(Value::as_bool);
        }
        RecordEventKind::EffectCreated
        | RecordEventKind::EffectSent
        | RecordEventKind::EffectFailed
        | RecordEventKind::ServiceTransferred => {
            entry.effect = effect_ref(&payload, graph, event.kind);
        }
        RecordEventKind::ExecutionCompleted => {
            entry.node = graph.end(text_of(&payload, "end"));
            entry.closes_service = payload.get("closes_service").and_then(Value::as_bool);
        }
        RecordEventKind::ExecutionFailed => {
            entry.node = graph.node(text_of(&payload, "no"));
        }
        RecordEventKind::ExecutionAbandoned
        | RecordEventKind::RecordOpened
        | RecordEventKind::RecordClosed => {}
    }
    entry
}

fn effect_ref(
    payload: &Value,
    graph: &RevisionGraph,
    event_kind: RecordEventKind,
) -> Option<RunEventEffectJson> {
    let key = text_of(payload, "key")?;
    let expected = text_of(payload, "kind")?;
    let id = text_of(payload, "effect").filter(|text| text.parse::<EffectId>().is_ok());
    let attempt = payload
        .get("attempt")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    if let Some(component) = graph.document_component(&key, Some(&expected)) {
        let reason = if event_kind == RecordEventKind::EffectFailed {
            text_of(payload, "detail")
                .filter(|text| !text.trim().is_empty())
                .map(|text| reason_code(&text).to_owned())
        } else {
            None
        };
        return Some(RunEventEffectJson {
            id,
            key: Some(key),
            kind: Some("send_document".to_owned()),
            node: Some(format!("component:{component}")),
            component: Some(component),
            reason,
            attempt,
        });
    }
    let (node, index, kind) = graph.effect(&key, Some(&expected))?;
    Some(RunEventEffectJson {
        id,
        key: Some(format!("{node}/{index}")),
        kind: Some(kind.to_owned()),
        node: Some(node),
        component: None,
        reason: None,
        attempt,
    })
}

fn destination_of(payload: &Value, graph: &RevisionGraph) -> Option<String> {
    let id = match payload.get("destination")? {
        Value::String(id) => id.clone(),
        Value::Object(destination) => destination
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)?,
        _ => return None,
    };
    graph.node(Some(id))
}

fn text_of(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_owned)
}

#[derive(Debug, Default)]
struct RevisionGraph {
    nodes: BTreeSet<String>,
    steps: BTreeSet<String>,
    decisions: BTreeSet<String>,
    components: BTreeSet<String>,
    ends: BTreeSet<String>,
    actions: BTreeMap<String, BTreeSet<String>>,
    effects: BTreeMap<String, Vec<&'static str>>,
}

impl RevisionGraph {
    fn from_definition(definition_json: &str) -> Option<Self> {
        let ir = Ir::from_json(definition_json).ok()?;
        let mut graph = Self::default();
        for step in &ir.steps {
            graph.steps.insert(step.id.clone());
            graph.nodes.insert(step.id.clone());
            graph.actions.insert(
                step.id.clone(),
                step.actions
                    .iter()
                    .map(|action| action.id.clone())
                    .collect(),
            );
            graph.effects.insert(
                format!("step:{}", step.id),
                step.on_enter.iter().map(Effect::kind).collect(),
            );
            for action in &step.actions {
                graph.effects.insert(
                    format!("action:{}.{}", step.id, action.id),
                    action.effects.iter().map(Effect::kind).collect(),
                );
            }
        }
        for decision in &ir.decisions {
            graph.decisions.insert(decision.id.clone());
            graph.nodes.insert(decision.id.clone());
        }
        for component in &ir.components {
            graph.components.insert(component.id().to_owned());
            graph.nodes.insert(component.id().to_owned());
        }
        for end in &ir.ends {
            graph.ends.insert(end.id.clone());
            graph.nodes.insert(end.id.clone());
        }
        Some(graph)
    }

    fn node(&self, id: Option<String>) -> Option<String> {
        let id = id?;
        self.nodes.contains(&id).then_some(id)
    }

    fn step(&self, id: Option<String>) -> Option<String> {
        let id = id?;
        self.steps.contains(&id).then_some(id)
    }

    fn decision(&self, id: Option<String>) -> Option<String> {
        let id = id?;
        self.decisions.contains(&id).then_some(id)
    }

    fn end(&self, id: Option<String>) -> Option<String> {
        let id = id?;
        self.ends.contains(&id).then_some(id)
    }

    fn is_component(&self, id: &str) -> bool {
        self.components.contains(id)
    }

    fn document_component(&self, key: &str, expected: Option<&str>) -> Option<String> {
        if expected.is_some_and(|expected| expected != "send_document") {
            return None;
        }
        let rest = key.strip_prefix("component:")?;
        let (component, digest) = rest.rsplit_once(':')?;
        if digest.len() != 16 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        self.components
            .contains(component)
            .then(|| component.to_owned())
    }

    fn has_action(&self, step: &str, action: &str) -> bool {
        self.actions
            .get(step)
            .is_some_and(|actions| actions.contains(action))
    }

    fn effect(&self, key: &str, expected: Option<&str>) -> Option<(String, usize, &'static str)> {
        let (node, index) = key.rsplit_once('/')?;
        let index = index.parse::<usize>().ok()?;
        let kind = *self.effects.get(node)?.get(index)?;
        if expected.is_some_and(|expected| expected != kind) {
            return None;
        }
        Some((node.to_owned(), index, kind))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use poph_types::{EventActor, OrgId, RecordEventId, RecordId};

    const SCRIPT: &str = r#"flow(
    id = "graph",
    name = "Graph",
    start = "collect",
    trigger = trigger(when = "a", not_when = "b", examples = ["c"]),
)

step(
    id = "collect",
    name = "Collect",
    on_enter = [message_to_customer("Hello")],
    actions = [action("confirm", "Confirm", goes_to = end("done", result = "Done"))],
)
"#;

    fn graph() -> RevisionGraph {
        let compiled = poph_flows::compile(SCRIPT, &poph_flows::Limits::default());
        RevisionGraph::from_definition(&compiled.ir.expect("IR").to_json()).expect("graph")
    }

    fn event(kind: RecordEventKind, payload: &str) -> RecordEvent {
        RecordEvent {
            id: RecordEventId::generate(),
            org_id: OrgId::generate(),
            case_id: RecordId::generate(),
            execution_id: None,
            seq: 1,
            kind,
            actor_kind: EventActor::Agent,
            actor_ref: Some("subject-1".to_owned()),
            payload_json: payload.to_owned(),
            idempotency_key: None,
            created_at: 10,
        }
    }

    fn keys(value: &Value) -> Vec<String> {
        value.as_object().expect("object").keys().cloned().collect()
    }

    #[test]
    fn action_projects_only_enumerated_and_verified_fields() {
        let projected = project_event(
            &event(
                RecordEventKind::ActionExecuted,
                &serde_json::json!({
                    "step": "collect",
                    "action": "confirm",
                    "destination": { "kind": "end", "id": "done", "result": "customer text" },
                    "partial": false,
                    "waiting": [],
                    "extra": "customer text",
                })
                .to_string(),
            ),
            &graph(),
        );
        let value = serde_json::to_value(&projected).expect("json");
        assert_eq!(
            keys(&value),
            vec![
                "seq",
                "kind",
                "actor_kind",
                "created_at",
                "node",
                "action",
                "destination"
            ]
        );
        assert_eq!(value["node"], "collect");
        assert_eq!(value["action"], "confirm");
        assert_eq!(value["destination"], "done");
        assert!(!value.to_string().contains("customer text"));
        assert!(!value.to_string().contains("subject-1"));
    }

    #[test]
    fn unknown_graph_ids_and_effect_references_are_dropped() {
        let projected = project_event(
            &event(
                RecordEventKind::ActionExecuted,
                &serde_json::json!({
                    "step": "synthetic text",
                    "action": "synthetic text",
                    "destination": { "kind": "step", "id": "synthetic text" },
                })
                .to_string(),
            ),
            &graph(),
        );
        let value = serde_json::to_value(&projected).expect("json");
        assert!(value.get("node").is_none());
        assert!(value.get("action").is_none());
        assert!(value.get("destination").is_none());

        let invalid = project_event(
            &event(
                RecordEventKind::EffectCreated,
                &serde_json::json!({
                    "key": "step:synthetic/0",
                    "kind": "message_to_customer",
                    "node": "synthetic",
                })
                .to_string(),
            ),
            &graph(),
        );
        assert!(invalid.effect.is_none());

        let wrong_kind = project_event(
            &event(
                RecordEventKind::EffectCreated,
                &serde_json::json!({
                    "key": "step:collect/0",
                    "kind": "forward",
                    "node": "step:collect",
                })
                .to_string(),
            ),
            &graph(),
        );
        assert!(wrong_kind.effect.is_none());

        let valid = project_event(
            &event(
                RecordEventKind::EffectCreated,
                &serde_json::json!({
                    "key": "step:collect/0",
                    "kind": "message_to_customer",
                    "node": "step:collect",
                })
                .to_string(),
            ),
            &graph(),
        );
        assert_eq!(
            valid.effect.and_then(|effect| effect.kind),
            Some("message_to_customer".to_owned())
        );
    }

    #[test]
    fn missing_or_malformed_payload_tolerates_older_records() {
        for payload in ["{}", "[]", "not json", "null"] {
            let projected =
                project_event(&event(RecordEventKind::ActionExecuted, payload), &graph());
            let value = serde_json::to_value(&projected).expect("json");
            assert_eq!(value["kind"], "action_executed");
            assert!(value.get("node").is_none());
            assert!(value.get("action").is_none());
        }
    }

    #[test]
    fn effect_recipient_and_result_never_leave_the_projection() {
        let completed = event(
            RecordEventKind::ExecutionCompleted,
            &serde_json::json!({ "end": "done", "result": "customer text", "closes_service": true })
                .to_string(),
        );
        let failed = event(
            RecordEventKind::ExecutionFailed,
            &serde_json::json!({ "no": "collect", "reason": "customer text" }).to_string(),
        );
        let sent = event(
            RecordEventKind::EffectSent,
            &serde_json::json!({
                "effect": "019c2f4e-0000-7000-8000-000000000001",
                "key": "step:collect/0",
                "kind": "message_to_customer",
                "attempt": 1,
                "detail": "customer text",
            })
            .to_string(),
        );
        let (timeline, _) = project_events(&[completed, failed, sent], &graph());
        let text = serde_json::to_string(&timeline).expect("json");
        assert!(!text.contains("customer text"));
        assert_eq!(timeline[0].node.as_deref(), Some("done"));
        assert_eq!(timeline[1].node.as_deref(), Some("collect"));
        assert_eq!(
            timeline[2]
                .effect
                .as_ref()
                .and_then(|effect| effect.key.as_deref()),
            Some("step:collect/0")
        );
    }

    const SCRIPT_WITH_DOCUMENT: &str = r#"flow(
    id = "graph_document",
    name = "Graph document",
    start = "collect",
    trigger = trigger(when = "a", not_when = "b", examples = ["c"]),
)

step(
    id = "collect",
    name = "Collect",
    fields = [field("name", "Name", required = True)],
    actions = [action("confirm", "Confirm", requires = ["name"], goes_to = "send_proposal")],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file-1",
    values = [document_value("name", source = "collect.name")],
    goes_to = end("done", result = "Done"),
)
"#;

    const DOCUMENT_KEY: &str = "component:send_proposal:0123456789abcdef";

    fn document_graph() -> RevisionGraph {
        let compiled = poph_flows::compile(SCRIPT_WITH_DOCUMENT, &poph_flows::Limits::default());
        RevisionGraph::from_definition(&compiled.ir.expect("IR").to_json()).expect("graph")
    }

    fn document_effect(state: EffectState, last_error: Option<&str>) -> FlowEffect {
        FlowEffect {
            id: EffectId::generate(),
            org_id: OrgId::generate(),
            case_id: RecordId::generate(),
            execution_id: ExecutionId::generate(),
            key: DOCUMENT_KEY.to_owned(),
            kind: "send_document".to_owned(),
            payload_json: json!({ "component": "send_proposal", "value": "customer text" })
                .to_string(),
            state,
            attempts: 1,
            last_error: last_error.map(str::to_owned),
            next_attempt: None,
            sent_at: Some(42),
            created_at: 10,
        }
    }

    #[test]
    fn document_effect_links_component_and_marks_it_visited() {
        let graph = document_graph();
        let created = event(
            RecordEventKind::EffectCreated,
            &json!({
                "key": DOCUMENT_KEY,
                "kind": "send_document",
                "node": "component:send_proposal",
            })
            .to_string(),
        );
        let (timeline, visited) = project_events(&[created], &graph);
        let effect = timeline[0].effect.as_ref().expect("effect reference");
        assert_eq!(effect.key.as_deref(), Some(DOCUMENT_KEY));
        assert_eq!(effect.kind.as_deref(), Some("send_document"));
        assert_eq!(effect.node.as_deref(), Some("component:send_proposal"));
        assert_eq!(effect.component.as_deref(), Some("send_proposal"));
        assert!(effect.reason.is_none());
        assert_eq!(visited.components, vec!["send_proposal".to_owned()]);
        let outcome = effect_json(
            &document_effect(EffectState::Sent, None),
            &graph,
            Some(&"file"),
        );
        let value = serde_json::to_value(&outcome).expect("json");
        assert_eq!(value["key"], DOCUMENT_KEY);
        assert_eq!(value["kind"], "send_document");
        assert_eq!(value["component"], "send_proposal");
        assert_eq!(value["mode"], "file");
        assert!(value.get("reason").is_none());
        assert!(!value.to_string().contains("customer text"));
    }

    #[test]
    fn unverified_document_effect_references_are_dropped() {
        let graph = document_graph();
        for (key, kind) in [
            ("component:send_proposal:0123", "send_document"),
            ("component:unknown:0123456789abcdef", "send_document"),
            (
                "component:send_proposal:0123456789abcdef",
                "message_to_customer",
            ),
        ] {
            let projected = project_event(
                &event(
                    RecordEventKind::EffectCreated,
                    &json!({ "key": key, "kind": kind, "node": "component:send_proposal" })
                        .to_string(),
                ),
                &graph,
            );
            assert!(projected.effect.is_none(), "{key} escaped verification");
        }
    }

    #[test]
    fn document_failure_reason_is_a_closed_code() {
        let graph = document_graph();
        let failed = project_event(
            &event(
                RecordEventKind::EffectFailed,
                &json!({
                    "effect": "019c2f4e-0000-7000-8000-000000000001",
                    "key": DOCUMENT_KEY,
                    "kind": "send_document",
                    "attempt": 1,
                    "detail": "text_does_not_fit: the text does not fit in the fields: nome",
                })
                .to_string(),
            ),
            &graph,
        );
        let effect = failed.effect.as_ref().expect("effect reference");
        assert_eq!(effect.reason.as_deref(), Some("text_does_not_fit"));
        let text = serde_json::to_string(&failed).expect("json");
        assert!(!text.contains("does not fit in the fields"), "{text}");

        let outcome = effect_json(
            &document_effect(
                EffectState::Failed,
                Some("the document processor is not available"),
            ),
            &graph,
            None,
        );
        assert_eq!(outcome.reason.as_deref(), Some("effect_unavailable"));
        assert!(outcome.mode.is_none());
        assert_eq!(
            reason_code("the channel does not accept file delivery (no `file_out` capability)"),
            "no_file_output"
        );
        assert_eq!(
            reason_code(
                "the document link cannot be sent: configure `[documents] public_base_url`"
            ),
            "no_public_base_url"
        );
        assert_eq!(
            reason_code("effect delivery attempts exhausted"),
            "attempts_exhausted"
        );
        assert_eq!(reason_code("something else entirely"), "delivery_failed");
    }

    #[test]
    fn pending_document_effect_has_component_without_mode_or_reason() {
        let graph = document_graph();
        let outcome = effect_json(&document_effect(EffectState::Pending, None), &graph, None);
        let value = serde_json::to_value(&outcome).expect("json");
        let object = value.as_object().expect("object");
        assert!(!object.contains_key("reason"));
        assert!(!object.contains_key("mode"));
        assert_eq!(object["component"], "send_proposal");

        let created = event(
            RecordEventKind::StepEntered,
            &json!({ "step": "collect" }).to_string(),
        );
        let (_, visited) = project_events(&[created], &graph);
        let value = serde_json::to_value(&visited).expect("json");
        assert!(value.get("components").is_none());
    }
}
