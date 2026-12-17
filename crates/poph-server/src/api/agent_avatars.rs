use axum::body::Body;
use axum::extract::multipart::{Field, Multipart, MultipartError, MultipartRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use poph_files::agent_avatar::{AvatarImageError, validate_and_sanitize};
use poph_media::MediaError;
use poph_store::AgentAvatarMetadata;
use poph_types::{
    AgentAvatarColor, AgentId, MAX_AGENT_AVATAR_BYTES, MAX_AGENT_AVATAR_DIMENSION, OrgId,
};
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::agents::agent_json;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub const BODY_LIMIT: usize = MAX_AGENT_AVATAR_BYTES as usize + 262_144;
const LIMIT_FORM_FIELD_BYTES: usize = 16 * 1024;
const AVATAR_CSP: &str = "default-src 'none'; sandbox";
const CACHE_IMMUTABLE: &str = "private, max-age=31536000, immutable";
const CACHE_REVALIDATE: &str = "private, no-cache";

#[derive(Debug, Deserialize)]
pub struct AgentAvatarPath {
    org_id: String,
    agent_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct AvatarQuery {
    v: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, ToSchema)]
#[schema(as = AgentAvatarUploadData)]
pub struct AgentAvatarUploadData {
    #[schema(value_type = String, format = Binary)]
    pub file: Option<String>,
    pub border_color: Option<String>,
}

fn avatar_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "avatar_unavailable",
        "no avatar is available for this agent",
    )
}

fn storage_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "storage_unavailable",
        "the media store is unavailable: try again later",
    )
}

fn too_large() -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "file_too_large",
        format!("the file exceeds the limit of {MAX_AGENT_AVATAR_BYTES} bytes"),
    )
    .with_details(json!({ "limit_bytes": MAX_AGENT_AVATAR_BYTES }))
}

fn image_error(error: AvatarImageError) -> ApiError {
    match error {
        AvatarImageError::Empty => ApiError::validation("file", "the file is empty"),
        AvatarImageError::TooLarge { limit_bytes } => ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "file_too_large",
            format!("the image exceeds the limit of {limit_bytes} bytes"),
        )
        .with_details(json!({ "limit_bytes": limit_bytes })),
        AvatarImageError::UnsupportedType => ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "file_type_not_accepted",
            "the content is not a PNG, JPEG or WebP image",
        ),
        AvatarImageError::DimensionsTooLarge {
            width,
            height,
            limit,
        } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "dimensions_too_large",
            format!("the image is {width}x{height} and the limit is {limit}x{limit}"),
        )
        .with_details(json!({ "width": width, "height": height, "limit": limit })),
        AvatarImageError::Truncated | AvatarImageError::InvalidDimensions => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_image",
            error.to_string(),
        ),
    }
}

fn if_match_optional(headers: &HeaderMap) -> Result<Option<u64>, ApiError> {
    let Some(value) = headers.get(header::IF_MATCH) else {
        return Ok(None);
    };
    let text = value
        .to_str()
        .map_err(|_| ApiError::invalid("If-Match is not ASCII text"))?;
    let clean = text
        .trim()
        .trim_start_matches("W/")
        .trim_matches('"')
        .trim();
    clean.parse::<u64>().map(Some).map_err(|_| {
        ApiError::invalid(format!(
            "If-Match `{text}` is not a numeric version (e.g.: 3)"
        ))
        .with_details(json!({ "header": "If-Match", "value": text }))
    })
}

fn if_none_match_matches(headers: &HeaderMap, version: &str) -> bool {
    let Some(value) = headers.get(header::IF_NONE_MATCH) else {
        return false;
    };
    let Ok(text) = value.to_str() else {
        return false;
    };
    let expected = format!("\"{version}\"");
    text.split(',').any(|candidate| {
        let candidate = candidate.trim();
        candidate == "*" || candidate.trim_start_matches("W/").trim() == expected
    })
}

fn cache_headers(headers: &mut HeaderMap, etag: HeaderValue, cache_control: &'static str) {
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    headers.insert(header::ETAG, etag);
    headers.insert(header::VARY, HeaderValue::from_static("Authorization"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(AVATAR_CSP),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
}

async fn cleanup_avatar(state: &ServerState, org: OrgId, sha: &str) {
    match state.store.agents().count_avatar_refs(org, sha) {
        Ok(0) => {
            if let Err(error) = state.media().delete_agent_avatar(org, sha).await {
                tracing::warn!(org = %org, outcome = "avatar_cleanup_failed", reason = %error, "agent avatar object could not be deleted");
            }
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(org = %org, outcome = "avatar_cleanup_failed", reason = %error, "agent avatar references could not be counted");
        }
    }
}

fn border_change(raw: &Option<String>) -> Result<Option<Option<String>>, ApiError> {
    match raw {
        None => Ok(None),
        Some(text) if text.is_empty() => Ok(Some(None)),
        Some(text) => match AgentAvatarColor::parse(text) {
            Some(_) => Ok(Some(Some(text.clone()))),
            None => Err(ApiError::validation(
                "border_color",
                format!(
                    "unknown value `{text}`; accepted: {}",
                    AgentAvatarColor::ALL
                        .iter()
                        .map(|color| color.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )),
        },
    }
}

fn invalid_multipart(error: MultipartError) -> ApiError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return too_large();
    }
    ApiError::invalid("invalid multipart body")
}

fn not_multipart() -> ApiError {
    ApiError::new(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "invalid_body",
        "send the body as `multipart/form-data` with `file` and an optional `border_color`",
    )
}

async fn read_form_text(field: &mut Field<'_>) -> Result<String, ApiError> {
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = field.chunk().await.map_err(invalid_multipart)? {
        if bytes.len().saturating_add(chunk.len()) > LIMIT_FORM_FIELD_BYTES {
            return Err(ApiError::validation(
                "border_color",
                "provide at most 16384 bytes",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| ApiError::validation("border_color", "send text"))
}

struct Upload {
    bytes: Vec<u8>,
    border: Option<String>,
}

async fn read_upload(multipart: Result<Multipart, MultipartRejection>) -> Result<Upload, ApiError> {
    let mut multipart = multipart.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            too_large()
        } else {
            not_multipart()
        }
    })?;
    let mut file: Option<Vec<u8>> = None;
    let mut border: Option<String> = None;
    while let Some(mut field) = multipart.next_field().await.map_err(invalid_multipart)? {
        match field.name() {
            Some("file") => {
                if file.is_some() {
                    return Err(ApiError::validation(
                        "file",
                        "send exactly one `file` field",
                    ));
                }
                let mut bytes: Vec<u8> = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(invalid_multipart)? {
                    if bytes.len() as u64 + chunk.len() as u64 > MAX_AGENT_AVATAR_BYTES {
                        return Err(too_large());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                file = Some(bytes);
            }
            Some("border_color") => {
                border = Some(read_form_text(&mut field).await?);
            }
            _ => {}
        }
    }
    let Some(bytes) = file else {
        return Err(ApiError::validation("file", "send one `file` field"));
    };
    Ok(Upload { bytes, border })
}

#[utoipa::path(operation_id = "agents_avatar_show", get, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar", tag="agents", params(("org_id"=String, Path), ("agent_id"=String, Path), ("v"=Option<String>, Query), ("If-None-Match"=Option<String>, Header)), security(("bearer"=[])), responses((status=200, description="Avatar image bytes with the stored image Content-Type", body=Vec<u8>, content_type="image/*"), (status=304, description="Avatar not modified: the ETag matches If-None-Match"), (status=404, description="Agent not found or avatar unavailable", body=crate::error::ErrorResponse)))]
pub async fn show(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<AgentAvatarPath>,
    Query(query): Query<AvatarQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<AgentId>(&path.agent_id)?;
    super::integrations::reject_reserved_agent(&state.store, org, id)?;
    let agent = state.store.agents().get(org, id)?;
    let (Some(sha), Some(mime), Some(version)) = (
        agent.avatar_sha256.clone(),
        agent.avatar_mime.clone(),
        agent.avatar_version.clone(),
    ) else {
        return Err(avatar_unavailable());
    };
    let etag =
        HeaderValue::from_str(&format!("\"{version}\"")).map_err(|_| ApiError::internal())?;
    let cache_control = if query.v.as_deref() == Some(version.as_str()) {
        CACHE_IMMUTABLE
    } else {
        CACHE_REVALIDATE
    };
    if if_none_match_matches(&headers, &version) {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        cache_headers(response.headers_mut(), etag, cache_control);
        return Ok(response);
    }
    let bytes = state
        .media()
        .get_agent_avatar(org, &sha, MAX_AGENT_AVATAR_BYTES)
        .await
        .map_err(|error| match error {
            MediaError::NotFound | MediaError::TooLarge => avatar_unavailable(),
            other => {
                tracing::warn!(org = %org, agent = %id, outcome = "storage_unavailable", reason = %other, "agent avatar could not be read from the media store");
                storage_unavailable()
            }
        })?;
    let mime = HeaderValue::from_str(&mime).map_err(|_| ApiError::internal())?;
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, mime);
    out.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("inline; filename=\"avatar\""),
    );
    cache_headers(out, etag, cache_control);
    Ok(response)
}

#[utoipa::path(operation_id = "agents_avatar_upload", put, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar", tag="agents", params(("org_id"=String, Path), ("agent_id"=String, Path), ("If-Match"=Option<String>, Header)), security(("bearer"=[])), request_body(content=inline(AgentAvatarUploadData), content_type="multipart/form-data"), responses((status=200, description="Agent with the new avatar", body=Value), (status=400, description="Invalid multipart body, missing or empty file, or unknown border color", body=crate::error::ErrorResponse), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Agent not found", body=crate::error::ErrorResponse), (status=412, description="Version conflict", body=crate::error::ErrorResponse), (status=413, description="File above the limit (`file_too_large`)", body=crate::error::ErrorResponse), (status=415, description="File type not accepted (`file_type_not_accepted`)", body=crate::error::ErrorResponse), (status=422, description="Invalid image or dimensions (`invalid_image`, `dimensions_too_large`)", body=crate::error::ErrorResponse), (status=503, description="Media store unavailable (`storage_unavailable`)", body=crate::error::ErrorResponse)))]
pub async fn upload(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<AgentAvatarPath>,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<axum::Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<AgentId>(&path.agent_id)?;
    let expected_header = if_match_optional(&headers)?;
    super::integrations::reject_reserved_agent(&state.store, org, id)?;
    let agent = state.store.agents().get(org, id)?;
    let expected = expected_header.unwrap_or(agent.version);
    let old_sha = agent.avatar_sha256.clone();
    let upload = read_upload(multipart).await?;
    let change = border_change(&upload.border)?;
    let sanitized = validate_and_sanitize(
        &upload.bytes,
        MAX_AGENT_AVATAR_BYTES as usize,
        MAX_AGENT_AVATAR_DIMENSION,
    )
    .map_err(image_error)?;
    state
        .media()
        .put_agent_avatar(org, &sanitized.sha256, sanitized.mime, &sanitized.bytes)
        .await
        .map_err(|error| {
            tracing::warn!(org = %org, agent = %id, outcome = "storage_unavailable", reason = %error, "agent avatar could not be stored in the media store");
            storage_unavailable()
        })?;
    let metadata = AgentAvatarMetadata {
        sha256: sanitized.sha256.clone(),
        mime: sanitized.mime.to_owned(),
        size_bytes: sanitized.bytes.len() as u64,
        version: sanitized.version.clone(),
    };
    match state
        .store
        .agents()
        .set_avatar(org, id, expected, metadata, change)
    {
        Ok(updated) => {
            if let Some(old) = old_sha.as_deref()
                && old != sanitized.sha256
            {
                cleanup_avatar(&state, org, old).await;
            }
            super::audit::register(&state, &ident, Some(org), "update", "agent", id.to_string())?;
            Ok(axum::Json(agent_json(&updated)))
        }
        Err(error) => {
            cleanup_avatar(&state, org, &sanitized.sha256).await;
            Err(error.into())
        }
    }
}

#[utoipa::path(operation_id = "agents_avatar_remove", delete, path="/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar", tag="agents", params(("org_id"=String, Path), ("agent_id"=String, Path), ("If-Match"=Option<String>, Header)), security(("bearer"=[])), responses((status=200, description="Agent without avatar", body=Value), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Agent not found", body=crate::error::ErrorResponse), (status=412, description="Version conflict", body=crate::error::ErrorResponse)))]
pub async fn remove(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<AgentAvatarPath>,
    headers: HeaderMap,
) -> Result<axum::Json<Value>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<AgentId>(&path.agent_id)?;
    let expected_header = if_match_optional(&headers)?;
    super::integrations::reject_reserved_agent(&state.store, org, id)?;
    let agent = state.store.agents().get(org, id)?;
    let expected = expected_header.unwrap_or(agent.version);
    let old_sha = agent.avatar_sha256.clone();
    let updated = state.store.agents().clear_avatar(org, id, expected)?;
    if let Some(sha) = old_sha.as_deref() {
        cleanup_avatar(&state, org, sha).await;
    }
    super::audit::register(&state, &ident, Some(org), "update", "agent", id.to_string())?;
    Ok(axum::Json(agent_json(&updated)))
}
