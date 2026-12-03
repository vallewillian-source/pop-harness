use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::auth::Identity;
use crate::cluster;
use crate::error::ApiError;
use crate::state::ServerState;

#[utoipa::path(
    post,
    operation_id = "reload_cluster",
    path = "/admin/v1/cluster/reload",
    tag = "cluster",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Map reloaded: fingerprint before and after, summary of both maps and what changed (orgs that switched instance, instances added and removed)", body = Value),
        (status = 400, description = "invalid cluster.toml: the previous map stays in use (detail in `details.problemas`)", body = crate::error::ErrorResponse),
        (status = 403, description = "org token (the reload requires a global token)", body = crate::error::ErrorResponse)
    )
)]
pub async fn reload(
    State(state): State<ServerState>,
    ident: Identity,
) -> Result<Json<Value>, ApiError> {
    ident.require_global()?;
    match cluster::reload(&state) {
        Ok(report) => Ok(Json(
            serde_json::to_value(report).unwrap_or_else(|_| json!({})),
        )),
        Err(error) => {
            let problem = error.problems();
            let first = problem
                .first()
                .cloned()
                .unwrap_or_else(|| error.to_string());
            Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "invalid_cluster",
                format!("invalid cluster.toml: {first}"),
            )
            .with_details(json!({
                "file": state.cluster().path.display().to_string(),
                "problems": problem,
            })))
        }
    }
}
