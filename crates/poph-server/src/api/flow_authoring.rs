use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use poph_flows::Diagnostic;
use poph_flows::authoring::{
    EditOp, LowerEdit, LowerIssue, LowerRequest, LowerStatus, Lowered,
    Projection as FlowProjection, ProjectionStatus, SemanticEquality, SourceSpan,
    lower as lower_source, project as project_source,
};
use poph_flows::compiler::Limits;
use poph_flows::simulation as flow_simulation;
use poph_types::{ActionActor, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " Body of `POST /flows/authoring/project`: the script to project."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FlowProjectionData)]
pub struct ProjectionData {
    #[doc = " Flow script text, kept byte for byte in the projection."]
    source: String,
}

#[doc = " Recoverable source span of one projected declaration."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowProjectionAnchor)]
pub struct AnchorJson {
    #[doc = " Editor path of the declaration, for example `steps[0].actions[1]`."]
    pub path: String,
    #[doc = " Declaration kind: `flow`, `trigger`, `step`, `field`, `action`, `destination`, `decision`, `end` or `def`."]
    pub kind: String,
    #[doc = " Semantic identity of the declaration, empty when it has none."]
    pub id: String,
    #[doc = " First byte of the declaration in `source`."]
    pub start: u32,
    #[doc = " Byte after the last byte of the declaration in `source`."]
    pub end: u32,
    #[doc = " First line of the declaration (1-based)."]
    pub line: u32,
    #[doc = " First column of the declaration (1-based, characters)."]
    pub column: u32,
    #[doc = " Line after the declaration (1-based)."]
    pub end_line: u32,
    #[doc = " Column after the declaration (1-based, characters)."]
    pub end_column: u32,
}

#[doc = " Byte and position span of one authorable node."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSourceSpan)]
pub struct SpanJson {
    #[doc = " Editor path of the node, for example `steps[0].actions[1].effects[0].text`."]
    pub path: String,
    #[doc = " Node kind: `flow`, `trigger`, `step`, `field`, `action`, `effect`, `rule`, `decision`, `destination`, `end`, `def`, `text`, `number`, `bool`, `list` or `value`."]
    pub kind: String,
    #[doc = " First byte of the node in `source`."]
    pub start: u32,
    #[doc = " Byte after the last byte of the node in `source`."]
    pub end: u32,
    #[doc = " First line of the node (1-based)."]
    pub line: u32,
    #[doc = " First column of the node (1-based, characters)."]
    pub column: u32,
    #[doc = " Line after the node (1-based)."]
    pub end_line: u32,
    #[doc = " Column after the node (1-based, characters)."]
    pub end_column: u32,
}

impl From<SourceSpan> for SpanJson {
    fn from(span: SourceSpan) -> Self {
        Self {
            path: span.path,
            kind: span.kind.as_text().to_owned(),
            start: span.start,
            end: span.end,
            line: span.line,
            column: span.column,
            end_line: span.end_line,
            end_column: span.end_column,
        }
    }
}

#[doc = " One projection diagnostic with its stable code, severity, position and editor path."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowProjectionDiagnostic)]
pub struct DiagnosticJson {
    #[doc = " Stable diagnostic code, for example `FLX15`."]
    pub code: String,
    #[doc = " `error` or `warning`."]
    pub severity: String,
    #[doc = " Message that names the problem and suggests the fix."]
    pub message: String,
    #[doc = " Line of the excerpt (1-based)."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[doc = " Column of the excerpt (1-based, characters)."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    #[doc = " Editor path of the innermost declaration that contains the excerpt."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[doc = " Explicit boundary stop: the document was kept but cannot be projected."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowProjectionStop)]
pub struct StopJson {
    #[doc = " Stable diagnostic code of the boundary, for example `FLX02`."]
    pub code: String,
    #[doc = " What the boundary is and what to do next."]
    pub message: String,
    #[doc = " Measured size of the input."]
    pub actual: u64,
    #[doc = " Configured limit that the input crossed."]
    pub limit: u64,
}

#[doc = " Versioned projection of one flow script: exact source, digest, typed IR, anchors and diagnostics."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowProjection)]
pub struct ProjectionJson {
    #[doc = " Projection contract version."]
    pub version: u32,
    #[doc = " `valid`, `invalid` or `stopped`."]
    pub status: String,
    #[doc = " SHA-256 of the exact source bytes."]
    pub digest: String,
    #[doc = " Exact source received in the request."]
    pub source: String,
    #[doc = " Typed IR when the script is valid; `null` when it is not."]
    pub ir: Option<Value>,
    #[doc = " Recoverable source anchors of the declarations."]
    pub anchors: Vec<AnchorJson>,
    #[doc = " Byte and position span of every authorable node, including values, lists, effects, rules and destinations."]
    pub spans: Vec<SpanJson>,
    #[doc = " Diagnostics in source order."]
    pub diagnostics: Vec<DiagnosticJson>,
    #[doc = " Present only when a boundary stopped the projection."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopJson>,
}

impl From<FlowProjection> for ProjectionJson {
    fn from(projection: FlowProjection) -> Self {
        Self {
            version: projection.version,
            status: projection.status.as_text().to_owned(),
            digest: projection.digest,
            source: projection.source,
            ir: projection.ir.and_then(|ir| serde_json::to_value(ir).ok()),
            anchors: projection
                .anchors
                .into_iter()
                .map(|anchor| AnchorJson {
                    path: anchor.path,
                    kind: anchor.kind.as_text().to_owned(),
                    id: anchor.id,
                    start: anchor.start,
                    end: anchor.end,
                    line: anchor.line,
                    column: anchor.column,
                    end_line: anchor.end_line,
                    end_column: anchor.end_column,
                })
                .collect(),
            spans: projection.spans.into_iter().map(SpanJson::from).collect(),
            diagnostics: projection
                .diagnostics
                .into_iter()
                .map(|diagnostic| DiagnosticJson {
                    code: diagnostic.code.as_text().to_owned(),
                    severity: diagnostic.severity.as_text().to_owned(),
                    message: diagnostic.message,
                    line: diagnostic.line,
                    column: diagnostic.column,
                    path: diagnostic.path,
                })
                .collect(),
            stop: projection.stop.map(|stop| StopJson {
                code: stop.code,
                message: stop.message,
                actual: stop.actual,
                limit: stop.limit,
            }),
        }
    }
}

#[doc = " `POST /flows/authoring/project`: projects the script without writing anything. Returns the exact source, its digest, the typed IR when valid, source anchors and structured diagnostics."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/authoring/project",
    tag = "flows",
    operation_id = "flows_authoring_project",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = ProjectionData,
    responses(
        (status = 200, description = "Versioned projection: exact source, digest, nullable typed IR, source anchors and diagnostics; it writes nothing", body = ProjectionJson),
        (status = 400, description = "Body without `source` or with an unknown field", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
    )
)]
pub async fn project(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<ProjectionData>, JsonRejection>,
) -> Result<Json<ProjectionJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Json(data) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"source\": \"<flow script>\"}"))?;
    let limits = Limits::from_config(&state.config.flows);
    let mut projection = project_source(&data.source, &limits);
    if let Some(ir) = &projection.ir {
        let document_errors = crate::flow_service::document_diagnostics(&state.store, org, ir)?;
        if document_errors.iter().any(Diagnostic::is_error) {
            projection.status = ProjectionStatus::Invalid;
        }
        projection.diagnostics.extend(document_errors);
    }
    Ok(Json(ProjectionJson::from(projection)))
}

#[doc = " Operation of one lowering edit: `set`, `insert`, `remove`, `move` or `rename`."]
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LowerOpJson {
    Set,
    Insert,
    Remove,
    Move,
    Rename,
}

#[doc = " One visual edit applied to the typed graph or to the kept source."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LowerEditJson {
    #[doc = " Edit operation."]
    pub op: LowerOpJson,
    #[doc = " Canonical editor path, for example `steps[0].actions[1].goes_to`."]
    pub path: String,
    #[doc = " Typed value for `set` and `insert`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[doc = " Position for `insert`, source index for `move`, ignored otherwise."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
    #[doc = " Target position for `move`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    #[doc = " New id for `rename`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

#[doc = " Body of `POST /flows/authoring/lower`: a kept source and digest with edits, or a fresh typed document."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FlowLoweringData)]
pub struct LoweringData {
    #[doc = " Base source kept byte for byte; required together with `digest`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[doc = " SHA-256 of the base source; a mismatch returns 409."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    #[doc = " Fresh typed graph: the IR document with `schema_version` 1; exclusive with `source`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<Value>,
    #[doc = " Ordered visual edits; keep one structural command per request."]
    #[serde(default)]
    pub edits: Vec<LowerEditJson>,
}

#[doc = " Semantic equality check between the compiled source and the edited typed document."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowLoweringSemantic)]
pub struct LowerSemanticJson {
    #[doc = " Whether the compiled IR equals the edited document."]
    pub equal: bool,
    #[doc = " SHA-256 of the edited document JSON."]
    pub expected_digest: String,
    #[doc = " SHA-256 of the IR compiled from the returned source."]
    pub actual_digest: String,
}

#[doc = " One structured lowering issue that says why an edit is unsafe or incomplete."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowLoweringIssue)]
pub struct LowerIssueJson {
    #[doc = " Stable issue code, for example `unknown_path` or `semantic_divergence`."]
    pub code: String,
    #[doc = " Message that names the problem and what to do next."]
    pub message: String,
    #[doc = " Editor path the issue belongs to, when the request had one."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[doc = " Zero-based position of the edit in the request."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<usize>,
}

#[doc = " Result of lowering: candidate source, digest, typed IR when valid, spans, diagnostics, issues and semantic equality."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowLowering)]
pub struct LoweringJson {
    #[doc = " Lowering contract version."]
    pub version: u32,
    #[doc = " `valid`, `invalid`, `rejected` or `stopped`."]
    pub status: String,
    #[doc = " SHA-256 of the base source that the edits were applied to."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_digest: Option<String>,
    #[doc = " SHA-256 of the returned source."]
    pub digest: String,
    #[doc = " Candidate source; a rejected edit returns the unchanged base source."]
    pub source: String,
    #[doc = " Typed IR when the candidate is valid."]
    pub ir: Option<Value>,
    #[doc = " Declaration anchors of the returned source."]
    pub anchors: Vec<AnchorJson>,
    #[doc = " Every authorable node span of the returned source."]
    pub spans: Vec<SpanJson>,
    #[doc = " Diagnostics of the returned source, with editor paths where they localize."]
    pub diagnostics: Vec<DiagnosticJson>,
    #[doc = " Structured issues for unsafe, unknown or ambiguous edits."]
    pub issues: Vec<LowerIssueJson>,
    #[doc = " Editor paths that the request applied, in request order."]
    pub applied: Vec<String>,
    #[doc = " Semantic equality when the candidate is valid."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_equality: Option<LowerSemanticJson>,
    #[doc = " Present only when a boundary stopped the candidate."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<StopJson>,
}

impl From<Lowered> for LoweringJson {
    fn from(lowered: Lowered) -> Self {
        Self {
            version: lowered.version,
            status: lowered.status.as_text().to_owned(),
            base_digest: lowered.base_digest,
            digest: lowered.digest,
            source: lowered.source,
            ir: lowered.ir.and_then(|ir| serde_json::to_value(ir).ok()),
            anchors: lowered
                .anchors
                .into_iter()
                .map(|anchor| AnchorJson {
                    path: anchor.path,
                    kind: anchor.kind.as_text().to_owned(),
                    id: anchor.id,
                    start: anchor.start,
                    end: anchor.end,
                    line: anchor.line,
                    column: anchor.column,
                    end_line: anchor.end_line,
                    end_column: anchor.end_column,
                })
                .collect(),
            spans: lowered.spans.into_iter().map(SpanJson::from).collect(),
            diagnostics: lowered
                .diagnostics
                .into_iter()
                .map(|diagnostic| DiagnosticJson {
                    code: diagnostic.code.as_text().to_owned(),
                    severity: diagnostic.severity.as_text().to_owned(),
                    message: diagnostic.message,
                    line: diagnostic.line,
                    column: diagnostic.column,
                    path: diagnostic.path,
                })
                .collect(),
            issues: lowered
                .issues
                .into_iter()
                .map(LowerIssueJson::from)
                .collect(),
            applied: lowered.applied,
            semantic_equality: lowered.semantic_equality.map(LowerSemanticJson::from),
            stop: lowered.stop.map(|stop| StopJson {
                code: stop.code,
                message: stop.message,
                actual: stop.actual,
                limit: stop.limit,
            }),
        }
    }
}

impl From<LowerIssue> for LowerIssueJson {
    fn from(issue: LowerIssue) -> Self {
        Self {
            code: issue.code,
            message: issue.message,
            path: issue.path,
            edit: issue.edit,
        }
    }
}

impl From<SemanticEquality> for LowerSemanticJson {
    fn from(semantic: SemanticEquality) -> Self {
        Self {
            equal: semantic.equal,
            expected_digest: semantic.expected_digest,
            actual_digest: semantic.actual_digest,
        }
    }
}

fn library_edit(edit: LowerEditJson) -> LowerEdit {
    let op = match edit.op {
        LowerOpJson::Set => EditOp::Set,
        LowerOpJson::Insert => EditOp::Insert,
        LowerOpJson::Remove => EditOp::Remove,
        LowerOpJson::Move => EditOp::Move,
        LowerOpJson::Rename => EditOp::Rename,
    };
    LowerEdit {
        op,
        path: edit.path,
        value: edit.value,
        index: edit.index,
        to: edit.to,
        id: edit.id,
    }
}

#[doc = " `POST /flows/authoring/lower`: applies visual edits to a kept source or serializes a fresh typed graph, then compiles the candidate and proves semantic equality. It writes nothing."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/authoring/lower",
    tag = "flows",
    operation_id = "flows_authoring_lower",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = LoweringData,
    responses(
        (status = 200, description = "Candidate source, digest, nullable typed IR, spans, diagnostics, structured issues and semantic equality; it writes nothing", body = LoweringJson),
        (status = 400, description = "Unknown field, unknown schema or a document that is not the typed IR", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 409, description = "The supplied digest does not match the base source", body = crate::error::ErrorResponse),
    )
)]
pub async fn lower(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<LoweringData>, JsonRejection>,
) -> Result<Json<LoweringJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: send {\"source\": \"<flow script>\", \"digest\": \"<sha256>\", \"edits\": [...]} or {\"document\": {\"schema_version\": 1, ...}}",
        )
    })?;
    let request = LowerRequest {
        source: data.source,
        digest: data.digest,
        document: data.document,
        edits: data.edits.into_iter().map(library_edit).collect(),
    };
    let limits = Limits::from_config(&state.config.flows);
    let mut lowered = lower_source(&request, &limits);
    if lowered.status != LowerStatus::Rejected
        && let Some(ir) = &lowered.ir
    {
        let document_errors = crate::flow_service::document_diagnostics(&state.store, org, ir)?;
        if !document_errors.is_empty() {
            if document_errors.iter().any(Diagnostic::is_error)
                && lowered.status == LowerStatus::Valid
            {
                lowered.status = LowerStatus::Invalid;
            }
            lowered.diagnostics.extend(document_errors);
        }
    }
    if lowered.status == LowerStatus::Rejected
        && let Some(issue) = lowered.issues.first()
    {
        match issue.code.as_str() {
            "base_digest_mismatch" => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "base_digest_mismatch",
                    issue.message.clone(),
                )
                .with_details(json!({
                    "current_digest": lowered.base_digest,
                })));
            }
            "unsupported_schema" => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "unsupported_schema",
                    issue.message.clone(),
                ));
            }
            "invalid_document" => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_document",
                    issue.message.clone(),
                ));
            }
            "invalid_request" => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    issue.message.clone(),
                ));
            }
            _ => {}
        }
    }
    Ok(Json(LoweringJson::from(lowered)))
}

#[doc = " One typed action of a simulated conversation: the step action, who performs it and the fields recorded."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulationActionData {
    #[doc = " Action id of the current step."]
    pub action: String,
    #[doc = " `agent` (default) or `attendant`."]
    #[serde(default)]
    pub actor: Option<String>,
    #[doc = " Field values recorded by the action, by field id of the current step."]
    #[serde(default)]
    pub fields: Option<Value>,
}

#[doc = " Explicit stop block: the trace stops there instead of running every action."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SimulationStopData {
    #[doc = " Step, decision or end id where the partial trace stops."]
    pub node: String,
}

#[doc = " Body of `POST /flows/authoring/simulate`: the draft source plus its digest and the bounded typed conversation."]
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = FlowSimulationData)]
pub struct SimulationData {
    #[doc = " Flow script text kept byte for byte."]
    pub source: String,
    #[doc = " SHA-256 of the exact source; a mismatch returns 409."]
    pub digest: String,
    #[doc = " Ordered user transitions, at most 50 per call."]
    #[serde(default)]
    pub actions: Vec<SimulationActionData>,
    #[doc = " Optional stop block that turns the trace into a partial one."]
    #[serde(default)]
    pub stop: Option<SimulationStopData>,
}

#[doc = " One effect returned as an intent, with the text already interpolated and nothing dispatched."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationEffectIntent)]
pub struct EffectIntentJson {
    #[doc = " Stable key of the effect in the transition."]
    pub key: String,
    #[doc = " Step or action node that declared the effect."]
    pub node: String,
    #[doc = " Zero-based position of the effect in the declaration."]
    pub index: usize,
    #[doc = " `message_to_customer`, `notify_whatsapp`, `forward` or `sync_calendar`."]
    pub kind: String,
    #[doc = " Resolved typed effect; its `kind` repeats the discriminator."]
    pub effect: Value,
}

impl From<flow_simulation::EffectIntent> for EffectIntentJson {
    fn from(intent: flow_simulation::EffectIntent) -> Self {
        let kind = intent.kind().to_owned();
        Self {
            key: intent.key,
            node: intent.node,
            index: intent.index,
            kind,
            effect: serde_json::to_value(&intent.effect).unwrap_or(Value::Null),
        }
    }
}

#[doc = " One typed entry of the simulated timeline."]
#[derive(Debug, Default, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationStep)]
pub struct SimulationStepJson {
    #[doc = " `step_entered`, `decision_resolved`, `action_executed`, `fields_filled`, `step_completed`, `effect_created`, `execution_completed` or `execution_failed`."]
    pub kind: String,
    #[doc = " Step, decision or end id the entry belongs to."]
    pub node: String,
    #[doc = " Action id, when the entry is an executed or completed action."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[doc = " `agent` or `attendant` that executed the action."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[doc = " Destination id the action or decision moved to."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    #[doc = " Result of the decision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<bool>,
    #[doc = " Fields recorded by the action, by field id."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<Value>,
    #[doc = " `true` when the action waited for another actor."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial: Option<bool>,
    #[doc = " Actors still awaited in the step."]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    #[doc = " Result text of the reached end."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[doc = " Why the execution failed."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[doc = " Whether the end also closes the service."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_service: Option<bool>,
    #[doc = " Effect intent of an `effect_created` entry."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effect: Option<EffectIntentJson>,
}

impl SimulationStepJson {
    fn at(kind: &str, node: String) -> Self {
        Self {
            kind: kind.to_owned(),
            node,
            ..Self::default()
        }
    }
}

impl From<flow_simulation::TimelineEntry> for SimulationStepJson {
    fn from(entry: flow_simulation::TimelineEntry) -> Self {
        use flow_simulation::TimelineEntry as Entry;
        match entry {
            Entry::StepEntered { step } => Self::at("step_entered", step),
            Entry::DecisionResolved {
                decision,
                result,
                destination,
            } => Self {
                kind: "decision_resolved".to_owned(),
                node: decision,
                destination: Some(destination),
                result: Some(result),
                ..Self::default()
            },
            Entry::ActionExecuted {
                step,
                action,
                actor,
                destination,
                partial,
                waiting,
            } => Self {
                kind: "action_executed".to_owned(),
                node: step,
                action: Some(action),
                actor: Some(actor.as_text().to_owned()),
                destination: Some(destination),
                partial: Some(partial),
                waiting: waiting
                    .iter()
                    .map(|actor| actor.as_text().to_owned())
                    .collect(),
                ..Self::default()
            },
            Entry::FieldsFilled { step, fields } => Self {
                kind: "fields_filled".to_owned(),
                node: step,
                fields: Some(Value::Object(fields)),
                ..Self::default()
            },
            Entry::StepCompleted { step, action } => Self {
                kind: "step_completed".to_owned(),
                node: step,
                action: Some(action),
                ..Self::default()
            },
            Entry::EffectCreated { effect } => Self {
                kind: "effect_created".to_owned(),
                node: effect.node.clone(),
                effect: Some(EffectIntentJson::from(effect)),
                ..Self::default()
            },
            Entry::ExecutionCompleted {
                end,
                outcome,
                ends_service,
            } => Self {
                kind: "execution_completed".to_owned(),
                node: end,
                outcome,
                ends_service: Some(ends_service),
                ..Self::default()
            },
            Entry::ExecutionFailed { node, reason } => Self {
                kind: "execution_failed".to_owned(),
                node,
                reason: Some(reason),
                ..Self::default()
            },
        }
    }
}

#[doc = " One required field that the current step still misses."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationMissingField)]
pub struct MissingFieldJson {
    #[doc = " Step that declares the field."]
    pub step: String,
    #[doc = " Field id."]
    pub field: String,
    #[doc = " Label the agent uses to ask for it."]
    pub label: String,
    #[doc = " `text`, `number`, `data`, `boolean`, `option` or `attachment`."]
    pub kind: String,
    #[doc = " Accepted options of an option field."]
    pub options: Vec<String>,
    #[doc = " Author help of the field."]
    pub help: Option<String>,
}

impl From<flow_simulation::MissingField> for MissingFieldJson {
    fn from(field: flow_simulation::MissingField) -> Self {
        Self {
            step: field.step,
            field: field.field,
            label: field.label,
            kind: field.kind.as_text().to_owned(),
            options: field.options,
            help: field.help,
        }
    }
}

#[doc = " One action the current step offers, with its actor and the fields it still misses."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationCandidate)]
pub struct CandidateActionJson {
    #[doc = " Action id."]
    pub id: String,
    #[doc = " Readable label."]
    pub label: String,
    #[doc = " `agent`, `attendant` or `null` for any actor of the step."]
    pub actor: Option<String>,
    #[doc = " Field ids the action requires."]
    pub requires: Vec<String>,
    #[doc = " Required fields still empty."]
    pub missing: Vec<String>,
}

impl From<flow_simulation::CandidateAction> for CandidateActionJson {
    fn from(candidate: flow_simulation::CandidateAction) -> Self {
        Self {
            id: candidate.id,
            label: candidate.label,
            actor: candidate.actor.map(|actor| actor.as_text().to_owned()),
            requires: candidate.requires,
            missing: candidate.missing,
        }
    }
}

#[doc = " Final state of the simulated execution, with the synthetic data it holds."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationState)]
pub struct SimulationStateJson {
    #[doc = " `active`, `completed`, `abandoned` or `failed`."]
    pub status: String,
    #[doc = " Current step, decision or end id."]
    pub node: String,
    #[doc = " `step`, `decision` or `end`."]
    pub node_kind: String,
    #[doc = " Actors still awaited in the current step."]
    pub waiting: Vec<String>,
    #[doc = " Result text when the execution completed."]
    pub result: Option<String>,
    #[doc = " Reason when the execution failed."]
    pub reason: Option<String>,
    #[doc = " Data recorded by the simulated actions, by step."]
    pub data: Value,
}

impl From<flow_simulation::SimulationState> for SimulationStateJson {
    fn from(state: flow_simulation::SimulationState) -> Self {
        Self {
            status: state.status.as_text().to_owned(),
            node: state.node,
            node_kind: state.node_kind,
            waiting: state
                .waiting
                .iter()
                .map(|actor| actor.as_text().to_owned())
                .collect(),
            result: state.result,
            reason: state.reason,
            data: Value::Object(state.data),
        }
    }
}

#[doc = " Typed failure of the simulated execution, such as a rule timeout or a decision cycle."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationFailure)]
pub struct SimulationFailureJson {
    #[doc = " Stable code: `rule_timeout`, `rule_limit`, `decision_cycle`, `decision_budget` or `execution_failed`."]
    pub code: String,
    #[doc = " Message of the engine that stopped the execution."]
    pub message: String,
}

#[doc = " Synthetic context used to interpolate `{case.id}` and `{client.peer}`; no real Case or conversation is read."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationContext)]
pub struct SimulationContextJson {
    #[doc = " Value interpolated for `{case.id}`, always synthetic."]
    pub case_id: String,
    #[doc = " Value interpolated for `{client.peer}`, always synthetic."]
    pub client_peer: String,
    #[doc = " Always `true`: the trace context is not production data."]
    pub synthetic: bool,
}

#[doc = " Outcome of the requested stop block: reached, still pending or outside the path the trace took."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulationStop)]
pub struct SimulationStopJson {
    #[doc = " Step, decision or end id the stop block named."]
    pub node: String,
    #[doc = " `reached`, `pending` or `outside_path`."]
    pub status: String,
    #[doc = " `step`, `decision` or `end` when the block was reached."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[doc = " Decision result when the block stopped on a decision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<bool>,
    #[doc = " Decision branch when the block stopped on a decision."]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
}

impl From<flow_simulation::SimulationStopResult> for SimulationStopJson {
    fn from(stop: flow_simulation::SimulationStopResult) -> Self {
        Self {
            node: stop.node,
            status: match stop.status {
                flow_simulation::SimulationStopStatus::Reached => "reached",
                flow_simulation::SimulationStopStatus::Pending => "pending",
                flow_simulation::SimulationStopStatus::OutsidePath => "outside_path",
            }
            .to_owned(),
            kind: stop.kind,
            result: stop.result,
            destination: stop.destination,
        }
    }
}

#[doc = " Revision-independent result of one bounded simulation: typed timeline, visited ids, missing data, candidate actions, synthesized output and effect intents."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = FlowSimulation)]
pub struct SimulationJson {
    #[doc = " Simulation contract version."]
    pub version: u32,
    #[doc = " SHA-256 of the exact source the trace ran against."]
    pub digest: String,
    #[doc = " `completed`, `failed`, `abandoned`, `waiting`, `paused` or `stopped`."]
    pub status: String,
    #[doc = " Typed entries in engine order."]
    pub timeline: Vec<SimulationStepJson>,
    #[doc = " Step, decision and end ids the trace reached, in order."]
    pub visited: Vec<String>,
    #[doc = " Required fields of the current step still empty."]
    pub missing: Vec<MissingFieldJson>,
    #[doc = " Actions of the current step."]
    pub candidates: Vec<CandidateActionJson>,
    #[doc = " Text of the most recent customer message the flow synthesized, interpolated with the synthetic trace context."]
    pub output: Option<String>,
    #[doc = " Every effect of the trace as an intent, in order."]
    pub effects: Vec<EffectIntentJson>,
    #[doc = " Number of user transitions applied."]
    pub transitions: usize,
    #[doc = " Present when the execution failed."]
    pub failure: Option<SimulationFailureJson>,
    #[doc = " Outcome of the requested stop block, when the request had one."]
    pub stop: Option<SimulationStopJson>,
    #[doc = " Synthetic context used to interpolate `{case.id}` and `{client.peer}`."]
    pub context: SimulationContextJson,
    #[doc = " Final state of the simulated execution."]
    pub state: SimulationStateJson,
}

impl From<flow_simulation::Simulation> for SimulationJson {
    fn from(simulation: flow_simulation::Simulation) -> Self {
        Self {
            version: simulation.version,
            digest: simulation.digest,
            status: status_text(&simulation.status).to_owned(),
            timeline: simulation
                .timeline
                .into_iter()
                .map(SimulationStepJson::from)
                .collect(),
            visited: simulation.visited,
            missing: simulation
                .missing
                .into_iter()
                .map(MissingFieldJson::from)
                .collect(),
            candidates: simulation
                .candidates
                .into_iter()
                .map(CandidateActionJson::from)
                .collect(),
            output: simulation.output,
            effects: simulation
                .effects
                .into_iter()
                .map(EffectIntentJson::from)
                .collect(),
            transitions: simulation.transitions,
            failure: simulation.failure.map(|failure| SimulationFailureJson {
                code: failure.code,
                message: failure.message,
            }),
            stop: simulation.stop.map(SimulationStopJson::from),
            context: SimulationContextJson {
                case_id: simulation.context.case_id,
                client_peer: simulation.context.client_peer,
                synthetic: simulation.context.synthetic,
            },
            state: SimulationStateJson::from(simulation.state),
        }
    }
}

fn status_text(status: &flow_simulation::SimulationStatus) -> &'static str {
    match status {
        flow_simulation::SimulationStatus::Completed => "completed",
        flow_simulation::SimulationStatus::Failed => "failed",
        flow_simulation::SimulationStatus::Abandoned => "abandoned",
        flow_simulation::SimulationStatus::Waiting => "waiting",
        flow_simulation::SimulationStatus::Paused => "paused",
        flow_simulation::SimulationStatus::Stopped => "stopped",
    }
}

fn simulation_action(
    data: SimulationActionData,
) -> Result<flow_simulation::SimulationAction, ApiError> {
    let actor = match data.actor.as_deref() {
        None => None,
        Some(text) => Some(
            ActionActor::from_text(text)
                .map_err(|error| ApiError::validation("actor", error.to_string()))?,
        ),
    };
    let fields = match data.fields {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(fields)) => fields,
        Some(_) => {
            return Err(ApiError::validation(
                "fields",
                "send an object from field id to typed value",
            ));
        }
    };
    Ok(flow_simulation::SimulationAction {
        action: data.action,
        actor,
        fields,
    })
}

fn simulation_error(error: flow_simulation::SimulationError) -> ApiError {
    match &error {
        flow_simulation::SimulationError::DigestMismatch { current, .. } => ApiError::new(
            StatusCode::CONFLICT,
            "base_digest_mismatch",
            error.message(),
        )
        .with_details(json!({ "current_digest": current })),
        flow_simulation::SimulationError::InvalidSource { diagnostics } => {
            ApiError::new(StatusCode::BAD_REQUEST, "invalid_source", error.message())
                .with_details(json!({ "diagnostics": diagnostics }))
        }
        flow_simulation::SimulationError::TooManyTransitions { requested, limit } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "too_many_transitions",
            error.message(),
        )
        .with_details(json!({ "requested": requested, "limit": limit })),
        flow_simulation::SimulationError::StepBudgetExceeded { limit, node } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "step_budget_exceeded",
            error.message(),
        )
        .with_details(json!({ "node": node, "limit": limit })),
        flow_simulation::SimulationError::DataBudgetExceeded { limit } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "data_budget_exceeded",
            error.message(),
        )
        .with_details(json!({ "limit": limit })),
        flow_simulation::SimulationError::OutputBudgetExceeded { limit } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "output_budget_exceeded",
            error.message(),
        )
        .with_details(json!({ "limit": limit })),
        flow_simulation::SimulationError::TimeBudgetExceeded { limit_ms } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "time_budget_exceeded",
            error.message(),
        )
        .with_details(json!({ "limit_ms": limit_ms })),
        flow_simulation::SimulationError::UnknownStop { node } => {
            ApiError::new(StatusCode::BAD_REQUEST, "unknown_stop", error.message())
                .with_details(json!({ "node": node }))
        }
        _ => ApiError::new(StatusCode::BAD_REQUEST, error.code(), error.message()),
    }
}

#[doc = " `POST /flows/authoring/simulate`: runs a bounded typed conversation against the draft source and returns a revision-independent trace with the synthetic context it interpolated. It writes nothing: no Case, queue, effect or delivery state changes, and the synchronous work runs off the HTTP executor under a bounded admission."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/flows/authoring/simulate",
    tag = "flows",
    operation_id = "flows_authoring_simulate",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
    ),
    request_body = SimulationData,
    responses(
        (status = 200, description = "Revision-independent trace with typed timeline, visited ids, missing data, candidate actions, synthesized output, effect intents, stop outcome and synthetic context; it writes nothing", body = SimulationJson),
        (status = 400, description = "Unknown field, invalid actor, unknown stop or a source that does not compile", body = crate::error::ErrorResponse),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 409, description = "The supplied digest does not match the source", body = crate::error::ErrorResponse),
        (status = 422, description = "Transition, node, data, output or total time budget crossed", body = crate::error::ErrorResponse),
        (status = 429, description = "The per-server simulation admission is full", body = crate::error::ErrorResponse),
    )
)]
pub async fn simulate(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<SimulationData>, JsonRejection>,
) -> Result<Json<SimulationJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: send {\"source\": \"<flow script>\", \"digest\": \"<sha256>\", \"actions\": [...]}",
        )
    })?;
    let actions = data
        .actions
        .into_iter()
        .map(simulation_action)
        .collect::<Result<Vec<_>, ApiError>>()?;
    let request = flow_simulation::SimulationRequest {
        source: data.source,
        digest: data.digest,
        actions,
        stop: data
            .stop
            .map(|stop| flow_simulation::SimulationStop { node: stop.node }),
    };
    let options = flow_simulation::SimulationOptions::from_config(&state.config.flows);
    let admission = state.simulation_admission();
    let _permit = admission.try_acquire_owned().map_err(|_| {
        ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "simulation_busy",
            "another simulation is already running on this server; retry when it finishes",
        )
    })?;
    let simulation =
        tokio::task::spawn_blocking(move || flow_simulation::simulate(&request, &options))
            .await
            .map_err(|error| {
                tracing::error!(%error, "the simulation worker did not finish");
                ApiError::internal()
            })?
            .map_err(simulation_error)?;
    Ok(Json(SimulationJson::from(simulation)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_flows::authoring::project as project_source;
    use serde_json::json;

    const SOURCE: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to schedule a visit.",
        not_when = "The customer only wants the price.",
        examples = ["I want to schedule a visit"],
    ),
)

step(
    id = "collect",
    name = "Collect the data",
    fields = [
        field("address", "Full address", kind = "text", required = True),
    ],
    actions = [
        action("confirm", "Confirmed", requires = ["address"], goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

    #[test]
    fn response_matches_the_library_projection_json() {
        for source in [
            SOURCE.to_owned(),
            "flow(id = \"broken\")\n".to_owned(),
            "a".repeat(32_769),
        ] {
            let library = project_source(&source, &Limits::default());
            let expected = serde_json::to_value(&library).expect("library JSON");
            let response =
                serde_json::to_value(ProjectionJson::from(library)).expect("response JSON");
            assert_eq!(response, expected);
        }
    }

    #[test]
    fn response_keeps_source_digest_and_null_ir_when_invalid() {
        let source = "flow(\n    id = \"broken\",\n    name = ,\n)\n";
        let library = project_source(source, &Limits::default());
        let response = serde_json::to_value(ProjectionJson::from(library)).expect("JSON");
        assert_eq!(response["source"], json!(source));
        assert!(response["ir"].is_null());
        assert_eq!(response["status"], "invalid");
    }
}
