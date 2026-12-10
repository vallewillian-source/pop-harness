use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
};
use poph_flows::authoring::{
    EditOp, LowerEdit, LowerIssue, LowerRequest, LowerStatus, Lowered,
    Projection as FlowProjection, SemanticEquality, SourceSpan, lower as lower_source,
    project as project_source,
};
use poph_flows::compiler::Limits;
use poph_types::OrgId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
    let projection = project_source(&data.source, &limits);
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
    let lowered = lower_source(&request, &limits);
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
