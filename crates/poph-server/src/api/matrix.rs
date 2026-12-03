use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use poph_matrix::spaces::{DepartmentSpace, SpaceError};
use poph_types::{DepartmentId, OrgId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::if_match_version;
use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " How the module is in an org."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = MatrixStateJson, description = "How the module is in an org.")]
pub struct MatrixStateJson {
    #[doc = " Owning org."]
    pub org_id: String,
    #[doc = " Module enabled in this org (`matrix_orgs.enabled`)."]
    pub enabled: bool,
    #[doc = " Backfill cutoff (ms): only what was written after it is mirrored. `null` when the org"]
    #[doc = " never enabled the module."]
    pub enabled_at: Option<i64>,
    #[doc = " Last change of the row (ms) — it is the value that goes in the `PUT` `If-Match`."]
    pub updated_at: i64,
    #[doc = " Is this instance module talking to Synapse? `null` = module not configured here."]
    pub connected: Option<bool>,
    #[doc = " What is still missing from the mirror in this org."]
    pub backlog: DelayJson,
    #[doc = " How many messages are isolated in `matrix_falhas`."]
    pub pending_failures: u64,
    #[doc = " Short reason of the most recent failure (never customer text), or `null`."]
    pub last_failure: Option<String>,
}

#[doc = " Message cursor delay of the org."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DelayJson, description = "Message cursor delay of the org.")]
pub struct DelayJson {
    #[doc = " Messages written after the cursor and not mirrored yet."]
    pub messages: u64,
    #[doc = " Age, in seconds, of the oldest of them (`0` when there is none pending)."]
    pub oldest_seconds: u64,
}

#[doc = " Space of a department."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = SpaceJson, description = "Space of a department.")]
pub struct SpaceJson {
    #[doc = " Department that owns the space."]
    pub department_id: String,
    #[doc = " Department name (the same the space shows), when it still exists."]
    pub department_name: Option<String>,
    #[doc = " Space id in Synapse (`!…:servidor`)."]
    pub space_room_id: String,
    #[doc = " Department alias in the module (`#dep_<id>:<servidor>`). In a space linked to one that already"]
    #[doc = " existed, it is the department name for the module — the one who set the alias in Element was the operator."]
    pub alias: String,
    #[doc = " `auto` (the module created it) or `linked` (it already existed in Element)."]
    pub origin: String,
    #[doc = " Creation of the row (ms)."]
    pub created_at: i64,
    #[doc = " Last change of the row (ms)."]
    pub updated_at: i64,
}

#[doc = " List of spaces of the org."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = SpacesJson, description = "List of spaces of the org.")]
pub struct SpacesJson {
    #[doc = " Spaces, in creation order."]
    pub items: Vec<SpaceJson>,
}

#[doc = " `PUT …/matrix` body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[schema(as = EnableDisable, description = "`PUT …/matrix` body.")]
pub struct EnableDisable {
    #[doc = " `true` enables the module in the org (writes the backfill cutoff); `false` disables it."]
    pub enabled: bool,
}

#[doc = " `PUT …/matrix/spaces` body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[schema(as = EnableSpace, description = "`PUT …/matrix/spaces` body.")]
pub struct EnableSpace {
    #[doc = " Department that owns the space (UUID v7 id of the org itself)."]
    pub department_id: String,
    #[doc = " Space that already exists in Element: `!…` id or `#…` alias. Absent = the module creates the space"]
    #[doc = " from the department alias."]
    pub space: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SpacePath {
    org_id: String,
    department_id: String,
}

#[doc = " `DELETE …/matrix/spaces/{department}` response."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = DisabledSpaceJson, description = "`DELETE …/matrix/spaces/{department}` response.")]
pub struct SpaceDisabledJson {
    #[doc = " Department of the disabled space."]
    pub department_id: String,
    #[doc = " There was a stored space and the row went out."]
    pub removed: bool,
    #[doc = " Rooms that stopped being registered in that space."]
    pub rooms_forgotten: u64,
}

#[doc = " `GET /admin/v1/orgs/{org_id}/matrix`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/matrix",
    tag = "matrix",
    operation_id = "matrix_status",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    responses(
        (status = 200, description = "Matrix module state in the org", body = MatrixStateJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Token of another org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org does not exist", body = crate::error::ErrorResponse)
    )
,
    summary = "`GET /admin/v1/orgs/{org_id}/matrix`.",
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    org_state(&state, org)
}

#[doc = " `PUT /admin/v1/orgs/{org_id}/matrix` (requires `If-Match` with the `updated_at` read before)."]
#[utoipa::path(
    put,
    path = "/admin/v1/orgs/{org_id}/matrix",
    tag = "matrix",
    operation_id = "matrix_update",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("If-Match" = String, Header, description = "`updated_at` read before in the GET")
    ),
    request_body = EnableDisable,
    responses(
        (status = 200, description = "Module state after the change", body = MatrixStateJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Token of another org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org does not exist", body = crate::error::ErrorResponse),
        (status = 412, description = "`If-Match` desatualizado", body = crate::error::ErrorResponse),
        (status = 428, description = "Without the `If-Match` header", body = crate::error::ErrorResponse)
    )
,
    summary = "`PUT /admin/v1/orgs/{org_id}/matrix` (requires `If-Match` with the `updated_at` read before).",
)]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
    Json(body): Json<EnableDisable>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    state.store.orgs().get(org)?;
    let expected = if_match_version(&headers, "Matrix module of the org")?;
    let current = state.store.matrix().state(org)?;
    let current_etag = u64::try_from(current.updated_at).unwrap_or(0);
    if expected != current_etag {
        return Err(ApiError::version_conflict(
            "Matrix module of the org",
            &org.to_string(),
            expected,
            current_etag,
        ));
    }
    if body.enabled {
        state.store.matrix().enable(org)?;
    } else {
        state.store.matrix().disable(org)?;
    }
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "update",
        "matrix",
        org.to_string(),
    )?;
    org_state(&state, org)
}

fn org_state(state: &ServerState, org: OrgId) -> Result<Response, ApiError> {
    state.store.orgs().get(org)?;
    let line = state.store.matrix().state(org)?;
    let cursors = state.store.matrix().read_cursors(org)?;
    let delay = state
        .store
        .matrix()
        .delay_of_messages(org, cursors.messages)?;
    let now = state.store.now();
    let age_second = delay
        .oldest_at
        .map(|created_at| u64::try_from((now - created_at).max(0) / 1000).unwrap_or(0))
        .unwrap_or(0);
    let failure = state.store.matrix().count_failures(org)?;
    let last_failure = state
        .store
        .matrix()
        .list_failures(org, 1)?
        .first()
        .map(|failure| failure.motivo.clone());
    let body = MatrixStateJson {
        org_id: org.to_string(),
        enabled: line.linked,
        enabled_at: line.linked_at,
        updated_at: line.updated_at,
        connected: state.matrix_connected(),
        backlog: DelayJson {
            messages: delay.pending,
            oldest_seconds: age_second,
        },
        pending_failures: failure,
        last_failure,
    };
    with_etag(body, line.updated_at)
}

fn with_etag(body: MatrixStateJson, etag: i64) -> Result<Response, ApiError> {
    let value = HeaderValue::from_str(&format!("\"{etag}\"")).map_err(|_| ApiError::internal())?;
    let mut response = Json(body).into_response();
    response.headers_mut().insert(header::ETAG, value);
    Ok(response)
}

#[doc = " `GET /admin/v1/orgs/{org_id}/matrix/spaces`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}/matrix/spaces",
    tag = "matrix",
    operation_id = "matrix_spaces_list",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    responses(
        (status = 200, description = "Spaces per department", body = SpacesJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Token of another org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org does not exist", body = crate::error::ErrorResponse)
    )
,
    summary = "`GET /admin/v1/orgs/{org_id}/matrix/spaces`.",
)]
pub async fn list_space(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Json<SpacesJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    state.store.orgs().get(org)?;
    let items = state
        .store
        .matrix()
        .list_spaces(org)?
        .iter()
        .map(|space| SpaceJson {
            department_id: space.departamento.to_string(),
            department_name: state
                .store
                .departments()
                .get(org, space.departamento)
                .ok()
                .map(|department| department.name),
            space_room_id: space.room_id.clone(),
            alias: space.alias.clone(),
            origin: space.origin.as_text().to_owned(),
            created_at: space.created_at,
            updated_at: space.updated_at,
        })
        .collect();
    Ok(Json(SpacesJson { items }))
}

#[doc = " `PUT /admin/v1/orgs/{org_id}/matrix/spaces` — creates the department space or links an existing one."]
#[utoipa::path(
    put,
    path = "/admin/v1/orgs/{org_id}/matrix/spaces",
    tag = "matrix",
    operation_id = "matrix_spaces_enable",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id")),
    request_body = EnableSpace,
    responses(
        (status = 200, description = "Department space", body = SpaceJson),
        (status = 400, description = "Invalid department or space", body = crate::error::ErrorResponse),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Token of another org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org or department does not exist", body = crate::error::ErrorResponse),
        (status = 409, description = "No permission in the space, or module disabled in this instance", body = crate::error::ErrorResponse),
        (status = 503, description = "Synapse or storage did not answer; try again", body = crate::error::ErrorResponse)
    )
,
    summary = "`PUT /admin/v1/orgs/{org_id}/matrix/spaces` — creates the department space or links an existing one.",
)]
pub async fn enable_space(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Json(body): Json<EnableSpace>,
) -> Result<Json<SpaceJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    state.store.orgs().get(org)?;
    let department_id = parse_path_id::<DepartmentId>(&body.department_id)?;
    let department = state.store.departments().get(org, department_id)?;
    let spaces = state.matrix_spaces().ok_or_else(module_disabled)?;
    let target = DepartmentSpace {
        id: department.id,
        name: department.name.clone(),
    };
    let existing = body
        .space
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let stored = spaces
        .ensure_space(org, &target, existing)
        .await
        .map_err(space_error)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "update",
        "matrix_space",
        department.id.to_string(),
    )?;
    Ok(Json(SpaceJson {
        department_id: department.id.to_string(),
        department_name: Some(department.name),
        space_room_id: stored.room_id,
        alias: stored.alias,
        origin: match stored.origin {
            poph_matrix::spaces::SpaceOrigin::Automatic => "auto".to_owned(),
            poph_matrix::spaces::SpaceOrigin::Linked => "linked".to_owned(),
        },
        created_at: state.store.now(),
        updated_at: state.store.now(),
    }))
}

#[doc = " `DELETE /admin/v1/orgs/{org_id}/matrix/spaces/{department_id}`."]
#[utoipa::path(
    delete,
    path = "/admin/v1/orgs/{org_id}/matrix/spaces/{department_id}",
    tag = "matrix",
    operation_id = "matrix_spaces_disable",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("department_id" = String, Path, description = "Department id")
    ),
    responses(
        (status = 200, description = "Space disabled", body = SpaceDisabledJson),
        (status = 401, description = "No token", body = crate::error::ErrorResponse),
        (status = 403, description = "Token of another org", body = crate::error::ErrorResponse),
        (status = 404, description = "Org or department does not exist", body = crate::error::ErrorResponse)
    )
,
    summary = "`DELETE /admin/v1/orgs/{org_id}/matrix/spaces/{department_id}`.",
)]
pub async fn disable_space(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<SpacePath>,
) -> Result<Json<SpaceDisabledJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(org)?;
    state.store.orgs().get(org)?;
    let department = parse_path_id::<DepartmentId>(&path.department_id)?;
    state.store.departments().get(org, department)?;
    let disabled = state.store.matrix().disable_space(org, department)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "delete",
        "matrix_space",
        department.to_string(),
    )?;
    Ok(Json(SpaceDisabledJson {
        department_id: department.to_string(),
        removed: disabled.removed,
        rooms_forgotten: disabled.rooms_forgotten,
    }))
}

fn module_disabled() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "matrix_disabled",
        "the Matrix module is not enabled in this instance: start `poph serve` with `[matrix] enabled = true`",
    )
}

fn space_error(error: SpaceError) -> ApiError {
    match error {
        SpaceError::WithoutPermission { what_is_missing } => ApiError::conflict(what_is_missing),
        SpaceError::InvalidSpace { reason } => ApiError::validation("space", reason.to_owned()),
        SpaceError::Internal { .. } => {
            tracing::error!(
                target: "poph_server::api::matrix",
                reason = "espaco_interno",
                "internal failure while ensuring the department space"
            );
            ApiError::internal()
        }
        SpaceError::Armazenamento(_) => ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "matrix_unavailable",
            "the Matrix module storage did not answer: try again",
        ),
        SpaceError::Call(call) => match call.classification() {
            poph_matrix::Classification::Transient => ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "synapse_unavailable",
                "Synapse did not answer: try again in a moment",
            ),
            poph_matrix::Classification::Definitive => ApiError::new(
                StatusCode::CONFLICT,
                "synapse_refused",
                "Synapse refused the space operation: check the space given in Element",
            ),
        },
    }
}
