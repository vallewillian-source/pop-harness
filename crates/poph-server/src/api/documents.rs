use axum::Json;
use axum::extract::{Path as AxumPath, Query, State};
use poph_store::{Agent, DocumentStatus, DocumentTemplate, LibraryFile, Page, Store, StoreError};
use poph_types::{DomainError, FileId, OrgId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::orgs::OrgPath;
use super::{ListJson, PageQuery, next_cursor};
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const BATCH_LIMIT: u32 = 200;
const PDF_MIME: &str = "application/pdf";

#[derive(Debug, Deserialize)]
pub struct DocumentPath {
    pub org_id: String,
    pub file_id: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DocumentAgentJson)]
pub struct DocumentAgentJson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DocumentSummaryFieldJson)]
pub struct DocumentSummaryFieldJson {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    pub page: u32,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DocumentJson)]
pub struct DocumentJson {
    pub id: String,
    pub name: String,
    pub agent: DocumentAgentJson,
    pub status: String,
    pub version: u64,
    pub fields: Vec<DocumentSummaryFieldJson>,
}

#[derive(Debug, Deserialize)]
pub struct DocumentsQuery {
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct StoredField {
    key: String,
    label: String,
    #[serde(rename = "type")]
    field_type: String,
    page: u32,
}

fn is_pdf(mime: &str) -> bool {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case(PDF_MIME)
}

fn document_json(
    file: &LibraryFile,
    agent: &Agent,
    template: Option<&DocumentTemplate>,
) -> Result<DocumentJson, ApiError> {
    let (status, version, fields) = match template {
        Some(template) => {
            let stored: Vec<StoredField> =
                serde_json::from_str(&template.fields_json).map_err(|_| ApiError::internal())?;
            (
                template.status.as_text().to_owned(),
                template.version,
                stored
                    .into_iter()
                    .map(|field| DocumentSummaryFieldJson {
                        key: field.key,
                        label: field.label,
                        field_type: field.field_type,
                        page: field.page,
                    })
                    .collect(),
            )
        }
        None => (DocumentStatus::Ready.as_text().to_owned(), 0, Vec::new()),
    };
    Ok(DocumentJson {
        id: file.id.to_string(),
        name: file.name.clone(),
        agent: DocumentAgentJson {
            id: agent.id.to_string(),
            name: agent.name.clone(),
        },
        status,
        version,
        fields,
    })
}

fn all_agents(store: &Store, org: OrgId) -> Result<Vec<Agent>, ApiError> {
    let mut agents = Vec::new();
    let mut after = None;
    loop {
        let batch = store.agents().list(
            org,
            Page {
                after,
                limit: BATCH_LIMIT,
            },
        )?;
        let count = batch.len();
        after = batch.last().map(|agent| agent.id.as_uuid());
        agents.extend(batch);
        if count < BATCH_LIMIT as usize {
            break;
        }
    }
    Ok(agents)
}

#[doc = " Lists the PDF documents of the organization across all its agents."]
#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/documents", tag = "documents", operation_id = "documents_list", security(("bearer" = [])), params(("org_id" = String, Path), ("search" = Option<String>, Query), ("limit" = Option<u32>, Query), ("cursor" = Option<String>, Query)), responses((status = 200, description = "PDF documents of the org", body = ListJson<DocumentJson>), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse)))]
pub async fn list(
    State(state): State<ServerState>,
    identity: Identity,
    AxumPath(c): AxumPath<OrgPath>,
    Query(query): Query<DocumentsQuery>,
) -> Result<Json<ListJson<DocumentJson>>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let page = PageQuery {
        limit: query.limit,
        cursor: query.cursor,
    }
    .page()?;
    let needle = query
        .search
        .as_deref()
        .map(|text| text.trim().to_lowercase())
        .filter(|text| !text.is_empty());
    let agents = all_agents(&state.store, org)?;
    let mut documents: Vec<DocumentJson> = Vec::new();
    for agent in &agents {
        let mut after = None;
        loop {
            let files = state.store.library().list(
                org,
                agent.id,
                Page {
                    after,
                    limit: BATCH_LIMIT,
                },
            )?;
            let count = files.len();
            after = files.last().map(|file| file.id.as_uuid());
            for file in files {
                if !is_pdf(&file.mime) {
                    continue;
                }
                if let Some(needle) = &needle {
                    let matches_name = file.name.to_lowercase().contains(needle);
                    let matches_agent = agent.name.to_lowercase().contains(needle);
                    if !matches_name && !matches_agent {
                        continue;
                    }
                }
                let template = state.store.document_templates().get(org, file.id)?;
                documents.push(document_json(&file, agent, template.as_ref())?);
            }
            if count < BATCH_LIMIT as usize {
                break;
            }
        }
    }
    documents.sort_by(|left, right| left.id.cmp(&right.id));
    let after = page.after.map(|id| id.to_string());
    let mut items: Vec<DocumentJson> = documents
        .into_iter()
        .filter(|document| {
            after
                .as_ref()
                .is_none_or(|after| document.id.as_str() > after.as_str())
        })
        .collect();
    items.truncate(page.limit as usize);
    let next_cursor = next_cursor(&items, page.limit, |document| document.id.clone());
    Ok(Json(ListJson { items, next_cursor }))
}

#[doc = " Shows one PDF document of the organization."]
#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/documents/{file_id}", tag = "documents", operation_id = "documents_show", security(("bearer" = [])), params(("org_id" = String, Path), ("file_id" = String, Path)), responses((status = 200, description = "Document", body = DocumentJson), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse), (status = 404, description = "Document not found", body = crate::error::ErrorResponse)))]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    AxumPath(c): AxumPath<DocumentPath>,
) -> Result<Json<DocumentJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let file_id = parse_path_id::<FileId>(&c.file_id)?;
    let file = match state.store.library().by_id(org, file_id) {
        Ok(file) => file,
        Err(StoreError::Domain(DomainError::NotFound { .. })) => {
            return Err(ApiError::not_found("document", &file_id.to_string()));
        }
        Err(error) => return Err(error.into()),
    };
    if !is_pdf(&file.mime) {
        return Err(ApiError::not_found("document", &file_id.to_string()));
    }
    let agent = state.store.agents().get(org, file.agent_id)?;
    let template = state.store.document_templates().get(org, file.id)?;
    Ok(Json(document_json(&file, &agent, template.as_ref())?))
}
