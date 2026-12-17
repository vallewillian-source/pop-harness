use super::{ListJson, if_match_version};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::HeaderMap,
};
use poph_store::Flow;
use poph_types::{AgentId, FlowId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

#[derive(Deserialize)]
pub struct AgentPath {
    org_id: String,
    agent_id: String,
}

#[doc = " `PUT` body: the whole list of agent flows."]
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = AgentFlowsData)]
pub struct FlowAgentData {
    #[doc = " Flow ids the agent may use. Anything not in the list is removed; at most 20."]
    flow_ids: Vec<String>,
}

fn flow_json(f: &Flow) -> Value {
    json!({
        "id": f.id.to_string(),
        "slug": f.slug,
        "name": f.name,
        "status": f.status.as_text(),
    })
}

#[utoipa::path(operation_id = "agent_flows_list", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/flows",tag="agents",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Flows granted to the agent, in slug order",body=ListJson<Value>),(status=404,description="Agent not found in this org",body=crate::error::ErrorResponse)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    let items: Vec<Value> = e
        .store
        .flows()
        .list_from_agent(org, agent_id)?
        .iter()
        .map(flow_json)
        .collect();
    Ok(Json(ListJson {
        items,
        next_cursor: None,
    }))
}

#[utoipa::path(operation_id = "agent_flows_replace", put,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/flows",tag="agents",params(("org_id"=String,Path),("agent_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=FlowAgentData,responses((status=200,description="Agent flow list replaced: what came in, what went out and the new agent version",body=Value),(status=404,description="Agent or flow not found in this org",body=crate::error::ErrorResponse),(status=409,description="More than 20 flows per agent (max_flows_per_agent)",body=crate::error::ErrorResponse),(status=412,description="If-Match differs from the current agent version",body=crate::error::ErrorResponse),(status=428,description="Missing If-Match",body=crate::error::ErrorResponse)))]
pub async fn replace(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<AgentPath>,
    h: HeaderMap,
    body: Result<Json<FlowAgentData>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let version = if_match_version(&h, "agent")?;
    let Json(d) =
        body.map_err(|_| ApiError::invalid("invalid JSON body: use {\"flow_ids\": [flow ids]}"))?;
    let ids = d
        .flow_ids
        .iter()
        .map(|text| parse_path_id::<FlowId>(text))
        .collect::<Result<Vec<FlowId>, _>>()?;
    super::integrations::reject_reserved_agent(&e.store, org, agent_id)?;
    let before = e.store.flows().list_from_agent(org, agent_id)?;
    e.store.flows().replace_list(org, agent_id, version, &ids)?;
    let after = e.store.flows().list_from_agent(org, agent_id)?;
    let of_before: Vec<String> = before.iter().map(|f| f.id.to_string()).collect();
    let of_after: Vec<String> = after.iter().map(|f| f.id.to_string()).collect();
    let add: Vec<Value> = after
        .iter()
        .filter(|f| !of_before.contains(&f.id.to_string()))
        .map(flow_json)
        .collect();
    let withdraw: Vec<Value> = before
        .iter()
        .filter(|f| !of_after.contains(&f.id.to_string()))
        .map(flow_json)
        .collect();
    let new_version = e.store.agents().get(org, agent_id)?.version;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "agent_flows_update",
        "agent",
        agent_id.to_string(),
    )?;
    Ok(Json(json!({
        "agent_id": agent_id.to_string(),
        "version": new_version,
        "added": add,
        "removed": withdraw,
    })))
}
