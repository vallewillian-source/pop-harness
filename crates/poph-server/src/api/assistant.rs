use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use poph_agent::turn::client_tools::{ClientError, Outcome, UiResult, apply_ui_result};
use poph_types::TurnId;
use serde::Deserialize;
use serde_json::Value;

use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new().route(
        "/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/ui-results",
        post(ui_results),
    )
}

#[derive(Debug, Deserialize)]
pub struct TurnPath {
    org_id: String,
    turn_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiResultBody {
    call_id: String,
    outcome: String,
    snapshot_diff: Option<String>,
    error: Option<Value>,
}

fn outcome(raw: &str) -> Result<Outcome, ApiError> {
    match raw {
        "ok" => Ok(Outcome::Ok),
        "unavailable" => Ok(Outcome::Unavailable),
        "stale" => Ok(Outcome::Stale),
        "refused" => Ok(Outcome::Refused),
        "timeout" => Ok(Outcome::Timeout),
        _ => Err(ApiError::validation(
            "outcome",
            "use ok, unavailable, stale, refused or timeout",
        )),
    }
}

fn client_error(error: ClientError) -> ApiError {
    match error {
        ClientError::UnknownCall => ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "unknown_ui_call",
            "the `call_id` is unknown or already timed out",
        ),
        ClientError::TurnEnded => ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "turn_ended",
            "the turn has already ended",
        ),
        ClientError::LimitExceeded => ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "call_limit_exceeded",
            "the turn has already reached its client call limit",
        ),
    }
}

pub async fn ui_results(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<TurnPath>,
    body: Result<Json<UiResultBody>, JsonRejection>,
) -> Result<Json<UiResult>, ApiError> {
    let org = parse_path_id(&path.org_id)?;
    identity.require_org(org)?;
    let turn = path
        .turn_id
        .parse::<TurnId>()
        .map_err(|_| ApiError::validation("turn_id", "provide a turn id"))?;
    state.store.turns().get(org, turn)?;
    let Json(body) = body.map_err(|_| {
        ApiError::validation(
            "body",
            "send a JSON object with call_id, outcome and snapshot_diff",
        )
    })?;
    let result = apply_ui_result(
        turn,
        &body.call_id,
        outcome(&body.outcome)?,
        body.snapshot_diff,
    )
    .map_err(client_error)?;
    let _ = body.error;
    Ok(Json(result))
}
