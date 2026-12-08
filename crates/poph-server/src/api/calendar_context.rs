#![doc = "Read-only context the private calendar service resolves for one Case: the owning agent, the human assignee of the conversation when one is verifiable, the effect sequence in the Case history and the organization agent catalog."]
#![doc = ""]
#![doc = "Both routes are `GET` and carry no body. They authenticate with the external token of the organization (there is no organization in the path) and require the service scope `poph:calendar-context`, issued by pop-auth and mapped to this audience. A token without a mapped organization, without the scope or of another organization answers `403`; a missing or invalid token answers `401`."]
#![doc = ""]
#![doc = "`GET /v1/internal/calendars/context/{case_id}?effect_id=…` answers `404` for an unknown case, an unknown effect and an effect of another case or organization, so the caller cannot tell an effect of another organization from one that does not exist. The sequence is the highest `case_events.seq` of the Case that carries the effect key, and `0` while no event carries it."]
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use poph_types::{EffectId, RecordId};
use serde::{Deserialize, Serialize};

use super::authz::calendar_org;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/v1/internal/calendars/context/{case_id}", get(context))
        .route("/v1/internal/calendars/agents", get(agents))
}

#[derive(Debug, Deserialize)]
pub struct ContextQuery {
    effect_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct EffectJson {
    id: String,
    key: String,
    sequence: i64,
    kind: String,
}

#[derive(Debug, Serialize)]
pub struct HumanAssigneeJson {
    actor_id: String,
}

#[derive(Debug, Serialize)]
pub struct ContextJson {
    org_id: String,
    case_id: String,
    agent_id: String,
    effect: EffectJson,
    human_assignee: Option<HumanAssigneeJson>,
}

#[derive(Debug, Serialize)]
pub struct AgentJson {
    id: String,
    name: String,
}

#[derive(Debug, Serialize)]
pub struct AgentsJson {
    agents: Vec<AgentJson>,
}

pub async fn context(
    State(state): State<ServerState>,
    identity: Identity,
    Path(case_id): Path<String>,
    Query(query): Query<ContextQuery>,
) -> Result<Json<ContextJson>, ApiError> {
    let org = calendar_org(&identity)?;
    let case = parse_path_id::<RecordId>(&case_id)?;
    let raw_effect = query
        .effect_id
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| ApiError::validation("effect_id", "provide the id of the effect"))?;
    let effect_id = raw_effect
        .parse::<EffectId>()
        .map_err(|error| ApiError::invalid_id("flow effect", raw_effect, error.to_string()))?;
    let case = state.store.cases().get(org, case)?;
    let effect = state.store.effects().get(org, effect_id)?;
    if effect.case_id != case.id {
        return Err(ApiError::not_found("effect", &effect.id.to_string()));
    }
    let sequence = state
        .store
        .cases()
        .effect_sequence(org, case.id, &effect.key)?;
    let human_assignee = match case.conversation_id {
        Some(conversation) => state
            .store
            .conversations()
            .assignments(org, &[conversation])?
            .get(&conversation)
            .and_then(|assignment| assignment.assignee_id.as_deref())
            .map(human_assignee),
        None => None,
    };
    Ok(Json(ContextJson {
        org_id: org.to_string(),
        case_id: case.id.to_string(),
        agent_id: case.agent_id.to_string(),
        effect: EffectJson {
            id: effect.id.to_string(),
            key: effect.key,
            sequence,
            kind: effect.kind,
        },
        human_assignee,
    }))
}

pub async fn agents(
    State(state): State<ServerState>,
    identity: Identity,
) -> Result<Json<AgentsJson>, ApiError> {
    let org = calendar_org(&identity)?;
    let agents: Vec<AgentJson> = state
        .store
        .agents()
        .catalog(org)?
        .into_iter()
        .map(|(id, name)| AgentJson {
            id: id.to_string(),
            name,
        })
        .collect();
    Ok(Json(AgentsJson { agents }))
}

fn human_assignee(raw: &str) -> HumanAssigneeJson {
    let actor_id = if raw.starts_with("user:") {
        raw.to_owned()
    } else {
        format!("user:{raw}")
    };
    HumanAssigneeJson { actor_id }
}
