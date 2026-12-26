use std::io::Read as _;
use std::path::{Path as FsPath, PathBuf};
use std::time::Instant;

use axum::Json;
use axum::Router;
use axum::extract::multipart::{Field, Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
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
const CLASSIFY_PREFIX_BYTES: usize = 1024 * 1024;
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
    #[doc = " The file (image, PDF, Office, OpenDocument, text, audio or video; executables, scripts, SVG and archives are refused). Exactly one `file` field."]
    #[schema(value_type = String, format = Binary)]
    pub file: Option<String>,
    #[doc = " Idempotency key of the message, 1 to 128 characters."]
    #[schema(min_length = 1, max_length = 128)]
    pub client_message_id: String,
    #[doc = " Optional caption, at most 1024 characters."]
    #[schema(max_length = 1024)]
    pub caption: Option<String>,
    #[doc = " Optional id of a message of the same conversation that this file replies to."]
    #[schema(max_length = 64)]
    pub reply_to_message_id: Option<String>,
}

pub struct UploadedFile {
    display_name: String,
    mime: &'static str,
    size_bytes: u64,
    path: TempPath,
    client_message_id: String,
    caption: String,
    reply_to_message_id: Option<String>,
}

struct TempPath(PathBuf);

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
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
    temp_folder: &FsPath,
) -> Result<UploadedFile, ApiError> {
    let mut multipart = multipart.map_err(|_| not_multipart())?;
    let mut file: Option<(String, TempPath, u64)> = None;
    let mut client_field: Option<Option<String>> = None;
    let mut caption_field: Option<Option<String>> = None;
    let mut reply_field: Option<Option<String>> = None;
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
                let raw_name = field.file_name().unwrap_or("file").to_owned();
                let display_name = poph_files::receiving::display_name(&raw_name);
                let (temp, size) = stream_to_temp(&mut field, limit, temp_folder).await?;
                file = Some((display_name, temp, size));
            }
            Some("client_message_id") => {
                client_field = Some(read_form_text(field, limit).await?);
            }
            Some("caption") => {
                caption_field = Some(read_form_text(field, limit).await?);
            }
            Some("reply_to_message_id") => {
                reply_field = Some(read_form_text(field, limit).await?);
            }
            _ => {}
        }
    }
    let Some((display_name, temp, size_bytes)) = file else {
        return Err(ApiError::validation("file", "send one `file` field"));
    };
    if size_bytes == 0 {
        return Err(ApiError::validation("file", "the file is empty"));
    }
    let mime = classify_upload(&temp.0, &display_name).map_err(|error| {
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
    let reply_to_message_id = match reply_field {
        None => None,
        Some(Some(text)) => Some(text.trim().to_owned()),
        Some(None) => {
            return Err(ApiError::validation(
                "reply_to_message_id",
                "provide a message id",
            ));
        }
    };
    Ok(UploadedFile {
        display_name,
        mime,
        size_bytes,
        path: temp,
        client_message_id,
        caption,
        reply_to_message_id,
    })
}

async fn stream_to_temp(
    field: &mut Field<'_>,
    limit: u64,
    temp_folder: &FsPath,
) -> Result<(TempPath, u64), ApiError> {
    std::fs::create_dir_all(temp_folder).map_err(|_| ApiError::internal())?;
    let path = temp_folder.join(format!(".upload-{}.tmp", uuid::Uuid::now_v7().simple()));
    let temp = TempPath(path.clone());
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|_| ApiError::internal())?;
    let mut total = 0u64;
    while let Some(chunk) = field
        .chunk()
        .await
        .map_err(|error| invalid_multipart(error, limit))?
    {
        total = total.saturating_add(chunk.len() as u64);
        if total > limit {
            return Err(too_large(limit));
        }
        std::io::Write::write_all(&mut file, &chunk).map_err(|_| ApiError::internal())?;
    }
    file.sync_all().map_err(|_| ApiError::internal())?;
    drop(file);
    Ok((temp, total))
}

fn classify_upload(path: &FsPath, name: &str) -> Result<&'static str, poph_files::FileError> {
    let mut file = std::fs::File::open(path).map_err(|_| poph_files::FileError::Empty)?;
    let mut prefix = vec![0u8; CLASSIFY_PREFIX_BYTES];
    let mut read = 0usize;
    while read < prefix.len() {
        let count = file.read(&mut prefix[read..]).map_err(|_| {
            poph_files::FileError::Reading("could not read the uploaded file".to_owned())
        })?;
        if count == 0 {
            break;
        }
        read += count;
    }
    prefix.truncate(read);
    let kind = poph_files::outbound::classify(&prefix, name)?;
    Ok(kind.mime())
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
    let UploadedFile {
        display_name,
        mime,
        size_bytes,
        path,
        client_message_id,
        caption,
        ..
    } = upload;
    let mut config = (*state.files).clone();
    config.byte_limit = state.media_limit();
    let name_for_store = display_name.clone();
    let temp_path = path.0.clone();
    let stored = tokio::task::spawn_blocking(move || {
        poph_files::store_path(&config, org, &name_for_store, &temp_path)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let stored = match stored {
        Ok(stored) => stored,
        Err(error) => {
            tracing::warn!(
                target: LOG_TARGET,
                org = %org,
                conversation = %conversation,
                size_bytes,
                mime,
                outcome = "write_failed",
                reason = %error,
                latency_ms = elapsed_ms(started),
                "conversation file was not written to the local copy"
            );
            return Err(match error {
                poph_files::FileError::Large { .. } => too_large(state.media_limit()),
                _ => ApiError::internal(),
            });
        }
    };
    if let Err(error) = state
        .media()
        .put_file(org, &stored.sha256, mime, &stored.blob_path, size_bytes)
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
            mime,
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
    let sha256 = stored.sha256;
    let blob_path = format!("{org}/{sha256}");
    drop(path);
    Ok(StoredUpload {
        display_name,
        mime,
        size_bytes,
        sha256,
        blob_path,
        client_message_id,
        caption,
    })
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/files", tag="conversations", operation_id="conversations_file_create", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body(content = inline(FileUploadData), content_type = "multipart/form-data"), responses((status=201, description="File stored as a human message, the attachment with `stored_at` and the `file` outbox item; the agent is paused; a closed conversation on an eligible channel reopens to the sender (`reopened: true`)", body=Value), (status=200, description="Identical repetition of `client_message_id`", body=Value), (status=400, description="Invalid multipart body, missing or empty `file`, or invalid `client_message_id`, `caption` or `reply_to_message_id`", body=crate::error::ErrorResponse), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Conversation not found in the org or not visible, or reply target not in this conversation (`reply_target_not_found`)", body=crate::error::ErrorResponse), (status=409, description="Conversation closed and not reopenable (`conversation_closed`), channel without files (`files_not_supported`), repeated key with another content (`idempotency_conflict`) or reply not supported (`reply_not_supported`)", body=crate::error::ErrorResponse), (status=413, description="File above `max_file_bytes` (`file_too_large`)", body=crate::error::ErrorResponse), (status=415, description="File type not accepted (`file_type_not_accepted`)", body=crate::error::ErrorResponse), (status=503, description="Media store unavailable (`storage_unavailable`)", body=crate::error::ErrorResponse)))]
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
    let upload = read_upload(multipart, e.media_limit(), &e.config.data.directory).await?;
    let reply_id = super::replies::parse_reply_parameter(upload.reply_to_message_id.as_deref())?;
    let reply_target =
        super::replies::validate_conversation_target(&e, org, &conversation, reply_id).await?;
    let stored = write_and_put(&e, org, id, upload).await?;
    let size_bytes = stored.size_bytes;
    let author_id = ident.actor_id();
    super::internal_chat::remember_own_name(&e, org, &ident)?;
    let author_name = display_name(&e, org, &ident)?;
    let outcome = e
        .store
        .messages()
        .record_human_file(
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
            reply_id,
        )
        .map_err(super::replies::map_reply_store_error)?;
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
    if !repeated {
        super::replies::apply_created_thumbnail(&e, org, human.message.id, reply_target.as_ref())
            .await?;
    }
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
    let payload = super::conversations::human_json(
        &e,
        org,
        &human,
        repeated,
        super::reactions::caller_can_write(&e, &ident),
    )
    .await?;
    Ok((status, Json(payload)).into_response())
}

#[utoipa::path(post, path="/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files", tag="internal-chat", operation_id="internal_conversations_file_create", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path)), request_body(content = inline(FileUploadData), content_type = "multipart/form-data"), responses((status=201, description="File message stored with its attachment: no outbox item and a `message.created` event", body=Value), (status=400, description="Invalid multipart body, missing or empty `file`, or invalid `client_message_id`, `caption` or `reply_to_message_id`", body=crate::error::ErrorResponse), (status=403, description="Identity of another org or a viewer", body=crate::error::ErrorResponse), (status=404, description="Conversation outside the org or of another actor, or reply target not in this conversation (`reply_target_not_found`)", body=crate::error::ErrorResponse), (status=409, description="Reply not supported (`reply_not_supported`)", body=crate::error::ErrorResponse), (status=413, description="File above `max_file_bytes` (`file_too_large`)", body=crate::error::ErrorResponse), (status=415, description="File type not accepted (`file_type_not_accepted`)", body=crate::error::ErrorResponse), (status=503, description="Media store unavailable (`storage_unavailable`)", body=crate::error::ErrorResponse)))]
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
    let upload = read_upload(multipart, e.media_limit(), &e.config.data.directory).await?;
    let reply_id = super::replies::parse_reply_parameter(upload.reply_to_message_id.as_deref())?;
    let reply_target =
        super::replies::validate_internal_target(&e, org, conversation_id, reply_id)?;
    super::internal_chat::remember_own_name(&e, org, &ident)?;
    let author_name = super::internal_chat::author_name(&e, org, &ident)?;
    let stored = write_and_put(&e, org, conversation_id, upload).await?;
    let size_bytes = stored.size_bytes;
    let mime = stored.mime;
    let message = e
        .store
        .internal_chat()
        .post_file(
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
            reply_id,
        )
        .map_err(super::replies::map_reply_store_error)?;
    super::replies::apply_created_thumbnail(&e, org, message.id, reply_target.as_ref()).await?;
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
    let payload = super::internal_chat::message_value_with_replies(
        &e,
        org,
        &message,
        &names,
        super::reactions::caller_can_write(&e, &ident),
    )?;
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
