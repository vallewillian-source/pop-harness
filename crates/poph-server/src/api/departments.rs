use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use poph_store::{Departamento, DepartmentChange, NewDepartment};
use poph_types::{DepartmentId, OrgId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::orgs::OrgPath;
use super::pagination::{ListJson, PageQuery, next_cursor};
use super::{if_match_version, request_status, status_text};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " Department in the API response."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DepartmentJson)]
pub struct DepartmentJson {
    #[doc = " Id (UUID v7)."]
    pub id: String,
    #[doc = " Owning org."]
    pub org_id: String,
    #[doc = " Name."]
    pub name: String,
    #[doc = " Description."]
    pub description: String,
    #[doc = " `active`, `inactive` or `archived`."]
    pub status: String,
    #[doc = " Version for `If-Match`."]
    pub version: u64,
    #[doc = " Creation (ms)."]
    pub created_at: i64,
    #[doc = " Last change (ms)."]
    pub updated_at: i64,
}

impl DepartmentJson {
    fn from_department(department: &Departamento) -> Self {
        Self {
            id: department.id.to_string(),
            org_id: department.org_id.to_string(),
            name: department.name.clone(),
            description: department.description.clone(),
            status: status_text(department.status).to_owned(),
            version: department.version,
            created_at: department.created_at,
            updated_at: department.updated_at,
        }
    }
}

#[doc = " Department creation body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[schema(as = CreateDepartment)]
pub struct CreateDepartment {
    #[doc = " Name (unique in the org, case-insensitive)."]
    pub name: String,
    #[doc = " Description."]
    pub description: Option<String>,
}

#[doc = " Department change body."]
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[schema(as = UpdateDepartment)]
pub struct UpdateDepartment {
    #[doc = " New name."]
    pub name: Option<String>,
    #[doc = " New description."]
    pub description: Option<String>,
    #[doc = " New status."]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DepartmentPath {
    pub org_id: String,
    pub department_id: String,
}

#[doc = " `GET /admin/v1/orgs/{org_id}/departments`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/departments",
    tag = "departments",
    operation_id = "departments_list",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("limit" = Option<u32>, Query, description = "Records per page (1 to 200)"),
        ("cursor" = Option<String>, Query, description = "Last id of the previous page")
    ),
    responses(
        (status = 200, description = "Page of departments", body = ListJson<DepartmentJson>),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Query(query): Query<PageQuery>,
) -> Result<Json<ListJson<DepartmentJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let page = query.page()?;
    let departments = state.store.departments().list(org, page)?;
    let items: Vec<DepartmentJson> = departments
        .iter()
        .map(DepartmentJson::from_department)
        .collect();
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " `POST /admin/v1/orgs/{org_id}/departments`."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs/{org_id}/departments",
    tag = "departments",
    operation_id = "departments_create",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    request_body = CreateDepartment,
    responses(
        (status = 201, description = "Department created", body = DepartmentJson),
        (status = 400, description = "Invalid field", body = crate::error::ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Json(body): Json<CreateDepartment>,
) -> Result<(StatusCode, Json<DepartmentJson>), ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    let name = validate_name(&body.name)?;
    let department = state.store.departments().create(
        org,
        NewDepartment {
            name,
            description: body.description.unwrap_or_default(),
        },
    )?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "create",
        "department",
        department.id.to_string(),
    )?;
    Ok((
        StatusCode::CREATED,
        Json(DepartmentJson::from_department(&department)),
    ))
}

#[doc = " `GET /admin/v1/orgs/{org_id}/departments/{department_id}`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/departments/{department_id}",
    tag = "departments",
    operation_id = "departments_show",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("department_id" = String, Path, description = "Department id")
    ),
    responses(
        (status = 200, description = "Department", body = DepartmentJson),
        (status = 404, description = "Department not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<DepartmentPath>,
) -> Result<Json<DepartmentJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let id = parse_path_id::<DepartmentId>(&path.department_id)?;
    identity.require_org(org)?;
    let department = state.store.departments().get(org, id)?;
    Ok(Json(DepartmentJson::from_department(&department)))
}

#[doc = " `PATCH /admin/v1/orgs/{org_id}/departments/{department_id}` (requires `If-Match`)."]
#[utoipa::path(
    patch,
    path = "/admin/v1/orgs/{org_id}/departments/{department_id}",
    tag = "departments",
    operation_id = "departments_update",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("department_id" = String, Path, description = "Department id"),
        ("If-Match" = String, Header, description = "Version read before")
    ),
    request_body = UpdateDepartment,
    responses(
        (status = 200, description = "Department changed", body = DepartmentJson),
        (status = 412, description = "Outdated version", body = crate::error::ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<DepartmentPath>,
    headers: HeaderMap,
    Json(body): Json<UpdateDepartment>,
) -> Result<Json<DepartmentJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let id = parse_path_id::<DepartmentId>(&path.department_id)?;
    identity.require_org(org)?;
    let expected = if_match_version(&headers, "department")?;
    let status = match &body.status {
        Some(text) => Some(request_status(text)?),
        None => None,
    };
    let change = DepartmentChange {
        name: body.name.as_deref().map(validate_name).transpose()?,
        description: body.description,
        status,
    };
    let department = state
        .store
        .departments()
        .update(org, id, expected, change)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "update",
        "department",
        id.to_string(),
    )?;
    Ok(Json(DepartmentJson::from_department(&department)))
}

#[doc = " `DELETE /admin/v1/orgs/{org_id}/departments/{department_id}`."]
#[utoipa::path(
    delete,
    path = "/admin/v1/orgs/{org_id}/departments/{department_id}",
    tag = "departments",
    operation_id = "departments_delete",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("department_id" = String, Path, description = "Department id")
    ),
    responses(
        (status = 204, description = "Department deleted"),
        (status = 404, description = "Department not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<DepartmentPath>,
) -> Result<StatusCode, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    let id = parse_path_id::<DepartmentId>(&path.department_id)?;
    identity.require_org(org)?;
    state.store.departments().delete(org, id)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "delete",
        "department",
        id.to_string(),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_name(text: &str) -> Result<String, ApiError> {
    let clean = text.trim();
    if clean.is_empty() || clean.chars().count() > 120 {
        return Err(ApiError::validation("name", "must be 1 to 120 characters"));
    }
    Ok(clean.to_owned())
}
