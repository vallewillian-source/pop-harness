use axum::{
    Json,
    extract::{Path, Query, State, rejection::QueryRejection},
    http::StatusCode,
};
use poph_store::{LibraryFile, NewLibraryFile};
use poph_types::{AgentId, FileId, OrgId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{ListJson, PageQuery, next_cursor};
use crate::{
    auth::Identity,
    error::{ApiError, id_from_url as parse_path_id},
    state::ServerState,
};

#[derive(Debug, Deserialize)]
pub struct AgentPath {
    pub org_id: String,
    pub agent_id: String,
}
#[derive(Debug, Deserialize)]
pub struct FilePath {
    pub org_id: String,
    pub agent_id: String,
    pub file_id: String,
}

#[doc = " File metadata, without an internal path or content."]
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = FileJson)]
pub struct FileJson {
    pub id: String,
    pub org_id: String,
    pub agent_id: String,
    pub name: String,
    pub description: String,
    pub mime: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub created_at: i64,
}
impl From<&LibraryFile> for FileJson {
    fn from(a: &LibraryFile) -> Self {
        Self {
            id: a.id.to_string(),
            org_id: a.org_id.to_string(),
            agent_id: a.agent_id.to_string(),
            name: a.name.clone(),
            description: a.description.clone(),
            mime: a.mime.clone(),
            size_bytes: a.size_bytes,
            sha256: a.sha256.clone(),
            created_at: a.created_at,
        }
    }
}

#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files", tag = "files", operation_id = "files_list", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("limit" = Option<u32>, Query), ("cursor" = Option<String>, Query)), responses((status = 200, description = "Files", body = ListJson<FileJson>), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse)))]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    Path(c): Path<AgentPath>,
    Query(query): Query<PageQuery>,
) -> Result<Json<ListJson<FileJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let page = query.page()?;
    let file = state.store.library().list(org, agent_id, page)?;
    let items: Vec<_> = file.iter().map(FileJson::from).collect();
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    Ok(Json(ListJson { items, next_cursor }))
}

#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}", tag = "files", operation_id = "files_show", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path)), responses((status = 200, description = "File", body = FileJson), (status = 404, description = "Not found", body = crate::error::ErrorResponse)))]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    Path(c): Path<FilePath>,
) -> Result<Json<FileJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let id = parse_path_id::<FileId>(&c.file_id)?;
    let file = state.store.library().get(org, agent_id, id)?;
    Ok(Json(FileJson::from(&file)))
}

#[doc = " Library file content (HR-46b): the blob bytes, so the Console can download or"]
#[doc = " preview what the agent may send to the customer."]
#[doc = ""]
#[doc = " The scope is the same as the other file routes (org + agent + id). A file from another org or from"]
#[doc = " another agent answers `404`; a blob missing from disk too, with the same generic message — the response"]
#[doc = " never tells the blob path."]
#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/content", tag = "files", operation_id = "files_content", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path)), responses((status = 200, description = "File content (bytes with the stored MIME and the sha256 in the `x-content-sha256` header)", body = Vec<u8>, content_type = "application/octet-stream"), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse), (status = 404, description = "File or content not found", body = crate::error::ErrorResponse)))]
pub async fn content(
    State(state): State<ServerState>,
    identity: Identity,
    Path(c): Path<FilePath>,
) -> Result<axum::response::Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let id = parse_path_id::<FileId>(&c.file_id)?;
    let file = state.store.library().get(org, agent_id, id)?;
    let folder = state.config.blobs();
    let sha256 = file.sha256.clone();
    let bytes =
        tokio::task::spawn_blocking(move || super::content::read_blob(&folder, org, &sha256))
            .await
            .map_err(|_| ApiError::internal())??;
    Ok(super::content::response(
        bytes,
        &file.mime,
        &file.name,
        &file.sha256,
    ))
}

#[doc = " Deletes a library file and records the author of the change. Refuses a file used by an active flow or execution."]
#[utoipa::path(delete, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}", tag = "files", operation_id = "files_delete", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path)), responses((status = 200, description = "File deleted", body = serde_json::Value), (status = 404, description = "Not found", body = crate::error::ErrorResponse), (status = 409, description = "Document in use by an active flow or execution", body = crate::error::ErrorResponse)))]
pub async fn delete(
    State(state): State<ServerState>,
    identity: Identity,
    Path(c): Path<FilePath>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let id = parse_path_id::<FileId>(&c.file_id)?;
    let file = state.store.library().get(org, agent_id, id)?;
    let usage = state.store.document_templates().usage(org, file.id)?;
    if usage.in_use() {
        let flows: Vec<serde_json::Value> = usage
            .flows
            .iter()
            .map(|flow| {
                serde_json::json!({
                    "flow_id": flow.flow_id.to_string(),
                    "name": flow.name.clone(),
                })
            })
            .collect();
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "document_in_use",
            "this document is used by an active flow or execution",
        )
        .with_details(serde_json::json!({ "flows": flows })));
    }
    state
        .store
        .library()
        .delete_audited(org, agent_id, id, identity.actor_id())?;
    Ok(Json(serde_json::json!({"deleted": true})))
}

#[derive(Debug, Deserialize)]
pub struct UploadParameters {
    pub filename: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[doc = " Puts a file in the agent library: same path as the `poph file upload` CLI (limit of"]
#[doc = " 16 MB, real type from the content, blob by hash), with auditing of the creation."]
#[utoipa::path(post, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files", tag = "files", operation_id = "files_create", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("filename" = String, Query), ("name" = Option<String>, Query), ("description" = Option<String>, Query)), request_body(content = Vec<u8>, content_type = "application/octet-stream"), responses((status = 201, description = "File created", body = FileJson), (status = 400, description = "Invalid file or parameter", body = crate::error::ErrorResponse), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse)))]
pub async fn create(
    State(state): State<ServerState>,
    identity: Identity,
    Path(c): Path<AgentPath>,
    params: Result<Query<UploadParameters>, QueryRejection>,
    request: axum::extract::Request,
) -> Result<(StatusCode, Json<FileJson>), ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    let Query(params) = params.map_err(|_| {
        ApiError::validation(
            "filename",
            "provide `?filename=<file name>` (and, if wanted, `name` and `description`)",
        )
    })?;

    let config = poph_files::FileConfig::default(state.config.blobs());
    let limit = usize::try_from(config.byte_limit).unwrap_or(usize::MAX);
    let bytes = axum::body::to_bytes(request.into_body(), limit)
        .await
        .map_err(|_| {
            ApiError::validation(
                "file",
                "invalid body or larger than the 16 MB per-file limit",
            )
        })?;

    let new_file = tokio::task::spawn_blocking(move || {
        let receive = poph_files::receive(&config, org, &params.filename, &bytes).map_err(
            |error| match error {
                poph_files::FileError::Empty
                | poph_files::FileError::Large { .. }
                | poph_files::FileError::UnsupportedType(_)
                | poph_files::FileError::MisleadingExtension { .. }
                | poph_files::FileError::Reading(_) => {
                    ApiError::validation("file", error.to_string())
                }
                _ => ApiError::internal(),
            },
        )?;
        let metadata = receive.metadata;
        let blob_path = metadata
            .blob_path
            .strip_prefix(&config.blob_folder)
            .map_err(|_| ApiError::internal())?
            .to_string_lossy()
            .replace('\\', "/");
        Ok::<_, ApiError>(NewLibraryFile {
            agent_id,
            name: if params.name.trim().is_empty() {
                metadata.original_name
            } else {
                params.name
            },
            description: params.description,
            mime: metadata.mime_real,
            size_bytes: metadata.size_bytes,
            sha256: metadata.sha256,
            blob_path,
        })
    })
    .await
    .map_err(|_| ApiError::internal())??;

    let file = state.store.library().create(org, new_file)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "create",
        "file_library",
        file.id.to_string(),
    )?;
    Ok((StatusCode::CREATED, Json(FileJson::from(&file))))
}
