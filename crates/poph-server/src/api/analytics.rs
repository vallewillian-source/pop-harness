use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use poph_types::OrgId;

use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[derive(Deserialize)]
pub struct OrgPath {
    org_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct SummaryQuery {
    from: Option<String>,
    to: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct NodeCountJson {
    pub node_id: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OperationalSummaryJson {
    pub open_cases: u64,
    pub closed_cases: u64,
    pub open_conversations: u64,
    pub avg_resolution_ms: Option<f64>,
    pub active_flow_nodes: Vec<NodeCountJson>,
}

#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/analytics/operational-summary",
    tag = "analytics",
    operation_id = "analytics_summary_operational",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path),
        ("from" = i64, Query, description = "Start of the window, in milliseconds since 1970"),
        ("to" = i64, Query, description = "End of the window (exclusive), in milliseconds since 1970"),
    ),
    responses(
        (status = 200, description = "Counters and active executions per node", body = OperationalSummaryJson),
        (status = 422, description = "`from` or `to` missing or invalid, or `from` not before `to`", body = crate::error::ErrorResponse),
        (status = 404, description = "Org does not exist", body = crate::error::ErrorResponse),
    )
)]
pub async fn operational_summary(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<OperationalSummaryJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let from = parse_milliseconds("from", query.from.as_deref())?;
    let to = parse_milliseconds("to", query.to.as_deref())?;
    if from >= to {
        return Err(invalid_field("from", "from must be before to."));
    }
    state.store.orgs().get(org)?;
    let summary = state.store.analytics().operational_summary(org, from, to)?;
    Ok(Json(OperationalSummaryJson {
        open_cases: summary.open_fichas,
        closed_cases: summary.closed_fichas,
        open_conversations: summary.open_conversations,
        avg_resolution_ms: summary.avg_resolution_ms,
        active_flow_nodes: summary
            .active_flow_nodes
            .into_iter()
            .map(|node| NodeCountJson {
                node_id: node.node_id,
                count: node.count,
            })
            .collect(),
    }))
}

fn parse_milliseconds(field: &'static str, value: Option<&str>) -> Result<i64, ApiError> {
    let text = value.ok_or_else(|| invalid_field(field, "Field required"))?;
    text.trim()
        .parse::<i64>()
        .map_err(|_| invalid_field(field, "Input should be a valid integer"))
}

fn invalid_field(field: &'static str, reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({ "field": field, "reason": reason }))
}
