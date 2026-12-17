use std::time::Instant;

use axum::Json;
use axum::Router;
use axum::extract::multipart::{Field, Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use poph_files::file_type::classify;
use poph_store::{HumanMessage, HumanMessageOutcome, NewAttachmentFile, NewHumanFile};
use poph_types::metrics::{MediaOutcome, MediaUploadSource};
use poph_types::{ConversationId, OrgId};
use serde::Deserialize;
use serde_json::json;
use utoipa::ToSchema;

use super::conversations::{display_name, require_visible};
use super::members::visibility_of;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub const MULTIPART_OVERHEAD_BYTES: u64 = 1024 * 1024;
const LIMIT_CLIENT_MESSAGE_ID: usize = 128;
const LIMIT_CAPTION_CHARS: usize = 1024;
const LIMIT_FORM_FIELD_BYTES: usize = 16 * 1024;
const EXTRACTION_STATUS: &str = "skipped";
const LOG_TARGET: &str = "poph_server::files";

pub fn route_body_limit(limit: u64) -> usize {
    usize::try_from(limit.saturating_add(MULTIPART_OVERHEAD_BYTES)).unwrap_or(usize::MAX)
}

pub fn routes(limit: u64) -> Router<ServerState> {
    let cap = route_body_limit(limit);
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/files",
            post(upload_conversation_file).layer(DefaultBodyLimit::max(cap)),
        )
        .route(
            "/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files",
            post(upload_internal_file).layer(DefaultBodyLimit::max(cap)),
        )
}

#[derive(Debug, Deserialize)]
pub struct FilesPath {
    org_id: String,
    conversation_id: String,
}

#[doc = " Documented body of `POST …/files` (multipart)."]
#[doc = ""]
#[doc = " The route reads the multipart by the field names; the type exists for the published contract."]
#[allow(dead_code)]
#[derive(Debug, ToSchema)]
#[schema(as = ConversationFileData)]
pub struct FileUploadData {
    #[doc = " The file (JPEG, PNG, WebP, GIF, PDF, DOCX, XLSX, PPTX or XLS). Exactly one `file` field."]
    #[schema(value_type = String, format = Binary)]
    pub file: Option<String>,
    #[doc = " Idempotency key of the message, 1 to 128 characters."]
    #[schema(min_length = 1, max_length = 128)]
    pub client_message_id: String,
    #[doc = " Optional caption, at most 1024 characters."]
    #[schema(max_length = 1024)]
    pub caption: Option<String>,
}

pub struct UploadedFile {
    display_name: String,
    mime: &'static str,
    bytes: Vec<u8>,
    client_message_id: String,
    caption: String,
}

struct StoredUpload {
    display_name: String,
    mime: &'static str,
    size_bytes: u64,
    sha256: String,
    blob_path: String,
    client_message_id: String,
    caption: String,
}

fn too_large(limit: u64) -> ApiError {
    ApiError::new(
        StatusCode::PAYLOAD_TOO_LARGE,
        "file_too_large",
        format!("the file exceeds the limit of {limit} bytes"),
    )
    .with_details(json!({ "limit_bytes": limit }))
}

fn invalid_multipart(error: MultipartError, limit: u64) -> ApiError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        return too_large(limit);
    }
    ApiError::invalid("invalid multipart body")
}

fn not_multipart() -> ApiError {
    ApiError::new(
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "invalid_body",
        "send the body as `multipart/form-data` with `file`, `client_message_id` and `caption`",
    )
}

async fn read_form_text(mut field: Field<'_>, limit: u64) -> Result<Option<String>, ApiError> {
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|error| invalid_multipart(error, limit))?
    {
        if bytes.len().saturating_add(chunk.len()) > LIMIT_FORM_FIELD_BYTES {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8(bytes).ok())
}

pub async fn read_upload(
    multipart: Result<Multipart, MultipartRejection>,
    limit: u64,
) -> Result<UploadedFile, ApiError> {
    let mut multipart = multipart.map_err(|_| not_multipart())?;
    let mut file: Option<(String, Vec<u8>)> = None;
    let mut client_field: Option<Option<String>> = None;
    let mut caption_field: Option<Option<String>> = None;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|error| invalid_multipart(error, limit))?
    {
        let field_name = field.name().map(str::to_owned);
        match field_name.as_deref() {
            Some("file") => {
                if file.is_some() {
                    return Err(ApiError::validation(
                        "file",
                        "send exactly one `file` field",
                    ));
                }
                let raw_name = field.file_name().unwrap_or("file");
                let display_name = poph_files::receiving::display_name(raw_name);
                let mut bytes: Vec<u8> = Vec::new();
                while let Some(chunk) = field
                    .chunk()
                    .await
                    .map_err(|error| invalid_multipart(error, limit))?
                {
                    if (bytes.len() as u64).saturating_add(chunk.len() as u64) > limit {
                        return Err(too_large(limit));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                file = Some((display_name, bytes));
            }
            Some("client_message_id") => {
                client_field = Some(read_form_text(field, limit).await?);
            }
            Some("caption") => {
                caption_field = Some(read_form_text(field, limit).await?);
            }
            _ => {}
        }
    }
    let Some((display_name, bytes)) = file else {
        return Err(ApiError::validation("file", "send one `file` field"));
    };
    if bytes.is_empty() {
        return Err(ApiError::validation("file", "the file is empty"));
    }
    let kind = classify(&bytes, &display_name).map_err(|error| {
        ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "file_type_not_accepted",
            error.to_string(),
        )
    })?;
    let client_message_id = match client_field {
        Some(Some(text)) => text.trim().to_owned(),
        _ => String::new(),
    };
    if client_message_id.is_empty() || client_message_id.chars().count() > LIMIT_CLIENT_MESSAGE_ID {
        return Err(ApiError::validation(
            "client_message_id",
            format!("provide 1 to {LIMIT_CLIENT_MESSAGE_ID} characters"),
        ));
    }
    let caption = match caption_field {
        None => String::new(),
        Some(Some(text)) => {
            let trimmed = text.trim().to_owned();
            if trimmed.chars().count() > LIMIT_CAPTION_CHARS {
                return Err(ApiError::validation(
                    "caption",
                    format!("provide at most {LIMIT_CAPTION_CHARS} characters"),
                ));
            }
            trimmed
        }
        Some(None) => {
            return Err(ApiError::validation(
                "caption",
                format!("provide at most {LIMIT_CAPTION_CHARS} characters"),
            ));
        }
    };
    Ok(UploadedFile {
        display_name,
        mime: kind.mime(),
        bytes,
        client_message_id,
        caption,
    })
}

fn elapsed_ms(started: Instant) -> u128 {
    started.elapsed().as_millis()
}

fn attachment_id_of(human: &HumanMessage) -> String {
    serde_json::from_str::<Vec<String>>(&human.message.attachments_json)
        .ok()
        .and_then(|ids| ids.into_iter().next())
        .unwrap_or_default()
}

async fn write_and_put(
    state: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    upload: UploadedFile,
) -> Result<StoredUpload, ApiError> {
    let started = Instant::now();
    let folder = state.config.blobs();
    let bytes = upload.bytes;
    let size_bytes = bytes.len() as u64;
    let written = tokio::task::spawn_blocking(move || {
        let written = poph_files::blob::write(&folder, org, &bytes);
        (written, bytes)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let (written, bytes) = written;
    let written = match written {
        Ok(written) => written,
        Err(error) => {
            tracing::warn!(
                target: LOG_TARGET,
                org = %org,
                conversation = %conversation,
                size_bytes,
                mime = upload.mime,
                outcome = "write_failed",
                reason = %error,
                latency_ms = elapsed_ms(started),
                "conversation file was not written to the local copy"
            );
            return Err(ApiError::internal());
        }
    };
    if let Err(error) = state
        .media()
        .put(org, &written.sha256, upload.mime, &bytes)
        .await
    {
        state
            .metrics
            .media
            .upload(MediaUploadSource::Console, MediaOutcome::Error);
        tracing::warn!(
            target: LOG_TARGET,
            org = %org,
            conversation = %conversation,
            size_bytes,
            mime = upload.mime,
            outcome = "storage_unavailable",
            error = %error,
            latency_ms = elapsed_ms(started),
            "conversation file could not be stored in the media store"
        );
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "storage_unavailable",
            "the media store is unavailable: try again later",
        ));
    }
    state
        .metrics
        .media
        .upload(MediaUploadSource::Console, MediaOutcome::Ok);
    let sha256 = written.sha256;
    let blob_path = format!("{org}/{sha256}");
    Ok(StoredUpload {
        display_name: upload.display_name,
        mime: upload.mime,
        size_bytes,
        sha256,
        blob_path,
        client_message_id: upload.client_message_id,
        caption: upload.caption,
    })
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/files", tag="conversations", operation_id="conversations_file_create", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body(content = inline(FileUploadData), content_type = "multipart/form-data"), responses((status=201, description="File stored as a human message, the attachment with `stored_at` and the `file` outbox item; the agent is paused; a closed conversation on an eligible channel reopens to the sender (`reopened: true`)", body=Value), (status=200, description="Identical repetition of `client_message_id`", body=Value), (status=400, description="Invalid multipart body, missing or empty `file`, or invalid `client_message_id` or `caption`", body=crate::error::ErrorResponse), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Conversation not found in the org or not visible", body=crate::error::ErrorResponse), (status=409, description="Conversation closed and not reopenable (internal, assistant or a non-eligible channel) (`conversation_closed`), channel without files (`files_not_supported`) or repeated key with another content (`idempotency_conflict`)", body=crate::error::ErrorResponse), (status=413, description="File above `max_file_bytes` (`file_too_large`)", body=crate::error::ErrorResponse), (status=415, description="File type not accepted (`file_type_not_accepted`)", body=crate::error::ErrorResponse), (status=503, description="Media store unavailable (`storage_unavailable`)", body=crate::error::ErrorResponse)))]
pub async fn upload_conversation_file(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FilesPath>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let started = Instant::now();
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let conversation = e.store.conversations().get(org, id)?;
    let visibility = visibility_of(&e, org, &ident)?;
    require_visible(&e, org, &visibility, &conversation)?;
    if conversation.channel != "whatsapp" {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "files_not_supported",
            "files are accepted only in WhatsApp conversations",
        ));
    }
    let upload = read_upload(multipart, e.media_limit()).await?;
    let stored = write_and_put(&e, org, id, upload).await?;
    let size_bytes = stored.size_bytes;
    let author_id = ident.actor_id();
    super::internal_chat::remember_own_name(&e, org, &ident)?;
    let author_name = display_name(&e, org, &ident)?;
    let outcome = e.store.messages().record_human_file(
        org,
        id,
        NewHumanFile {
            client_message_id: &stored.client_message_id,
            author_id: &author_id,
            author_name: &author_name,
            caption: &stored.caption,
            file: NewAttachmentFile {
                name: &stored.display_name,
                mime: stored.mime,
                size_bytes: stored.size_bytes,
                sha256: &stored.sha256,
                blob_path: &stored.blob_path,
                extracted_text: None,
                extraction_status: EXTRACTION_STATUS,
            },
            stored_at: Some(e.store.now()),
        },
    )?;
    let (status, human, repeated) = match outcome {
        HumanMessageOutcome::Stored(human) => (StatusCode::CREATED, human, false),
        HumanMessageOutcome::Repeated(human) => (StatusCode::OK, human, true),
        HumanMessageOutcome::Conflict => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "idempotency_conflict",
                "this client_message_id was already used for another content",
            ));
        }
        HumanMessageOutcome::ConversationClosed => {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "conversation_closed",
                format!("conversation `{id}` is closed: it does not take a human message"),
            ));
        }
        HumanMessageOutcome::ConversationMissing => {
            return Err(ApiError::not_found("conversation", &id.to_string()));
        }
    };
    tracing::info!(
        target: LOG_TARGET,
        org = %org,
        conversation = %id,
        attachment = %attachment_id_of(&human),
        size_bytes,
        mime = stored.mime,
        outcome = if repeated { "repeated" } else { "stored" },
        latency_ms = elapsed_ms(started),
        "conversation file recorded"
    );
    let payload = super::conversations::human_json(&e, org, &human, repeated)?;
    Ok((status, Json(payload)).into_response())
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files", tag="internal-chat", operation_id="internal_conversations_file_create", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body(content = inline(FileUploadData), content_type = "multipart/form-data"), responses((status=201, description="File message stored with its attachment: no outbox item and a `message.created` event", body=Value), (status=400, description="Invalid multipart body, missing or empty `file`, or invalid `client_message_id` or `caption`", body=crate::error::ErrorResponse), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Conversation outside the org or of another actor", body=crate::error::ErrorResponse), (status=413, description="File above `max_file_bytes` (`file_too_large`)", body=crate::error::ErrorResponse), (status=415, description="File type not accepted (`file_type_not_accepted`)", body=crate::error::ErrorResponse), (status=503, description="Media store unavailable (`storage_unavailable`)", body=crate::error::ErrorResponse)))]
pub async fn upload_internal_file(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<FilesPath>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let started = Instant::now();
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation_id = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let actor_id = ident.actor_id();
    e.store
        .internal_chat()
        .conversation_for(org, conversation_id, &actor_id)?;
    let upload = read_upload(multipart, e.media_limit()).await?;
    super::internal_chat::remember_own_name(&e, org, &ident)?;
    let author_name = super::internal_chat::author_name(&e, org, &ident)?;
    let stored = write_and_put(&e, org, conversation_id, upload).await?;
    let size_bytes = stored.size_bytes;
    let mime = stored.mime;
    let message = e.store.internal_chat().post_file(
        org,
        conversation_id,
        &actor_id,
        &author_name,
        &stored.caption,
        NewAttachmentFile {
            name: &stored.display_name,
            mime: stored.mime,
            size_bytes: stored.size_bytes,
            sha256: &stored.sha256,
            blob_path: &stored.blob_path,
            extracted_text: None,
            extraction_status: EXTRACTION_STATUS,
        },
        Some(e.store.now()),
    )?;
    super::audit::register(
        &e,
        &ident,
        Some(org),
        "message",
        "internal_conversation",
        conversation_id.to_string(),
    )?;
    let attachment = message
        .attachments
        .first()
        .map(|attachment| attachment.id.to_string())
        .unwrap_or_default();
    tracing::info!(
        target: LOG_TARGET,
        org = %org,
        conversation = %conversation_id,
        attachment = %attachment,
        size_bytes,
        mime,
        outcome = "stored",
        latency_ms = elapsed_ms(started),
        "internal conversation file recorded"
    );
    let names = std::collections::HashMap::from([(actor_id.clone(), author_name)]);
    let payload = super::internal_chat::message_json_for(&e, org, &message, &names);
    Ok((StatusCode::CREATED, Json(payload)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_limit_adds_one_mebibyte_of_multipart_overhead() {
        assert_eq!(route_body_limit(20_971_520), 20_971_520 + 1024 * 1024);
        assert_eq!(route_body_limit(1), 1 + 1024 * 1024);
    }
}
