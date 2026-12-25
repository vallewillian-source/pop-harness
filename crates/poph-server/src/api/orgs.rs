use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use poph_store::{NewOrg, Org, OrgChange, Page, Status};
use poph_types::OrgId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::pagination::{ListJson, PageQuery, next_cursor};
use super::{if_match_version, request_status, status_text};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

#[doc = " Org in the API response."]
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct OrgJson {
    #[doc = " Id (UUID v7)."]
    pub id: String,
    #[doc = " Display name."]
    pub name: String,
    #[doc = " Identifier in the URL."]
    pub slug: String,
    #[doc = " `active`, `inactive` or `archived`."]
    pub status: String,
    #[doc = " Org configuration (retention, limits, defaults)."]
    #[schema(value_type = Object)]
    pub config: Value,
    #[doc = " External tenant identifier (unique, optional)."]
    #[serde(default)]
    pub external_tenant_id: Option<String>,
    #[doc = " Version for `If-Match`."]
    pub version: u64,
    #[doc = " Creation (ms since the Unix epoch)."]
    pub created_at: i64,
    #[doc = " Last change (ms)."]
    pub updated_at: i64,
    #[doc = " How many **active** agents (`status = active`) the org has today (CF-03a). It always comes, in both"]
    #[doc = " forms of the listing (with and without `?cluster=true`) and in the reading of a single org; `0` when there is no"]
    #[doc = " active agent. It is counted by one aggregated query per page, never one per row."]
    #[doc = ""]
    #[doc = " `serde(default)` only applies on **read**: it is what keeps the cluster listing"]
    #[doc = " working when a neighboring instance does not have the field yet (previous version)."]
    #[serde(default)]
    pub agents_active_count: u32,
    #[doc = " Instance that owns the org (HR-50b-2). It only appears with `?cluster=true`; without the parameter, the"]
    #[doc = " response is the usual one, without this field."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

impl OrgJson {
    pub(crate) fn of(org: &Org) -> Self {
        let config = serde_json::from_str(&org.config_json)
            .unwrap_or_else(|_| Value::Object(Default::default()));
        Self {
            id: org.id.to_string(),
            name: org.name.clone(),
            slug: org.slug.clone(),
            status: status_text(org.status).to_owned(),
            config,
            external_tenant_id: org.external_tenant_id.clone(),
            version: org.version,
            created_at: org.created_at,
            updated_at: org.updated_at,
            agents_active_count: 0,
            instance: None,
        }
    }

    fn on_instance(mut self, instance: &str) -> Self {
        self.instance = Some(instance.to_owned());
        self
    }

    pub(crate) fn with_active_agents(mut self, active: u32) -> Self {
        self.agents_active_count = active;
        self
    }
}

fn items_with_active_agents(
    state: &ServerState,
    orgs: &[Org],
    instance: Option<&str>,
) -> Result<Vec<OrgJson>, ApiError> {
    let ids: Vec<OrgId> = orgs.iter().map(|org| org.id).collect();
    let count = state.store.agents().count_active_by_org(&ids)?;
    Ok(orgs
        .iter()
        .map(|org| {
            let item =
                OrgJson::of(org).with_active_agents(count.get(&org.id).copied().unwrap_or(0));
            match instance {
                Some(instance) => item.on_instance(instance),
                None => item,
            }
        })
        .collect())
}

#[doc = " List of orgs. Without `?cluster=true` it is the same usual response (`items` + `next_cursor`);"]
#[doc = " with the parameter, `instances` sums the state of each instance of the map and each item brings its"]
#[doc = " instance in `instance`."]
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = OrgsListJson)]
pub struct OrgsListJson {
    #[doc = " The records of this page (or all the orgs, with `?cluster=true`)."]
    pub items: Vec<OrgJson>,
    #[doc = " Cursor for the next page; `null` on the last one (and always `null` with `?cluster=true`)."]
    pub next_cursor: Option<String>,
    #[doc = " State of the instances of the map, when `?cluster=true`. Absent without the parameter."]
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "instances")]
    pub instance: Option<Vec<InstanceStatusJson>>,
}

impl OrgsListJson {
    fn local(list: ListJson<OrgJson>) -> Self {
        Self {
            items: list.items,
            next_cursor: list.next_cursor,
            instance: None,
        }
    }
}

#[doc = " State of an instance in the listing with `?cluster=true`."]
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[schema(as = InstanceStatusJson)]
pub struct InstanceStatusJson {
    #[doc = " Instance id in the map."]
    pub id: String,
    #[doc = " Base address declared in the map."]
    pub url: String,
    #[doc = " `local` (this instance), `ok` (answered) or `unreachable`."]
    pub situation: String,
    #[doc = " How many orgs of this instance came in this response."]
    pub orgs: u32,
    #[doc = " Operation sentence when the instance did not answer (no secret and no path)."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[doc = " Org creation body."]
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[schema(as = CreateOrg)]
pub struct CreateOrg {
    #[doc = " Display name (1 to 120 characters)."]
    pub name: String,
    #[doc = " Identifier in the URL; without it, it is derived from the name."]
    pub slug: Option<String>,
    #[doc = " Initial configuration (JSON object)."]
    #[schema(value_type = Option<Object>)]
    pub config: Option<Value>,
    #[doc = " External tenant identifier (unique, optional)."]
    pub external_tenant_id: Option<String>,
}

#[doc = " Org change body (only what comes changes)."]
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[schema(as = UpdateOrg)]
pub struct UpdateOrg {
    #[doc = " New name."]
    pub name: Option<String>,
    #[doc = " New status."]
    pub status: Option<String>,
    #[doc = " New configuration (JSON object)."]
    #[schema(value_type = Option<Object>)]
    pub config: Option<Value>,
    #[doc = " External tenant identifier (unique, optional)."]
    pub external_tenant_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct OrgPath {
    pub org_id: String,
}

#[doc = " Deletion parameters."]
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[schema(as = OrgDeletion)]
pub struct ExclusionOrg {
    #[doc = " Confirms the deletion of an org that has content."]
    pub force: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OrgsQuery {
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    pub cluster: Option<bool>,
}

impl OrgsQuery {
    fn page(&self) -> Result<Page, ApiError> {
        PageQuery {
            limit: self.limit,
            cursor: self.cursor.clone(),
        }
        .page()
    }
}

const DEADLINE_OF_LIST_REMOTE: std::time::Duration = std::time::Duration::from_secs(2);

const PAGE_OF_LIST_REMOTE: u32 = 20;

#[doc = " `GET /admin/v1/orgs`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs",
    tag = "orgs",
    operation_id = "orgs_list",
    security(("bearer" = [])),
    params(
        ("limit" = Option<u32>, Query, description = "Records per page (1 to 200, default 50); ignored with `cluster=true`"),
        ("cursor" = Option<String>, Query, description = "Last id of the previous page; ignored with `cluster=true`"),
        ("cluster" = Option<bool>, Query, description = "With `true`, sums the orgs of the other instances of the map (global token) and returns the state of each instance in `instances`; an instance that is down appears as `unreachable` without taking the list down")
    ),
    responses(
        (status = 200, description = "Page of orgs. Each item brings `agents_active_count` (agents with `status = active`, `0` when there is none), in both forms of the listing. With `cluster=true`, `items` brings all the orgs of the cluster (each one with `instance`) and `instances` brings the state of each instance; without the parameter it is the usual page", body = ListJson<OrgJson>),
        (status = 401, description = "Missing or invalid token", body = crate::error::ErrorResponse)
    )
)]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Query(query): Query<OrgsQuery>,
    header: HeaderMap,
) -> Result<Json<OrgsListJson>, ApiError> {
    if let Some(own_org) = identity.org() {
        let org = state.store.orgs().get(own_org)?;
        return Ok(Json(OrgsListJson::local(ListJson {
            items: items_with_active_agents(&state, std::slice::from_ref(&org), None)?,
            next_cursor: None,
        })));
    }
    identity.require_global()?;
    if query.cluster.unwrap_or(false) {
        return list_in_cluster(&state, &header).await.map(Json);
    }
    let page = query.page()?;
    let orgs = state.store.orgs().list(page)?;
    let items = items_with_active_agents(&state, &orgs, None)?;
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    Ok(Json(OrgsListJson::local(ListJson { items, next_cursor })))
}

async fn list_in_cluster(
    state: &ServerState,
    header: &HeaderMap,
) -> Result<OrgsListJson, ApiError> {
    let cluster = state.cluster();
    let local = cluster.config.instance_id.trim().to_owned();
    let mut all = Vec::new();
    let mut after = None;
    for _ in 0..PAGE_OF_LIST_REMOTE {
        let page = state.store.orgs().list(Page { after, limit: 200 })?;
        after = page.last().map(|org| org.id.into());
        let last = page.len() < 200 || after.is_none();
        all.extend(page);
        if last {
            break;
        }
    }
    let mut items: Vec<OrgJson> = items_with_active_agents(state, &all, Some(&local))?;
    let mut instance = vec![InstanceStatusJson {
        id: local.clone(),
        url: cluster
            .config
            .instances
            .iter()
            .find(|instance| instance.id.trim() == local)
            .map(|instance| instance.url.trim().to_owned())
            .unwrap_or_default(),
        situation: "local".to_owned(),
        orgs: u32::try_from(all.len()).unwrap_or(u32::MAX),
        message: None,
    }];

    let authorization = header
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let client = reqwest::Client::builder()
        .connect_timeout(DEADLINE_OF_LIST_REMOTE)
        .timeout(DEADLINE_OF_LIST_REMOTE)
        .build()
        .map_err(|_: reqwest::Error| {
            ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "could not build the HTTP client for the listing between instances",
            )
        })?;

    let query = cluster
        .config
        .instances
        .iter()
        .filter(|instance| instance.id.trim() != local)
        .map(|instance| {
            let client = client.clone();
            let authorization = authorization.clone();
            let id = instance.id.trim().to_owned();
            let url = instance.url.trim().to_owned();
            async move {
                let result = instance_orgs(&client, &url, authorization.as_deref()).await;
                (id, url, result)
            }
        })
        .collect::<Vec<_>>();

    for (id, url, result) in futures::future::join_all(query).await {
        match result {
            Ok(remote_instances) => {
                let quantity = u32::try_from(remote_instances.len()).unwrap_or(u32::MAX);
                items.extend(
                    remote_instances
                        .into_iter()
                        .map(|org| org.on_instance(&id))
                        .collect::<Vec<_>>(),
                );
                instance.push(InstanceStatusJson {
                    id,
                    url,
                    situation: "ok".to_owned(),
                    orgs: quantity,
                    message: None,
                });
            }
            Err(reason) => instance.push(InstanceStatusJson {
                id,
                url,
                situation: "unreachable".to_owned(),
                orgs: 0,
                message: Some(reason),
            }),
        }
    }

    items.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(OrgsListJson {
        items,
        next_cursor: None,
        instance: Some(instance),
    })
}

async fn instance_orgs(
    client: &reqwest::Client,
    url: &str,
    authorization: Option<&str>,
) -> Result<Vec<OrgJson>, String> {
    let base = url.trim().trim_end_matches('/');
    let mut orgs: Vec<OrgJson> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGE_OF_LIST_REMOTE {
        let mut address = format!("{base}/admin/v1/orgs?limit=200");
        if let Some(cursor) = cursor.as_deref() {
            address.push_str("&cursor=");
            address.push_str(cursor);
        }
        let mut request = client.get(&address);
        if let Some(authorization) = authorization {
            request = request.header(axum::http::header::AUTHORIZATION, authorization);
        }
        let response = request
            .send()
            .await
            .map_err(|error| format!("did not answer: {error}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "/admin/v1/orgs answered {} for this token",
                response.status().as_u16()
            ));
        }
        let text = response
            .text()
            .await
            .map_err(|error| format!("could not read the response: {error}"))?;
        let body: Value = serde_json::from_str(&text)
            .map_err(|_| "the /admin/v1/orgs response is not JSON".to_owned())?;
        let page: Vec<OrgJson> = serde_json::from_value(
            body.get("items")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
        )
        .map_err(|_| {
            "the /admin/v1/orgs response did not bring orgs in the expected format".to_owned()
        })?;
        orgs.extend(page);
        cursor = body
            .get("next_cursor")
            .and_then(|value| value.as_str())
            .map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(orgs)
}

#[doc = " `POST /admin/v1/orgs` (global token only)."]
#[utoipa::path(
    post,
    path = "/admin/v1/orgs",
    tag = "orgs",
    operation_id = "orgs_create",
    security(("bearer" = [])),
    request_body = CreateOrg,
    responses(
        (status = 201, description = "Org created", body = OrgJson),
        (status = 400, description = "Invalid field", body = crate::error::ErrorResponse),
        (status = 403, description = "Org token does not create an org", body = crate::error::ErrorResponse),
        (status = 409, description = "Slug or external identifier already exists", body = crate::error::ErrorResponse)
    )
)]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Json(body): Json<CreateOrg>,
) -> Result<(StatusCode, Json<OrgJson>), ApiError> {
    identity.require_global()?;
    let name = validate_name(&body.name)?;
    let slug = match body.slug.as_deref().map(str::trim) {
        Some(text) if !text.is_empty() => text.to_owned(),
        _ => derive_slug(&name),
    };
    if !valid_slug(&slug) {
        return Err(ApiError::validation(
            "slug",
            format!("`{slug}`: use 3 to 64 characters, only a-z, 0-9 and `-`"),
        ));
    }
    if state.store.orgs().by_slug(&slug).is_ok() {
        return Err(ApiError::conflict(format!(
            "an org with the slug `{slug}` already exists"
        )));
    }
    let config_json = match &body.config {
        None | Some(Value::Null) => "{}".to_owned(),
        Some(Value::Object(_)) => serde_json::to_string(body.config.as_ref().unwrap())
            .map_err(|_| ApiError::validation("config", "could not serialize the object"))?,
        Some(_) => {
            return Err(ApiError::validation(
                "config",
                "must be a JSON object (e.g.: {\"retencao\":{\"dias\":30}})",
            ));
        }
    };
    let external_tenant_id = normalize_external_tenant(body.external_tenant_id)?;
    let org = state.store.orgs().create_with_external_tenant(
        NewOrg {
            name,
            slug,
            config_json,
        },
        external_tenant_id,
    )?;
    super::audit::register(
        &state,
        &identity,
        Some(org.id),
        "create",
        "org",
        org.id.to_string(),
    )?;
    Ok((StatusCode::CREATED, Json(OrgJson::of(&org))))
}

#[doc = " `GET /admin/v1/orgs/{org_id}`."]
#[utoipa::path(
    get,
    path = "/admin/v1/orgs/{org_id}",
    tag = "orgs",
    operation_id = "orgs_show",
    security(("bearer" = [])),
    params(("org_id" = String, Path, description = "Org id (UUID v7)")),
    responses(
        (status = 200, description = "Org", body = OrgJson),
        (status = 403, description = "Org of another token", body = crate::error::ErrorResponse),
        (status = 404, description = "Org not found", body = crate::error::ErrorResponse)
    )
)]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Json<OrgJson>, ApiError> {
    let id = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(id)?;
    let org = state.store.orgs().get(id)?;
    let item = items_with_active_agents(&state, std::slice::from_ref(&org), None)?
        .pop()
        .unwrap_or_else(|| OrgJson::of(&org));
    Ok(Json(item))
}

#[doc = " `PATCH /admin/v1/orgs/{org_id}` (requires `If-Match`)."]
#[utoipa::path(
    patch,
    path = "/admin/v1/orgs/{org_id}",
    tag = "orgs",
    operation_id = "orgs_update",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("If-Match" = String, Header, description = "Version read before")
    ),
    request_body = UpdateOrg,
    responses(
        (status = 200, description = "Org changed", body = OrgJson),
        (status = 409, description = "External identifier already exists", body = crate::error::ErrorResponse),
        (status = 412, description = "Outdated version", body = crate::error::ErrorResponse),
        (status = 428, description = "Missing If-Match", body = crate::error::ErrorResponse)
    )
)]
pub async fn update(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    headers: HeaderMap,
    Json(body): Json<UpdateOrg>,
) -> Result<Json<OrgJson>, ApiError> {
    let id = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_org(id)?;
    let expected = if_match_version(&headers, "org")?;
    let status = match &body.status {
        Some(text) => Some(request_status(text)?),
        None => None,
    };
    let config_json = match &body.config {
        None => None,
        Some(Value::Object(_)) => Some(
            serde_json::to_string(body.config.as_ref().unwrap())
                .map_err(|_| ApiError::validation("config", "could not serialize the object"))?,
        ),
        Some(_) => {
            return Err(ApiError::validation("config", "must be a JSON object"));
        }
    };
    let change = OrgChange {
        name: body.name.as_deref().map(validate_name).transpose()?,
        status,
        config_json,
    };
    let external_tenant_id = normalize_external_tenant(body.external_tenant_id)?;
    let org =
        state
            .store
            .orgs()
            .update_with_external_tenant(id, expected, change, external_tenant_id)?;
    super::audit::register(&state, &identity, Some(id), "update", "org", id.to_string())?;
    let item = items_with_active_agents(&state, std::slice::from_ref(&org), None)?
        .pop()
        .unwrap_or_else(|| OrgJson::of(&org));
    Ok(Json(item))
}

#[doc = " `DELETE /admin/v1/orgs/{org_id}?force=true` (global token only)."]
#[utoipa::path(
    delete,
    path = "/admin/v1/orgs/{org_id}",
    tag = "orgs",
    operation_id = "orgs_delete",
    security(("bearer" = [])),
    params(
        ("org_id" = String, Path, description = "Org id"),
        ("force" = Option<bool>, Query, description = "Confirms the deletion of an org with content")
    ),
    responses(
        (status = 204, description = "Org deleted"),
        (status = 409, description = "Org has agents and force was missing", body = crate::error::ErrorResponse)
    )
)]
pub async fn delete(
    State(state): State<ServerState>,
    identity: Identity,
    Path(path): Path<OrgPath>,
    Query(deletion): Query<ExclusionOrg>,
) -> Result<StatusCode, ApiError> {
    let id = parse_path_id::<OrgId>(&path.org_id)?;
    identity.require_global()?;
    let avatar_hashes = state.store.agents().list_avatar_hashes_for_org(id)?;
    if deletion.force.unwrap_or(false) {
        state.store.orgs().delete_forced(id)?;
    } else {
        state.store.orgs().delete(id)?;
    }
    for sha in &avatar_hashes {
        if let Err(error) = state.media().delete_agent_avatar(id, sha).await {
            tracing::warn!(org = %id, outcome = "avatar_cleanup_failed", reason = %error, "org agent avatar object could not be deleted");
        }
    }
    super::audit::register(
        &state,
        &identity,
        None,
        if deletion.force.unwrap_or(false) {
            "delete_force"
        } else {
            "delete"
        },
        "org",
        id.to_string(),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn validate_name(text: &str) -> Result<String, ApiError> {
    let clean = text.trim();
    let size = clean.chars().count();
    if !(1..=120).contains(&size) {
        return Err(ApiError::validation("name", "must be 1 to 120 characters"));
    }
    Ok(clean.to_owned())
}

fn normalize_external_tenant(value: Option<String>) -> Result<Option<String>, ApiError> {
    match value.as_deref().map(str::trim) {
        None => Ok(None),
        Some("") => Err(ApiError::validation(
            "external_tenant_id",
            "must not be empty",
        )),
        Some(text) => Ok(Some(text.to_owned())),
    }
}

pub(crate) fn valid_slug(slug: &str) -> bool {
    let size = slug.chars().count();
    (3..=64).contains(&size)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.starts_with('-')
        && !slug.ends_with('-')
}

fn derive_slug(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut last_trace = false;
    for character in name.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            last_trace = false;
        } else if !last_trace && !slug.is_empty() {
            slug.push('-');
            last_trace = true;
        }
    }
    let slug = slug.trim_end_matches('-').to_owned();
    if slug.len() < 3 {
        format!("org-{slug}")
    } else {
        slug
    }
}

#[allow(dead_code)]
pub(crate) fn test_page() -> Page {
    Page::default()
}

#[allow(dead_code)]
pub(crate) fn active_status() -> Status {
    Status::Active
}
