use std::collections::BTreeMap;
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use poph_flows::cache::RevisionKey;
use poph_flows::engine::{
    Context, Fields, State as EngineState, abandon as abandon_run, entry_effects, execute_action,
    start,
};
use poph_flows::ir::Destination;
use poph_flows::{Data, Ir, Limits, RuleEvaluator, RuleLimits};
use poph_store::{
    Case, Execution, ExecutionStart, ExecutionStep, FlowRevision, RecordEvent, RecordFilter,
    StoreError, TransitionExtras,
};
use poph_types::{
    ActionActor, AgentId, ClosedBy, DomainError, EventActor, ExecutionId, FlowId, OrgId, RecordId,
    RecordStatus,
};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::conversations::require_visible;
use super::members::visibility_of;
use super::{ListJson, PageQuery, if_match_version, next_cursor};
use crate::case_service::{case_json, detail, event_json, execution_json};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    flow_effects::effect_of_transition,
    flow_transition::{state_for_database, transition_engine},
    state::ServerState,
};

pub(crate) fn require_case_visible(
    e: &ServerState,
    ident: &Identity,
    org: OrgId,
    case: &Case,
) -> Result<(), ApiError> {
    let Some(conversation_id) = case.conversation_id else {
        return Ok(());
    };
    let conversation = match e.store.conversations().get(org, conversation_id) {
        Ok(conversation) => conversation,
        Err(error) => {
            let error = ApiError::from(error);
            return if error.status() == StatusCode::NOT_FOUND {
                Err(ApiError::not_found("case", &case.id.to_string()))
            } else {
                Err(error)
            };
        }
    };
    let visibility = visibility_of(e, org, ident)?;
    match require_visible(e, org, &visibility, &conversation) {
        Ok(()) => Ok(()),
        Err(error) if error.status() == StatusCode::NOT_FOUND => {
            Err(ApiError::not_found("case", &case.id.to_string()))
        }
        Err(error) => Err(error),
    }
}

const REASON_CLOSING_BY_API: &str = "closed by the administrator";

const LIMIT_DEFAULT_EVENT: u32 = 50;

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[derive(Deserialize)]
pub struct CasePath {
    org_id: String,
    #[serde(rename = "case_id")]
    case_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct CasesQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    status: Option<String>,
    #[serde(rename = "agent")]
    agent: Option<String>,
    #[serde(rename = "channel")]
    channel: Option<String>,
    #[serde(rename = "since")]
    since: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct EventsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
}

#[doc = " `GET /cases`: org list, with filters and cursor."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/cases",
    tag = "cases",
    operation_id = "cases_list",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("status" = Option<String>, Query, description = "`open` or `closed`"),
        ("agent" = Option<String>, Query, description = "Agent id of the Case (UUID v7)"),
        ("channel" = Option<String>, Query, description = "Channel of the conversation, for example `whatsapp`"),
        ("since" = Option<i64>, Query, description = "Only Cases open from this instant on, in milliseconds since 1970"),
        ("limit" = Option<u32>, Query, description = "From 1 to 200; default 50"),
        ("cursor" = Option<String>, Query, description = "`next_cursor` of the previous page"),
    ),
    responses(
        (status = 200, description = "Page of Cases: `items` and `next_cursor`", body = ListJson<Value>),
        (status = 400, description = "Invalid filter or cursor (`status`, `agent`, `channel`, `since`, `limit` or `cursor`)", body = crate::error::ErrorResponse),
    )
)]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<CasesQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let filter = query_filter(&q)?;
    let page = PageQuery {
        limit: q.limit,
        cursor: q.cursor.clone(),
    }
    .page()?;
    let visibility = visibility_of(&e, org, &ident)?;
    let restriction = visibility.restriction();
    let cases = e
        .store
        .cases()
        .list_visible(org, &filter, page, restriction.as_ref())?;
    let next_cursor = next_cursor(&cases, page.limit, |case| case.id.to_string());
    let no_assistant_anchor = e.store.agents().no_assistant_anchor(org)?;
    let items: Vec<Value> = cases
        .iter()
        .map(|case| case_json(case, no_assistant_anchor))
        .collect();
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `GET /cases/{case_id}`: the Case, the executions with the steps and the answered fields, and the"]
#[doc = " flows granted to the Case agent."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}",
    tag = "cases",
    operation_id = "cases_show",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
    ),
    responses(
        (status = 200, description = "The Case with the executions, the steps with the answered fields (W6) and the flows granted to the agent", body = Value),
        (status = 404, description = "Case does not exist or belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<CasePath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let body = detail(&e.store, org, case_id)?;
    Ok(Json(body))
}

#[doc = " `GET /cases/{case_id}/events`: the Case timeline, in `seq` order."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}/events",
    tag = "cases",
    operation_id = "cases_events",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
        ("limit" = Option<u32>, Query, description = "From 1 to 200; default 50"),
        ("cursor" = Option<String>, Query, description = "`next_cursor` of the previous page"),
    ),
    responses(
        (status = 200, description = "Case timeline in `seq` order: `items` and `next_cursor` (one `seq`)", body = ListJson<Value>),
        (status = 400, description = "Invalid cursor", body = crate::error::ErrorResponse),
        (status = 404, description = "Case does not exist or belongs to another org", body = crate::error::ErrorResponse),
    )
)]
pub async fn events(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<CasePath>,
    Query(q): Query<EventsQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let limit = q.limit.unwrap_or(LIMIT_DEFAULT_EVENT).clamp(1, 200);
    let after = seq_cursor(q.cursor.as_deref())?;
    let events = e.store.cases().events(org, case_id, after, limit)?;
    let next_cursor = next_cursor(&events, limit, |event| event.seq.to_string());
    let items: Vec<Value> = events.iter().map(event_json).collect();
    Ok(Json(ListJson { items, next_cursor }))
}

fn query_filter(q: &CasesQuery) -> Result<RecordFilter, ApiError> {
    let status = match q.status.as_deref() {
        None => None,
        Some(text) => Some(
            RecordStatus::from_text(text)
                .map_err(|_| ApiError::validation("status", "use open or closed"))?,
        ),
    };
    let agent = match q.agent.as_deref() {
        None => None,
        Some(text) => Some(parse_path_id::<AgentId>(text)?),
    };
    let channel = match q.channel.as_deref() {
        None => None,
        Some(text) if text.trim().is_empty() => {
            return Err(ApiError::validation(
                "channel",
                "provide the channel, for example whatsapp",
            ));
        }
        Some(text) => Some(text.trim().to_owned()),
    };
    let since = match q.since.as_deref() {
        None => None,
        Some(text) => Some(text.trim().parse::<i64>().map_err(|_| {
            ApiError::validation("since", "use milliseconds since 1970, as an integer")
        })?),
    };
    Ok(RecordFilter {
        status,
        agent,
        channel,
        since,
    })
}

fn seq_cursor(cursor: Option<&str>) -> Result<Option<i64>, ApiError> {
    match cursor.map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => text
            .parse::<i64>()
            .ok()
            .filter(|seq| *seq >= 0)
            .map(Some)
            .ok_or_else(|| {
                ApiError::invalid("invalid cursor: use the `next_cursor` of the previous response")
                    .with_details(json!({ "field": "cursor", "value": text }))
            }),
    }
}

#[derive(Deserialize)]
pub struct ExecutionPath {
    org_id: String,
    #[serde(rename = "case_id")]
    case_id: String,
    run_id: String,
}

#[doc = " Body of `POST …/flow-runs`: the flow to open and the key that makes the opening repeatable."]
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = StartData)]
pub struct StartData {
    #[serde(rename = "flow_id")]
    flow_id: String,
    #[serde(rename = "idempotency_key")]
    idempotency_key: String,
}

#[doc = " Body of `POST …/actions`: the action, the fields it writes and the key."]
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = ActionData)]
pub struct ActionData {
    #[serde(rename = "action")]
    action: String,
    #[serde(default, rename = "fields")]
    fields: Option<Value>,
    #[serde(rename = "idempotency_key")]
    idempotency_key: String,
}

#[doc = " Body of `POST …/abandon`: the reason (it stays in the history) and the key."]
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = AbandonmentData)]
pub struct AbandonmentData {
    #[serde(rename = "reason")]
    reason: String,
    #[serde(rename = "idempotency_key")]
    idempotency_key: String,
}

#[doc = " `POST /cases/{case_id}/flow-runs`: the attendant opens a flow in the Case, without Jev."]
#[doc = " "]
#[doc = " `If-Match` is the Case version. A new opening answers `201`; repeating the key answers `200` with the"]
#[doc = " execution the first call opened. Flow not granted to the Case agent: `403`"]
#[doc = " (`flow_not_allowed`, the permission is checked by the store)."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs",
    tag = "cases",
    operation_id = "cases_start_flow",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    request_body = StartData,
    responses(
        (status = 201, description = "Execution opened at the flow start step", body = Value),
        (status = 200, description = "Key already used: returns the execution the first call opened, with `repeated: true`", body = Value),
        (status = 400, description = "Empty idempotency key or invalid body", body = crate::error::ErrorResponse),
        (status = 403, description = "Flow not granted to the Case agent (`flow_not_allowed`); nothing is opened", body = crate::error::ErrorResponse),
        (status = 404, description = "Case or flow does not exist in the org", body = crate::error::ErrorResponse),
        (status = 409, description = "Case closed (`case_closed`) or flow without a published revision (`conflict`)", body = crate::error::ErrorResponse),
        (status = 412, description = "Case version differs from the current one", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn start_flow(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<CasePath>,
    h: HeaderMap,
    body: Result<Json<StartData>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let version = if_match_version(&h, "case")?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid("invalid JSON body: use {\"flow_id\": ..., \"idempotency_key\": ...}")
    })?;
    let flow = parse_path_id::<FlowId>(&data.flow_id)?;
    let key = key_required(&data.idempotency_key)?;
    if let Some(already_open) = e
        .store
        .executions()
        .opening_already_done(org, case_id, flow, &key)?
    {
        return Ok((
            StatusCode::OK,
            Json(execution_response(&e, org, &already_open, true, &[])?),
        ));
    }
    if case.status == RecordStatus::Closed {
        return Err(domain(DomainError::RecordClosed {
            id: case_id.to_string(),
        }));
    }
    if case.version != version {
        return Err(ApiError::version_conflict(
            "case",
            &case_id.to_string(),
            version,
            case.version,
        ));
    }
    let revision = e
        .store
        .revisions()
        .current(org, flow)?
        .ok_or_else(|| ApiError::conflict("the flow has no published revision yet"))?;
    let ir = revision_ir(&e, &revision)?;
    let evaluator = revision_evaluator(&e, &revision, &ir)?;
    let case_text = case_id.to_string();
    let peer = case.external_peer.clone().unwrap_or_default();
    let context = Context::new(&evaluator)
        .with_case(&case_text)
        .with_client(&peer);
    let state = start(&ir).map_err(domain)?;
    let effect =
        entry_effects(&ir, state.current_node.id(), &state.data, &context).map_err(domain)?;
    let token = ident.actor_id();
    let stored = e.store.executions().start_execution(
        org,
        ExecutionStart {
            case: case_id,
            flow,
            revision: revision.id,
            actor: EventActor::Attendant,
            actor_ref: Some(&token),
            jev_decision: None,
            initial_state: state_for_database(&state),
            inbound_effects: effect.iter().map(effect_of_transition).collect(),
            idempotency_key: Some(&key),
        },
    )?;
    if !stored.repeated {
        super::audit::register(&e, &ident, Some(org), "flow_run_start", "case", case_text)?;
    }
    let status = if stored.repeated {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((
        status,
        Json(execution_response(
            &e,
            org,
            &stored.execution,
            stored.repeated,
            &stored.events,
        )?),
    ))
}

#[doc = " `POST /cases/{case_id}/flow-runs/{run_id}/actions`: the attendant performs an action of the current step."]
#[doc = " "]
#[doc = " `If-Match` is the **execution** version. If the agent walked over it (another write came first), the"]
#[doc = " version does not match and the answer is `412`: it is the attendant × agent race. An action only the agent may"]
#[doc = " perform: `409` (`invalid_action`, the engine refusal). Invalid field: `400`."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/actions",
    tag = "cases",
    operation_id = "cases_action",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
        ("run_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    request_body = ActionData,
    responses(
        (status = 200, description = "Execution after the action; a repeated key returns the current execution, without a new event or effect", body = Value),
        (status = 400, description = "Empty key or invalid fields (`invalid_fields`)", body = crate::error::ErrorResponse),
        (status = 404, description = "Execution outside the Case or the org", body = crate::error::ErrorResponse),
        (status = 409, description = "An action only the agent may perform (`invalid_action`) or Case closed (`case_closed`)", body = crate::error::ErrorResponse),
        (status = 412, description = "Execution version differs from the current one (race with the agent)", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn apply_action(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ExecutionPath>,
    h: HeaderMap,
    body: Result<Json<ActionData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let run = execution_id(&c.run_id)?;
    let version = if_match_version(&h, "flow execution")?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"action\": ..., \"fields\": {...}, \"idempotency_key\": ...}",
        )
    })?;
    let key = key_required(&data.idempotency_key)?;
    let fields = body_fields(data.fields)?;
    let current = case_execution(&e, org, case_id, run)?;
    if e.store
        .executions()
        .transition_already_applied(org, run, &key)?
    {
        return Ok(Json(execution_response(&e, org, &current, true, &[])?));
    }
    if case.status == RecordStatus::Closed {
        return Err(domain(DomainError::RecordClosed {
            id: case_id.to_string(),
        }));
    }
    if current.version != version {
        return Err(ApiError::version_conflict(
            "flow execution",
            &run.to_string(),
            version,
            current.version,
        ));
    }
    let (ir, evaluator, state) = action_state(&e, org, &current)?;
    let case_text = case_id.to_string();
    let peer = case.external_peer.clone().unwrap_or_default();
    let context = Context::new(&evaluator)
        .with_case(&case_text)
        .with_client(&peer);
    let result = execute_action(
        &ir,
        &state,
        &data.action,
        &fields,
        ActionActor::Attendant,
        Some(&key),
        &context,
    )
    .map_err(domain)?;
    let token = ident.actor_id();
    let stored = e.store.executions().apply_transition(
        org,
        run,
        version,
        &transition_engine(&result),
        &key,
        TransitionExtras {
            actor_ref: Some(&token),
            closed_by: Some(ClosedBy::Attendant),
            close_reason: None,
        },
    )?;
    if !stored.repeated {
        super::audit::register(
            &e,
            &ident,
            Some(org),
            "flow_run_action",
            "execucao_fluxo",
            run.to_string(),
        )?;
    }
    Ok(Json(execution_response(
        &e,
        org,
        &stored.execution,
        stored.repeated,
        &stored.events,
    )?))
}

#[doc = " `POST /cases/{case_id}/flow-runs/{run_id}/abandon`: the attendant stops the execution where it is."]
#[doc = " "]
#[doc = " It produces no effect. Execution that is no longer active: `409`. `If-Match` is the execution version."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/abandon",
    tag = "cases",
    operation_id = "cases_abandon",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
        ("run_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    request_body = AbandonmentData,
    responses(
        (status = 200, description = "Execution abandoned; it produces no effect", body = Value),
        (status = 400, description = "Empty key or invalid body", body = crate::error::ErrorResponse),
        (status = 404, description = "Execution outside the Case or the org", body = crate::error::ErrorResponse),
        (status = 409, description = "Execution that is no longer active, or Case closed (`case_closed`)", body = crate::error::ErrorResponse),
        (status = 412, description = "Execution version differs from the current one", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn abandon(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ExecutionPath>,
    h: HeaderMap,
    body: Result<Json<AbandonmentData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let run = execution_id(&c.run_id)?;
    let version = if_match_version(&h, "flow execution")?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid("invalid JSON body: use {\"reason\": ..., \"idempotency_key\": ...}")
    })?;
    let key = key_required(&data.idempotency_key)?;
    let current = case_execution(&e, org, case_id, run)?;
    if e.store
        .executions()
        .transition_already_applied(org, run, &key)?
    {
        return Ok(Json(execution_response(&e, org, &current, true, &[])?));
    }
    if case.status == RecordStatus::Closed {
        return Err(domain(DomainError::RecordClosed {
            id: case_id.to_string(),
        }));
    }
    if current.version != version {
        return Err(ApiError::version_conflict(
            "flow execution",
            &run.to_string(),
            version,
            current.version,
        ));
    }
    let (_ir, _evaluator, state) = action_state(&e, org, &current)?;
    let result =
        abandon_run(&state, &data.reason, ActionActor::Attendant, Some(&key)).map_err(domain)?;
    let token = ident.actor_id();
    let stored = e.store.executions().apply_transition(
        org,
        run,
        version,
        &transition_engine(&result),
        &key,
        TransitionExtras {
            actor_ref: Some(&token),
            closed_by: None,
            close_reason: None,
        },
    )?;
    if !stored.repeated {
        super::audit::register(
            &e,
            &ident,
            Some(org),
            "flow_run_abandon",
            "execucao_fluxo",
            run.to_string(),
        )?;
    }
    Ok(Json(execution_response(
        &e,
        org,
        &stored.execution,
        stored.repeated,
        &stored.events,
    )?))
}

#[doc = " `POST /cases/{case_id}/close`: ends the interaction. It closes the conversation and the Case together and"]
#[doc = " abandons the active execution (reason `atendimento_encerrado`), like the conversation `close`."]
#[doc = " "]
#[doc = " `If-Match` is the Case version. With no linked conversation (deleted by retention), it closes only the Case."]
#[doc = "  Case already closed: `409`. It has no `idempotency_key`: repeating after closing answers `409`"]
#[doc = " and generates nothing new."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/cases/{case_id}/close",
    tag = "cases",
    operation_id = "cases_close",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("case_id" = String, Path),
        ("If-Match" = String, Header, description = "Current version of the Case or of the execution, as read before"),
    ),
    responses(
        (status = 200, description = "Case closed (and the conversation, when there is one); the active execution goes to `abandoned`", body = Value),
        (status = 404, description = "Case does not exist or belongs to another org", body = crate::error::ErrorResponse),
        (status = 409, description = "Case already closed (`case_closed`)", body = crate::error::ErrorResponse),
        (status = 412, description = "Case version differs from the current one", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing `If-Match`", body = crate::error::ErrorResponse),
    )
)]
pub async fn close(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<CasePath>,
    h: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let case_id = parse_path_id::<RecordId>(&c.case_id)?;
    let case = e.store.cases().get(org, case_id)?;
    require_case_visible(&e, &ident, org, &case)?;
    let expected = if_match_version(&h, "case")?;
    if case.status == RecordStatus::Closed {
        return Err(domain(DomainError::RecordClosed {
            id: case_id.to_string(),
        }));
    }
    if case.version != expected {
        return Err(ApiError::version_conflict(
            "case",
            &case_id.to_string(),
            expected,
            case.version,
        ));
    }
    match case.conversation_id {
        Some(conversation) => {
            let record = e.store.conversations().get(org, conversation)?;
            e.store.conversations().close_audited(
                org,
                conversation,
                record.version,
                ident.actor_id(),
            )?;
        }
        None => {
            e.store.cases().close_without_conversation(
                org,
                case_id,
                expected,
                REASON_CLOSING_BY_API,
            )?;
        }
    }
    let current = e.store.cases().get(org, case_id)?;
    let no_assistant_anchor = e.store.agents().no_assistant_anchor(org)?;
    Ok(Json(case_json(&current, no_assistant_anchor)))
}

fn domain(error: DomainError) -> ApiError {
    ApiError::from(StoreError::Domain(error))
}

fn key_required(text: &str) -> Result<String, ApiError> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err(ApiError::validation(
            "idempotency_key",
            "provide a key: repeating the same one must return the same result",
        ));
    }
    Ok(clean.to_owned())
}

fn body_fields(fields: Option<Value>) -> Result<Fields, ApiError> {
    match fields {
        None | Some(Value::Null) => Ok(Fields::new()),
        Some(Value::Object(map)) => Ok(map),
        Some(_) => Err(ApiError::validation(
            "fields",
            "use an object: {\"field_name\": value}",
        )),
    }
}

fn case_execution(
    e: &ServerState,
    org: OrgId,
    case: RecordId,
    run: ExecutionId,
) -> Result<Execution, ApiError> {
    let execution = e.store.executions().get(org, run)?;
    if execution.case_id != case {
        return Err(ApiError::not_found("flow execution", &run.to_string()));
    }
    Ok(execution)
}

fn revision_ir(e: &ServerState, revision: &FlowRevision) -> Result<Arc<Ir>, ApiError> {
    let stored = Ir::from_json(&revision.definition_json).map_err(|error| {
        tracing::error!(error = ?error, "stored flow revision IR does not read");
        ApiError::internal()
    })?;
    let key = RevisionKey::with_hash(
        revision.flow_id.to_string(),
        u32::try_from(revision.number).unwrap_or(u32::MAX),
        revision.source_sha256.clone(),
    );
    e.flow_cache
        .load(
            &key,
            &stored,
            &revision.source,
            &Limits::from_config(&e.config.flows),
        )
        .map_err(|error| {
            tracing::error!(error = ?error, "published flow revision does not load");
            ApiError::internal()
        })
}

fn revision_evaluator(
    e: &ServerState,
    revision: &FlowRevision,
    ir: &Ir,
) -> Result<RuleEvaluator, ApiError> {
    if ir.defs.is_empty() {
        return Ok(RuleEvaluator::without_functions());
    }
    RuleEvaluator::new_with(
        &revision.source,
        &Limits::from_config(&e.config.flows),
        RuleLimits::default(),
    )
    .map_err(|error| {
        tracing::error!(error = ?error, "revision rules module does not load");
        ApiError::internal()
    })
}

fn action_state(
    e: &ServerState,
    org: OrgId,
    execution: &Execution,
) -> Result<(Arc<Ir>, RuleEvaluator, EngineState), ApiError> {
    let revision = e.store.revisions().get_by_id(org, execution.revision_id)?;
    let ir = revision_ir(e, &revision)?;
    let evaluator = revision_evaluator(e, &revision, &ir)?;
    let step = e.store.executions().stages(org, execution.id)?;
    let acting_actors = step
        .iter()
        .rev()
        .find(|step| step.node_id == execution.current_node)
        .map(|step| step.acting_actors.clone())
        .unwrap_or_default();
    let data = serde_json::from_str::<Data>(&execution.data_json).map_err(|error| {
        tracing::error!(error = ?error, "flow execution data does not read");
        ApiError::internal()
    })?;
    let state = EngineState {
        flow_id: ir.flow.id.clone(),
        status: execution.status,
        current_node: destination_id(&ir, &execution.current_node)?,
        data,
        actors_who_acted: acting_actors,
        result: execution.result.clone(),
        reason: execution.end_reason.clone(),
        keys: BTreeMap::new(),
    };
    Ok((ir, evaluator, state))
}

fn destination_id(ir: &Ir, id: &str) -> Result<Destination, ApiError> {
    if ir.steps.iter().any(|step| step.id == id) {
        return Ok(Destination::Step { id: id.to_owned() });
    }
    if ir.decisions.iter().any(|decision| decision.id == id) {
        return Ok(Destination::Decision { id: id.to_owned() });
    }
    if let Some(end) = ir.ends.iter().find(|end| end.id == id) {
        return Ok(Destination::End {
            id: end.id.clone(),
            result: end.result.clone(),
            ends_service: end.ends_service,
        });
    }
    if ir.components.iter().any(|component| component.id() == id) {
        tracing::error!(no = id, "flow components are not supported in this version");
        return Err(ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "not_supported",
            format!("component `{id}` is not supported in this version"),
        ));
    }
    tracing::error!(no = id, "execution node does not exist in the revision IR");
    Err(ApiError::internal())
}

fn execution_response(
    e: &ServerState,
    org: OrgId,
    execution: &Execution,
    repeated: bool,
    events: &[RecordEvent],
) -> Result<Value, ApiError> {
    let step: Vec<ExecutionStep> = e.store.executions().stages(org, execution.id)?;
    let mut body = execution_json(execution, &step);
    body["repeated"] = json!(repeated);
    body["events"] = Value::Array(events.iter().map(event_json).collect());
    Ok(body)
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
