use axum::Json;
use axum::Router;
use axum::extract::{Path, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::routing::{get, post};
use poph_store::DepartmentInvite;
use poph_types::{DepartmentId, DepartmentInviteId, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

use super::audit;
use super::members::{ActorVisibility, Authority, visibility_of};
use super::orgs::OrgPath;

const LIMIT_ACTOR_ID: usize = 200;

#[derive(Debug, Deserialize)]
pub struct DepartmentPath {
    org_id: String,
    department_id: String,
}

#[derive(Debug, Deserialize)]
pub struct InvitePath {
    org_id: String,
    invite_id: String,
}

#[derive(Debug, Deserialize)]
pub struct DepartmentInvitePath {
    org_id: String,
    department_id: String,
    invite_id: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = DepartmentInviteBody)]
pub struct BodyCreateInvite {
    actor_id: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DepartmentInviteJson)]
pub struct InviteJson {
    id: String,
    department_id: String,
    department_name: String,
    actor_id: String,
    invited_by: String,
    created_at: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DepartmentInviteListJson)]
pub struct InviteListJson {
    invites: Vec<InviteJson>,
}

impl From<DepartmentInvite> for InviteJson {
    fn from(invite: DepartmentInvite) -> Self {
        Self {
            id: invite.id.to_string(),
            department_id: invite.department_id.to_string(),
            department_name: invite.department_name,
            actor_id: invite.actor_id,
            invited_by: invite.invited_by,
            created_at: invite.created_at,
        }
    }
}

fn require_manager(visibility: &ActorVisibility) -> Result<(), ApiError> {
    if visibility.authority == Authority::Manager {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "only a manager handles the invites of a department",
    ))
}

fn owns(invite: &DepartmentInvite, identity: &Identity) -> bool {
    invite.actor_id == identity.actor_id()
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/department-invites", tag="department-invites", operation_id="department_invites_mine", security(("bearer"=[])), params(("org_id"=String, Path)), responses((status=200, description="Pending invites of the current actor", body=InviteListJson), (status=403, description="Identity of another org", body=crate::error::ErrorResponse)))]
pub(crate) async fn list_mine(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
) -> Result<Json<InviteListJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let invites = e
        .store
        .department_invites()
        .for_actor(org, &ident.actor_id())?;
    Ok(Json(InviteListJson {
        invites: invites.into_iter().map(InviteJson::from).collect(),
    }))
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/departments/{department_id}/invites", tag="department-invites", operation_id="department_invites_list", security(("bearer"=[])), params(("org_id"=String, Path), ("department_id"=String, Path)), responses((status=200, description="Pending invites of the department", body=InviteListJson), (status=403, description="Identity does not manage the department or belongs to another org", body=crate::error::ErrorResponse), (status=404, description="Department not found in the org", body=crate::error::ErrorResponse)))]
pub(crate) async fn list_department(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<DepartmentPath>,
) -> Result<Json<InviteListJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_manager(&visibility)?;
    let department = parse_path_id::<DepartmentId>(&c.department_id)?;
    e.store.departments().get(org, department)?;
    let invites = e
        .store
        .department_invites()
        .for_department(org, department)?;
    Ok(Json(InviteListJson {
        invites: invites.into_iter().map(InviteJson::from).collect(),
    }))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/departments/{department_id}/invites", tag="department-invites", operation_id="department_invites_create", security(("bearer"=[])), params(("org_id"=String, Path), ("department_id"=String, Path)), request_body=BodyCreateInvite, responses((status=201, description="Invite created", body=InviteJson), (status=400, description="Invalid body or actor id", body=crate::error::ErrorResponse), (status=403, description="Identity does not manage the department or belongs to another org", body=crate::error::ErrorResponse), (status=404, description="Department not found in the org", body=crate::error::ErrorResponse), (status=409, description="The actor already has a pending invite or is already a member", body=crate::error::ErrorResponse)))]
pub(crate) async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<DepartmentPath>,
    body: Result<Json<BodyCreateInvite>, JsonRejection>,
) -> Result<(StatusCode, Json<InviteJson>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_manager(&visibility)?;
    let department = parse_path_id::<DepartmentId>(&c.department_id)?;
    let Json(data) =
        body.map_err(|_| ApiError::invalid("invalid JSON body: use {\"actor_id\": \"user:...\"}"))?;
    let actor = data.actor_id.trim();
    if actor.is_empty() || actor.chars().count() > LIMIT_ACTOR_ID {
        return Err(ApiError::validation(
            "actor_id",
            format!("provide 1 to {LIMIT_ACTOR_ID} characters"),
        ));
    }
    let invite = e
        .store
        .department_invites()
        .create(org, department, actor, &ident.actor_id())?;
    audit::register(
        &e,
        &ident,
        Some(org),
        "create",
        "department invite",
        invite.id.to_string(),
    )?;
    Ok((StatusCode::CREATED, Json(InviteJson::from(invite))))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/department-invites/{invite_id}/accept", tag="department-invites", operation_id="department_invites_accept", security(("bearer"=[])), params(("org_id"=String, Path), ("invite_id"=String, Path)), responses((status=200, description="Invite accepted and membership created", body=InviteJson), (status=403, description="The identity was not invited or belongs to another org", body=crate::error::ErrorResponse), (status=404, description="Invite not found in the org", body=crate::error::ErrorResponse)))]
pub(crate) async fn accept(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InvitePath>,
) -> Result<Json<InviteJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<DepartmentInviteId>(&c.invite_id)?;
    let invite = e
        .store
        .department_invites()
        .find(org, id)?
        .ok_or_else(|| ApiError::not_found("department invite", &id.to_string()))?;
    if !owns(&invite, &ident) {
        return Err(ApiError::forbidden(
            "only the invited actor accepts this invite",
        ));
    }
    e.store.department_invites().accept(org, &invite)?;
    audit::register(
        &e,
        &ident,
        Some(org),
        "accept",
        "department invite",
        invite.id.to_string(),
    )?;
    Ok(Json(InviteJson::from(invite)))
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/department-invites/{invite_id}/decline", tag="department-invites", operation_id="department_invites_decline", security(("bearer"=[])), params(("org_id"=String, Path), ("invite_id"=String, Path)), responses((status=200, description="Invite declined and removed", body=Value), (status=403, description="The identity was not invited or belongs to another org", body=crate::error::ErrorResponse), (status=404, description="Invite not found in the org", body=crate::error::ErrorResponse)))]
pub(crate) async fn decline(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<InvitePath>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<DepartmentInviteId>(&c.invite_id)?;
    let invite = e
        .store
        .department_invites()
        .find(org, id)?
        .ok_or_else(|| ApiError::not_found("department invite", &id.to_string()))?;
    if !owns(&invite, &ident) {
        return Err(ApiError::forbidden(
            "only the invited actor declines this invite",
        ));
    }
    e.store.department_invites().decline(org, id)?;
    audit::register(
        &e,
        &ident,
        Some(org),
        "decline",
        "department invite",
        id.to_string(),
    )?;
    Ok(Json(json!({ "id": id.to_string(), "declined": true })))
}

#[utoipa::path(delete, path="/admin/v1/orgs/{org_id}/departments/{department_id}/invites/{invite_id}", tag="department-invites", operation_id="department_invites_revoke", security(("bearer"=[])), params(("org_id"=String, Path), ("department_id"=String, Path), ("invite_id"=String, Path)), responses((status=204, description="Invite revoked"), (status=403, description="Identity does not manage the department or belongs to another org", body=crate::error::ErrorResponse), (status=404, description="Department or invite not found in the org", body=crate::error::ErrorResponse)))]
pub(crate) async fn revoke(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<DepartmentInvitePath>,
) -> Result<StatusCode, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_manager(&visibility)?;
    let department = parse_path_id::<DepartmentId>(&c.department_id)?;
    e.store.departments().get(org, department)?;
    let id = parse_path_id::<DepartmentInviteId>(&c.invite_id)?;
    e.store.department_invites().revoke(org, department, id)?;
    audit::register(
        &e,
        &ident,
        Some(org),
        "revoke",
        "department invite",
        id.to_string(),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/orgs/{org_id}/department-invites", get(list_mine))
        .route(
            "/admin/v1/orgs/{org_id}/department-invites/{invite_id}/accept",
            post(accept),
        )
        .route(
            "/admin/v1/orgs/{org_id}/department-invites/{invite_id}/decline",
            post(decline),
        )
        .route(
            "/admin/v1/orgs/{org_id}/departments/{department_id}/invites",
            get(list_department).post(create),
        )
        .route(
            "/admin/v1/orgs/{org_id}/departments/{department_id}/invites/{invite_id}",
            axum::routing::delete(revoke),
        )
}
