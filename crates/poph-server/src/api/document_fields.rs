use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Body;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use poph_files::FileConfig;
use poph_files::document::{FILL_SUBCOMMAND, INSPECT_SUBCOMMAND};
use poph_store::{
    DocumentReason, DocumentStatus, DocumentTemplate, DocumentTemplateDraft, DocumentUsage,
    LIMIT_DOCUMENT_FIELDS, LibraryFile, StoreError,
};
use poph_types::{AgentId, DomainError, FileId, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

use super::if_match_version;
use super::library::FilePath;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const LIMIT_LABEL: usize = 80;
const LIMIT_KEY: usize = 100;
const AREA_TOLERANCE: f64 = 0.0001;
const EXTRACTOR_POLL: Duration = Duration::from_millis(5);
const MAX_EXTRACTOR_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = DocumentPageJson)]
pub struct PageJson {
    pub number: u32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[schema(as = DocumentFieldJson)]
pub struct FieldJson {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DocumentUsageJson)]
pub struct UsageJson {
    pub flow_id: String,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DocumentFieldsJson)]
pub struct FieldsJson {
    pub version: u64,
    pub status: String,
    pub reason: Option<String>,
    pub signed: bool,
    pub pages: Vec<PageJson>,
    pub fields: Vec<FieldJson>,
    pub used_by: Vec<UsageJson>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = DocumentFieldsBody)]
pub struct FieldsBody {
    pub fields: Vec<FieldJson>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = DocumentPreviewBody)]
pub struct PreviewBody {
    pub fields: Vec<FieldJson>,
    #[serde(default)]
    pub values: Value,
}

struct Inspected {
    status: DocumentStatus,
    reason: Option<DocumentReason>,
    signed: bool,
    pages: Vec<PageJson>,
}

enum ExtractorFailure {
    Unavailable(String),
    Document {
        reason: String,
        message: String,
        fields: Vec<String>,
    },
}

impl ExtractorFailure {
    fn into_inspect_error(self) -> ApiError {
        match self {
            ExtractorFailure::Unavailable(reason) => {
                tracing::error!(reason = %reason, "document inspection unavailable");
                ApiError::internal()
            }
            ExtractorFailure::Document { message, .. } => {
                tracing::warn!(reason = %message, "document inspection failed");
                ApiError::internal()
            }
        }
    }

    fn into_fill_error(self) -> ApiError {
        match self {
            ExtractorFailure::Unavailable(reason) => {
                tracing::error!(reason = %reason, "document fill unavailable");
                ApiError::internal()
            }
            ExtractorFailure::Document {
                reason,
                message,
                fields,
            } => {
                if reason == "text_does_not_fit" {
                    return ApiError::new(
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "text_does_not_fit",
                        message,
                    )
                    .with_details(json!({ "fields": fields }));
                }
                ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "document_unsupported",
                    format!("the document cannot be filled ({reason})"),
                )
                .with_details(json!({ "reason": reason }))
            }
        }
    }
}

fn invalid_fields(field: &str, reason: impl Into<String>) -> ApiError {
    let reason = reason.into();
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_document_fields",
        format!("field `{field}` is invalid: {reason}"),
    )
    .with_details(json!({ "field": field, "reason": reason }))
}

fn document_unsupported(reason: Option<&str>) -> ApiError {
    let reason = reason.unwrap_or("unsupported");
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "document_unsupported",
        format!("this document is not supported ({reason})"),
    )
    .with_details(json!({ "reason": reason }))
}

fn content_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "not_found",
        "the content of this file is not available",
    )
}

fn valid_key(key: &str) -> bool {
    if key.is_empty() || key.len() > LIMIT_KEY {
        return false;
    }
    let mut chars = key.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_'
    })
}

fn valid_area(field: &FieldJson) -> bool {
    let values = [field.x, field.y, field.w, field.h];
    if values.iter().any(|value| !value.is_finite()) {
        return false;
    }
    if field.w <= 0.0 || field.h <= 0.0 {
        return false;
    }
    if field.x < 0.0 || field.y < 0.0 {
        return false;
    }
    field.x + field.w <= 1.0 + AREA_TOLERANCE && field.y + field.h <= 1.0 + AREA_TOLERANCE
}

fn validate_fields(fields: &[FieldJson], page_count: usize) -> Result<(), ApiError> {
    if fields.len() > LIMIT_DOCUMENT_FIELDS {
        let reason = format!("use at most {LIMIT_DOCUMENT_FIELDS} fields");
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_document_fields",
            reason.clone(),
        )
        .with_details(json!({ "field": "fields", "reason": reason })));
    }
    let mut keys = BTreeSet::new();
    let mut labels = BTreeSet::new();
    for field in fields {
        if !valid_key(&field.key) {
            return Err(invalid_fields(
                "key",
                format!("`{}` must match [a-z][a-z0-9_]*", field.key),
            ));
        }
        if !keys.insert(field.key.clone()) {
            return Err(invalid_fields(
                "key",
                format!("duplicated key `{}`", field.key),
            ));
        }
        let label = field.label.trim();
        if label.is_empty() {
            return Err(invalid_fields("label", "cannot be empty"));
        }
        if label.chars().count() > LIMIT_LABEL {
            return Err(invalid_fields(
                "label",
                format!("use at most {LIMIT_LABEL} characters"),
            ));
        }
        if !labels.insert(label.to_lowercase()) {
            return Err(invalid_fields(
                "label",
                format!("duplicated label `{label}`"),
            ));
        }
        if !matches!(field.field_type.as_str(), "text" | "boolean") {
            return Err(invalid_fields(
                "type",
                format!("`{}` is not text or boolean", field.field_type),
            ));
        }
        if field.page == 0 || field.page as usize > page_count {
            return Err(invalid_fields(
                "page",
                format!("page {} does not exist in this document", field.page),
            ));
        }
        if !valid_area(field) {
            return Err(invalid_fields(
                "area",
                "the area must be inside the page, between 0 and 1",
            ));
        }
    }
    Ok(())
}

fn template_reason(text: &str) -> Option<DocumentReason> {
    match text {
        "encrypted" => Some(DocumentReason::Encrypted),
        "damaged" => Some(DocumentReason::Damaged),
        "not_pdf" => Some(DocumentReason::NotPdf),
        "too_many_pages" => Some(DocumentReason::TooManyPages),
        _ => None,
    }
}

fn run_extractor(files: &FileConfig, args: &[String]) -> Result<Vec<u8>, ExtractorFailure> {
    let program = files
        .effective_extractor_path()
        .map_err(|error| ExtractorFailure::Unavailable(error.to_string()))?;
    if !program.is_file() {
        return Err(ExtractorFailure::Unavailable(
            "the document processor is not available".to_owned(),
        ));
    }
    let mut child = Command::new(&program)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            ExtractorFailure::Unavailable(format!(
                "could not start the document processor ({})",
                error.kind()
            ))
        })?;
    let deadline = Instant::now() + files.extraction_time;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ExtractorFailure::Unavailable(
                        "the document processor took too long and was stopped".to_owned(),
                    ));
                }
                std::thread::sleep(EXTRACTOR_POLL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ExtractorFailure::Unavailable(
                    "the document processor could not be supervised".to_owned(),
                ));
            }
        }
    };
    let mut output = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        let mut limited = pipe.take(MAX_EXTRACTOR_OUTPUT + 1);
        let _ = limited.read_to_end(&mut output);
    }
    if !status.success() {
        return Err(ExtractorFailure::Unavailable(
            "the document processor stopped before finishing".to_owned(),
        ));
    }
    if output.len() as u64 > MAX_EXTRACTOR_OUTPUT {
        return Err(ExtractorFailure::Unavailable(
            "the document processor output exceeded the limit".to_owned(),
        ));
    }
    Ok(output)
}

fn parse_inspect_output(output: &[u8]) -> Result<Inspected, ExtractorFailure> {
    let value: Value = serde_json::from_slice(output).map_err(|_| {
        ExtractorFailure::Unavailable(
            "the document inspector returned an invalid response".to_owned(),
        )
    })?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("the document inspector failed")
            .to_owned();
        let reason = value
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("damaged")
            .to_owned();
        return Err(ExtractorFailure::Document {
            reason,
            message,
            fields: Vec::new(),
        });
    }
    let status = match value.get("status").and_then(Value::as_str) {
        Some("ready") => DocumentStatus::Ready,
        Some("unsupported") => DocumentStatus::Unsupported,
        _ => {
            return Err(ExtractorFailure::Unavailable(
                "the document inspector returned an unknown status".to_owned(),
            ));
        }
    };
    let reason = match value.get("reason").and_then(Value::as_str) {
        Some(text) => Some(template_reason(text).ok_or_else(|| {
            ExtractorFailure::Unavailable(
                "the document inspector returned an unknown reason".to_owned(),
            )
        })?),
        None => None,
    };
    let signed = value
        .get("signed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let pages = match value.get("pages").cloned() {
        Some(raw) => serde_json::from_value(raw).map_err(|_| {
            ExtractorFailure::Unavailable(
                "the document inspector returned invalid pages".to_owned(),
            )
        })?,
        None => Vec::new(),
    };
    Ok(Inspected {
        status,
        reason,
        signed,
        pages,
    })
}

fn inspect_path(files: &FileConfig, input: &Path) -> Result<Inspected, ExtractorFailure> {
    let args = vec![
        INSPECT_SUBCOMMAND.to_owned(),
        files.extraction_memory_bytes.to_string(),
        input.to_string_lossy().into_owned(),
    ];
    let output = run_extractor(files, &args)?;
    parse_inspect_output(&output)
}

fn parse_fill_output(output: &[u8]) -> Result<(), ExtractorFailure> {
    let value: Value = serde_json::from_slice(output).map_err(|_| {
        ExtractorFailure::Unavailable("the document filler returned an invalid response".to_owned())
    })?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    let reason = value
        .get("reason")
        .and_then(Value::as_str)
        .unwrap_or("damaged")
        .to_owned();
    let message = value
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("the document filler failed")
        .to_owned();
    let fields = value
        .get("fields")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Err(ExtractorFailure::Document {
        reason,
        message,
        fields,
    })
}

fn fill_path(
    files: &FileConfig,
    input: &Path,
    request: &[u8],
) -> Result<Vec<u8>, ExtractorFailure> {
    let folder = std::env::temp_dir().join(format!(
        "poph-document-fill-{}-{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    ));
    fs::create_dir_all(&folder).map_err(|error| {
        ExtractorFailure::Unavailable(format!(
            "could not prepare the document folder ({})",
            error.kind()
        ))
    })?;
    let result = (|| {
        let request_path = folder.join("request.json");
        let output_path = folder.join("filled.pdf");
        fs::write(&request_path, request).map_err(|error| {
            ExtractorFailure::Unavailable(format!(
                "could not write the fill request ({})",
                error.kind()
            ))
        })?;
        let args = vec![
            FILL_SUBCOMMAND.to_owned(),
            files.extraction_memory_bytes.to_string(),
            input.to_string_lossy().into_owned(),
            output_path.to_string_lossy().into_owned(),
            request_path.to_string_lossy().into_owned(),
        ];
        let output = run_extractor(files, &args)?;
        parse_fill_output(&output)?;
        fs::read(&output_path).map_err(|_| {
            ExtractorFailure::Unavailable("the filled document was not produced".to_owned())
        })
    })();
    let _ = fs::remove_dir_all(&folder);
    result
}

fn blob_file(files: &FileConfig, org: OrgId, sha256: &str) -> Result<PathBuf, ApiError> {
    let valid = sha256.len() == 64
        && sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if !valid {
        return Err(content_unavailable());
    }
    let path = files.blob_folder.join(org.to_string()).join(sha256);
    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => Ok(path),
        _ => Err(content_unavailable()),
    }
}

fn is_pdf(mime: &str) -> bool {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("application/pdf")
}

fn load_file(
    state: &ServerState,
    org: OrgId,
    agent_id: AgentId,
    file_id: FileId,
) -> Result<LibraryFile, ApiError> {
    super::integrations::reject_reserved_agent(&state.store, org, agent_id)?;
    Ok(state.store.library().get(org, agent_id, file_id)?)
}

async fn inspect_file(
    state: &ServerState,
    org: OrgId,
    file: &LibraryFile,
) -> Result<Inspected, ApiError> {
    let files = state.files.clone();
    let path = blob_file(&files, org, &file.sha256)?;
    if !is_pdf(&file.mime) {
        return Ok(Inspected {
            status: DocumentStatus::Unsupported,
            reason: Some(DocumentReason::NotPdf),
            signed: false,
            pages: Vec::new(),
        });
    }
    tokio::task::spawn_blocking(move || inspect_path(&files, &path))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(ExtractorFailure::into_inspect_error)
}

async fn ensure_template(
    state: &ServerState,
    org: OrgId,
    file: &LibraryFile,
    actor: String,
) -> Result<DocumentTemplate, ApiError> {
    if let Some(template) = state.store.document_templates().get(org, file.id)? {
        return Ok(template);
    }
    let inspected = inspect_file(state, org, file).await?;
    let pages_json = serde_json::to_string(&inspected.pages).map_err(|_| ApiError::internal())?;
    let draft = DocumentTemplateDraft {
        status: inspected.status,
        reason: inspected.reason,
        signed: inspected.signed,
        pages_json,
        fields_json: "[]".to_owned(),
        updated_by: actor,
    };
    match state
        .store
        .document_templates()
        .save(org, file.id, 0, draft)
    {
        Ok(template) => Ok(template),
        Err(StoreError::Domain(DomainError::VersionConflict { .. })) => state
            .store
            .document_templates()
            .get(org, file.id)?
            .ok_or_else(ApiError::internal),
        Err(error) => Err(error.into()),
    }
}

fn fields_response(
    template: &DocumentTemplate,
    usage: &DocumentUsage,
) -> Result<Response, ApiError> {
    let pages: Vec<PageJson> =
        serde_json::from_str(&template.pages_json).map_err(|_| ApiError::internal())?;
    let fields: Vec<FieldJson> =
        serde_json::from_str(&template.fields_json).map_err(|_| ApiError::internal())?;
    let body = FieldsJson {
        version: template.version,
        status: template.status.as_text().to_owned(),
        reason: template.reason.map(|reason| reason.as_text().to_owned()),
        signed: template.signed,
        pages,
        fields,
        used_by: usage
            .flows
            .iter()
            .map(|flow| UsageJson {
                flow_id: flow.flow_id.to_string(),
                name: flow.name.clone(),
            })
            .collect(),
    };
    let etag = HeaderValue::from_str(&format!("\"{}\"", template.version))
        .map_err(|_| ApiError::internal())?;
    let mut response = Json(body).into_response();
    response.headers_mut().insert(header::ETAG, etag);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[doc = " Reads the variable fields of a library PDF, inspecting and storing the template on first read."]
#[utoipa::path(get, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields", tag = "documents", operation_id = "document_fields_show", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path)), responses((status = 200, description = "Fields of the document, with the version in the ETag header", body = FieldsJson), (status = 403, description = "Org of another token", body = crate::error::ErrorResponse), (status = 404, description = "File or content not found", body = crate::error::ErrorResponse)))]
pub async fn show(
    State(state): State<ServerState>,
    identity: Identity,
    AxumPath(c): AxumPath<FilePath>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let file_id = parse_path_id::<FileId>(&c.file_id)?;
    let file = load_file(&state, org, agent_id, file_id)?;
    let template = ensure_template(&state, org, &file, identity.actor_id()).await?;
    let usage = state.store.document_templates().usage(org, file_id)?;
    fields_response(&template, &usage)
}

#[doc = " Saves the variable fields of a library PDF. Requires `If-Match` with the version read before."]
#[utoipa::path(put, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields", tag = "documents", operation_id = "document_fields_save", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path), ("If-Match" = String, Header, description = "Version read before in the GET or ETag")), request_body = FieldsBody, responses((status = 200, description = "Saved fields, with the new version in the ETag header", body = FieldsJson), (status = 403, description = "Org of another token or read-only token", body = crate::error::ErrorResponse), (status = 404, description = "File or content not found", body = crate::error::ErrorResponse), (status = 412, description = "If-Match with an old version", body = crate::error::ErrorResponse), (status = 422, description = "Invalid fields or unsupported document", body = crate::error::ErrorResponse)))]
pub async fn save(
    State(state): State<ServerState>,
    identity: Identity,
    AxumPath(c): AxumPath<FilePath>,
    headers: HeaderMap,
    body: Result<Json<FieldsBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let file_id = parse_path_id::<FileId>(&c.file_id)?;
    let expected = if_match_version(&headers, "document fields")?;
    let Json(body) = body.map_err(|_| ApiError::invalid("invalid fields JSON body"))?;
    let file = load_file(&state, org, agent_id, file_id)?;
    let current = state.store.document_templates().get(org, file_id)?;
    let (pages, status, reason, signed, pages_json) = match current {
        Some(template) => {
            if template.status == DocumentStatus::Unsupported {
                return Err(document_unsupported(
                    template.reason.map(|reason| reason.as_text()),
                ));
            }
            let pages: Vec<PageJson> =
                serde_json::from_str(&template.pages_json).map_err(|_| ApiError::internal())?;
            (
                pages,
                template.status,
                template.reason,
                template.signed,
                template.pages_json,
            )
        }
        None => {
            let inspected = inspect_file(&state, org, &file).await?;
            if inspected.status == DocumentStatus::Unsupported {
                return Err(document_unsupported(
                    inspected.reason.map(|reason| reason.as_text()),
                ));
            }
            let pages_json =
                serde_json::to_string(&inspected.pages).map_err(|_| ApiError::internal())?;
            (
                inspected.pages,
                inspected.status,
                inspected.reason,
                inspected.signed,
                pages_json,
            )
        }
    };
    validate_fields(&body.fields, pages.len())?;
    let fields_json = serde_json::to_string(&body.fields).map_err(|_| ApiError::internal())?;
    let draft = DocumentTemplateDraft {
        status,
        reason,
        signed,
        pages_json,
        fields_json,
        updated_by: identity.actor_id(),
    };
    let template = state
        .store
        .document_templates()
        .save(org, file_id, expected, draft)?;
    super::audit::register(
        &state,
        &identity,
        Some(org),
        "update",
        "document_template",
        file_id.to_string(),
    )?;
    let usage = state.store.document_templates().usage(org, file_id)?;
    fields_response(&template, &usage)
}

#[doc = " Generates a preview PDF with the given field values, writing neither a file nor a template."]
#[utoipa::path(post, path = "/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields/preview", tag = "documents", operation_id = "document_fields_preview", security(("bearer" = [])), params(("org_id" = String, Path), ("agent_id" = String, Path), ("file_id" = String, Path)), request_body = PreviewBody, responses((status = 200, description = "Filled PDF preview", body = Vec<u8>, content_type = "application/pdf"), (status = 403, description = "Org of another token or read-only token", body = crate::error::ErrorResponse), (status = 404, description = "File or content not found", body = crate::error::ErrorResponse), (status = 422, description = "Invalid fields, unsupported document or text that does not fit", body = crate::error::ErrorResponse)))]
pub async fn preview(
    State(state): State<ServerState>,
    identity: Identity,
    AxumPath(c): AxumPath<FilePath>,
    body: Result<Json<PreviewBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    identity.require_org(org)?;
    let agent_id = parse_path_id::<AgentId>(&c.agent_id)?;
    let file_id = parse_path_id::<FileId>(&c.file_id)?;
    let Json(body) = body.map_err(|_| ApiError::invalid("invalid preview JSON body"))?;
    let values = match body.values {
        Value::Null => Map::new(),
        Value::Object(map) => map,
        _ => return Err(ApiError::invalid("`values` must be an object")),
    };
    let file = load_file(&state, org, agent_id, file_id)?;
    let pages = match state.store.document_templates().get(org, file_id)? {
        Some(template) => {
            if template.status == DocumentStatus::Unsupported {
                return Err(document_unsupported(
                    template.reason.map(|reason| reason.as_text()),
                ));
            }
            serde_json::from_str::<Vec<PageJson>>(&template.pages_json)
                .map_err(|_| ApiError::internal())?
        }
        None => {
            let inspected = inspect_file(&state, org, &file).await?;
            if inspected.status == DocumentStatus::Unsupported {
                return Err(document_unsupported(
                    inspected.reason.map(|reason| reason.as_text()),
                ));
            }
            inspected.pages
        }
    };
    validate_fields(&body.fields, pages.len())?;
    let request = serde_json::to_vec(&json!({
        "fields": body.fields,
        "values": Value::Object(values),
    }))
    .map_err(|_| ApiError::internal())?;
    let files = state.files.clone();
    let input = blob_file(&files, org, &file.sha256)?;
    let pdf = tokio::task::spawn_blocking(move || fill_path(&files, &input, &request))
        .await
        .map_err(|_| ApiError::internal())?
        .map_err(ExtractorFailure::into_fill_error)?;
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/pdf")
        .header(
            header::CONTENT_DISPOSITION,
            "inline; filename=\"preview.pdf\"",
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(pdf))
        .map_err(|_| ApiError::internal())?;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}
