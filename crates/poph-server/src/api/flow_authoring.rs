use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
};
use poph_flows::authoring::{Projection as FlowProjection, project as project_source};
use poph_flows::compiler::Limits;
use poph_types::OrgId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
