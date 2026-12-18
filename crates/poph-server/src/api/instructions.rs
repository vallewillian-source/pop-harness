use super::{ListJson, if_match_version};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use poph_store::Instructions;
use poph_types::{AgentId, OrgId, StructuredInstructions};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

#[derive(Deserialize)]
pub struct PathParams {
    org_id: String,
    agent_id: String,
}
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Data {
    structured: Option<Value>,
    markdown: Option<String>,
}

fn ids(c: PathParams, ident: &Identity) -> Result<(OrgId, AgentId), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    Ok((org, parse_path_id::<AgentId>(&c.agent_id)?))
}
fn instructions_json(i: &Instructions) -> Value {
    json!({"agent_id":i.agent_id.to_string(),"org_id":i.org_id.to_string(),
        "structured":serde_json::from_str::<Value>(&i.structured_json).unwrap_or(json!(i.structured_json)),
        "markdown":poph_agent::composer::effective_instructions_text(i),"derived_from_json":i.derived_from_json,"version":i.version,
        "created_at":i.created_at,"updated_at":i.updated_at})
}
fn existing(e: &ServerState, org: OrgId, id: AgentId) -> Result<Option<Instructions>, ApiError> {
    match e.store.instructions().get(org, id) {
        Ok(i) => Ok(Some(i)),
        Err(poph_store::StoreError::Domain(poph_types::DomainError::NotFound { .. })) => Ok(None),
        Err(error) => Err(error.into()),
    }
}
#[utoipa::path(operation_id = "instructions_list", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions",tag="instructions",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Agent instructions",body=ListJson<Value>)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, id)?;
    let items = existing(&e, org, id)?
        .iter()
        .map(instructions_json)
        .collect();
    Ok(Json(ListJson {
        items,
        next_cursor: None,
    }))
}
#[utoipa::path(operation_id = "instructions_show", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current",tag="instructions",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Instructions",body=Value)))]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, id)?;
    Ok(Json(instructions_json(
        &e.store.instructions().get(org, id)?,
    )))
}
fn prepare(
    e: &ServerState,
    org: OrgId,
    id: AgentId,
    d: Data,
) -> Result<(String, String, bool), ApiError> {
    match (d.structured, d.markdown) {
        (Some(value), None) => {
            let data = StructuredInstructions::from_tolerant_json(&value.to_string())
                .map_err(|err| ApiError::validation("structured", err.to_string()))?;
            e.config
                .validate_agent_instructions(org, &data)
                .map_err(|err| ApiError::validation("structured", err.to_string()))?;
            Ok((
                data.to_json(),
                poph_agent::compose_secure_instructions(&data),
                true,
            ))
        }
        (None, Some(markdown)) => {
            let structured =
                existing(e, org, id)?.map_or_else(|| "{}".to_owned(), |i| i.structured_json);
            Ok((structured, markdown, false))
        }
        _ => Err(ApiError::invalid(
            "provide structured or markdown, exclusively",
        )),
    }
}
async fn write(
    e: ServerState,
    ident: Identity,
    c: PathParams,
    d: Data,
    version: u64,
    action: &str,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, id)?;
    let (structured, markdown, derived) = prepare(&e, org, id, d)?;
    let i = e
        .store
        .instructions()
        .save(org, id, version, &structured, &markdown, derived)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        action,
        "agent_instructions",
        id.to_string(),
    )?;
    Ok(Json(instructions_json(&i)))
}
#[utoipa::path(operation_id = "instructions_create", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions",tag="instructions",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),request_body=Data,responses((status=201,description="Created",body=Value)))]
pub async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    body: Result<Json<Data>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid instructions JSON body"))?;
    Ok((
        StatusCode::CREATED,
        write(e, ident, c, d, 0, "create").await?,
    ))
}
#[utoipa::path(operation_id = "instructions_update", patch,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current",tag="instructions",params(("org_id"=String,Path),("agent_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=Data,responses((status=200,description="Changed",body=Value),(status=412,description="Conflict",body=crate::error::ErrorResponse)))]
pub async fn update(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    h: HeaderMap,
    body: Result<Json<Data>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let version = if_match_version(&h, "instructions")?;
    if version == 0 {
        return Err(ApiError::invalid(
            "PATCH requires a version greater than zero",
        ));
    }
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid instructions JSON body"))?;
    write(e, ident, c, d, version, "update").await
}
#[utoipa::path(operation_id = "instructions_delete", delete,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current",tag="instructions",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Deleted",body=Value)))]
pub async fn delete(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
) -> Result<Json<Value>, ApiError> {
    let (org, id) = ids(c, &ident)?;
    super::integrations::reject_reserved_agent(&e.store, org, id)?;
    e.store.instructions().delete(org, id)?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "delete",
        "agent_instructions",
        id.to_string(),
    )?;
    Ok(Json(json!({"removed":true,"agent_id":id.to_string()})))
}
