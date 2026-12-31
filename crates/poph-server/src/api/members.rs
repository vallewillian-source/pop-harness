//! Members and department memberships of the organization, used by inbox visibility and assignment.
//!
//! `GET /admin/v1/orgs/{org_id}/members` lists every department with the actors that belong to it, and
//! `PUT /admin/v1/orgs/{org_id}/departments/{department_id}/members` replaces the composition of one
//! department. The same membership table decides what an `operator` sees: their departments plus the
//! conversations assigned to them. `manager`, `admin` and `owner` see the whole organization, and
//! `viewer` reads without writing.
//!
//! The router below also mounts `POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/assign`
//! from `conversations`, the only extension point the composition root leaves open for this module.
use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State, rejection::JsonRejection};
use axum::routing::{get, post, put};
use poph_store::{ConversationVisibility, ViewerScope};
use poph_types::config::AuthLevel;
use poph_types::{DepartmentId, OrgId};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

use super::internal_chat::{display_names, remember_own_name};
use super::orgs::OrgPath;
use super::{ListJson, PageQuery, next_cursor};

pub const LIMIT_ACTOR_ID: usize = 200;
pub const LIMIT_DEPARTMENT_MEMBERS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Authority {
    Viewer,
    Operator,
    Manager,
}

#[derive(Debug, Clone)]
pub(crate) struct ActorVisibility {
    pub authority: Authority,
    pub actor_id: String,
    pub person: Option<String>,
    pub departments: Vec<DepartmentId>,
}

impl ActorVisibility {
    pub fn restriction(&self) -> Option<ConversationVisibility> {
        (self.authority == Authority::Operator).then(|| ConversationVisibility {
            actor_id: self.actor_id.clone(),
            departments: self.departments.clone(),
        })
    }

    pub fn viewer_scope(&self) -> ViewerScope {
        ViewerScope {
            actor_id: self.actor_id.clone(),
            person: self.person.clone(),
            departments: (self.authority == Authority::Operator).then(|| self.departments.clone()),
        }
    }

    pub fn sees_department(&self, department: Option<DepartmentId>) -> bool {
        match self.authority {
            Authority::Viewer | Authority::Manager => true,
            Authority::Operator => match department {
                None => true,
                Some(department) => self.departments.contains(&department),
            },
        }
    }
}

fn rank(level: AuthLevel) -> u8 {
    match level {
        AuthLevel::Read => 0,
        AuthLevel::Write => 1,
        AuthLevel::Admin => 2,
        AuthLevel::Platform => 3,
    }
}

fn is_manager_role(roles: &[String]) -> bool {
    roles
        .iter()
        .any(|role| role.eq_ignore_ascii_case("manager"))
}

pub(crate) fn authority_of(state: &ServerState, identity: &Identity) -> Authority {
    let Identity::External {
        roles, platform, ..
    } = identity
    else {
        return Authority::Manager;
    };
    if *platform {
        return Authority::Manager;
    }
    let level = roles
        .iter()
        .filter_map(|role| state.config.auth.external.levels.get(role).copied())
        .max_by_key(|level| rank(*level));
    match level {
        Some(AuthLevel::Admin | AuthLevel::Platform) => Authority::Manager,
        Some(AuthLevel::Write) if is_manager_role(roles) => Authority::Manager,
        Some(AuthLevel::Write) => Authority::Operator,
        Some(AuthLevel::Read) | None => Authority::Viewer,
    }
}

pub(crate) fn person_of(identity: &Identity) -> Option<String> {
    match identity {
        Identity::External { platform, .. } if !platform => Some(identity.actor_id()),
        _ => None,
    }
}

pub(crate) fn visibility_of(
    state: &ServerState,
    org: OrgId,
    identity: &Identity,
) -> Result<ActorVisibility, ApiError> {
    let authority = authority_of(state, identity);
    let actor_id = identity.actor_id();
    let person = person_of(identity);
    let departments = if authority == Authority::Operator {
        state
            .store
            .department_memberships()
            .departments_of(org, &actor_id)?
    } else {
        Vec::new()
    };
    Ok(ActorVisibility {
        authority,
        actor_id,
        person,
        departments,
    })
}

fn require_manager(visibility: &ActorVisibility) -> Result<(), ApiError> {
    if visibility.authority == Authority::Manager {
        return Ok(());
    }
    Err(ApiError::forbidden(
        "only a manager changes the composition of a department",
    ))
}

#[derive(Debug, Deserialize)]
pub struct DepartmentPath {
    org_id: String,
    department_id: String,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[schema(as = DepartmentMembersBody)]
pub struct BodyDepartmentMembers {
    #[serde(default)]
    actor_ids: Vec<String>,
}

fn members_json(
    department: DepartmentId,
    actor_ids: &[String],
    names: &HashMap<String, String>,
) -> Value {
    let actors: Vec<Value> = actor_ids
        .iter()
        .map(|actor_id| {
            json!({
                "actor_id": actor_id,
                "display_name": names.get(actor_id),
            })
        })
        .collect();
    json!({
        "department_id": department.to_string(),
        "actor_ids": actor_ids,
        "actors": actors,
    })
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/members", tag="members", operation_id="members_list", security(("bearer"=[])), params(("org_id"=String, Path), ("limit"=Option<u32>, Query), ("cursor"=Option<String>, Query)), responses((status=200, description="Departments with their members", body=ListJson<Value>), (status=400, description="Invalid pagination", body=crate::error::ErrorResponse)))]
pub(crate) async fn list_members(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPath>,
    Query(q): Query<PageQuery>,
) -> Result<Json<ListJson<Value>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let page = q.page()?;
    remember_own_name(&e, org, &ident)?;
    let groups = e.store.department_memberships().list(org, page)?;
    let mut seen = HashSet::new();
    let actor_ids: Vec<String> = groups
        .iter()
        .flat_map(|group| group.actor_ids.iter().cloned())
        .filter(|actor_id| seen.insert(actor_id.clone()))
        .collect();
    let names = display_names(&e, org, &actor_ids)?;
    let items: Vec<Value> = groups
        .iter()
        .map(|group| members_json(group.department_id, &group.actor_ids, &names))
        .collect();
    let next_cursor = next_cursor(&items, page.limit, |item| {
        item["department_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    });
    Ok(Json(ListJson { items, next_cursor }))
}

#[utoipa::path(put, path="/admin/v1/orgs/{org_id}/departments/{department_id}/members", tag="members", operation_id="department_members_replace", security(("bearer"=[])), params(("org_id"=String, Path), ("department_id"=String, Path)), request_body = BodyDepartmentMembers, responses((status=200, description="Department composition replaced", body=Value), (status=400, description="Invalid body, actor id or department id", body=crate::error::ErrorResponse), (status=403, description="The identity does not manage memberships", body=crate::error::ErrorResponse), (status=404, description="Department not found in the org", body=crate::error::ErrorResponse)))]
pub(crate) async fn replace_members(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<DepartmentPath>,
    body: Result<Json<BodyDepartmentMembers>, JsonRejection>,
) -> Result<Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_manager(&visibility)?;
    let department = parse_path_id::<DepartmentId>(&c.department_id)?;
    let Json(data) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"actor_ids\": [\"user:...\"]}"))?;
    if data.actor_ids.len() > LIMIT_DEPARTMENT_MEMBERS {
        return Err(ApiError::validation(
            "actor_ids",
            format!("provide at most {LIMIT_DEPARTMENT_MEMBERS} actors"),
        ));
    }
    let mut actors = Vec::with_capacity(data.actor_ids.len());
    for actor in &data.actor_ids {
        let clean = actor.trim();
        if clean.is_empty() || clean.chars().count() > LIMIT_ACTOR_ID {
            return Err(ApiError::validation(
                "actor_ids",
                format!("provide 1 to {LIMIT_ACTOR_ID} characters per actor id"),
            ));
        }
        actors.push(clean.to_owned());
    }
    let members = e
        .store
        .department_memberships()
        .replace(org, department, &actors)?;
    remember_own_name(&e, org, &ident)?;
    let names = display_names(&e, org, &members.actor_ids)?;
    Ok(Json(members_json(
        members.department_id,
        &members.actor_ids,
        &names,
    )))
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/orgs/{org_id}/members", get(list_members))
        .route(
            "/admin/v1/orgs/{org_id}/departments/{department_id}/members",
            put(replace_members),
        )
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/assign",
            post(super::conversations::assign),
        )
}
