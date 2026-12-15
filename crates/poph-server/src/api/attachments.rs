//! Conversation attachments served from the local blob behind a short-lived signed URL.
//!
//! `GET /admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}`
//! serves the bytes stored in the blob when the `exp` and `sig` query parameters are valid. The
//! signature is an HMAC-SHA256 over `{org_id}/{conversation_id}/{attachment_id}/{exp}`, keyed by
//! `POPH_MEDIA_SIGNING_KEY`, and `exp` is a Unix instant at most 600 seconds ahead. An invalid or
//! expired signature answers `403`; an attachment of another organization answers `404`.
//!
//! `GET /admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages` issues the URL of each
//! attachment with the same signature, so the Console can render the media without the `mxc://`
//! proxy of the API in front of the Harness.
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use poph_types::{AttachmentId, ConversationId, OrgId, Secret};
use ring::hmac;
use serde::Deserialize;

use super::conversations::require_visible;
use super::members::visibility_of;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

pub const SIGNATURE_TTL_SECONDS: u64 = 600;

pub fn routes() -> Router<ServerState> {
    Router::new().route(
        "/admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}",
        get(content),
    )
}

#[derive(Debug, Deserialize)]
pub struct AttachmentPath {
    org_id: String,
    conversation_id: String,
    attachment_id: String,
}

#[derive(Debug, Default, Deserialize)]
pub struct SignedQuery {
    exp: Option<String>,
    sig: Option<String>,
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn signing_input(
    org: OrgId,
    conversation: ConversationId,
    attachment: AttachmentId,
    exp: u64,
) -> String {
    format!("{org}/{conversation}/{attachment}/{exp}")
}

pub(super) fn signed_path(
    key: &Secret,
    org: OrgId,
    conversation: ConversationId,
    attachment: AttachmentId,
) -> String {
    let exp = now_seconds().saturating_add(SIGNATURE_TTL_SECONDS);
    let mac = hmac::Key::new(hmac::HMAC_SHA256, key.expose().as_bytes());
    let tag = hmac::sign(
        &mac,
        signing_input(org, conversation, attachment, exp).as_bytes(),
    );
    let sig = crate::forwarding::encode_hex(tag.as_ref());
    format!(
        "/admin/v1/orgs/{org}/conversations/{conversation}/attachments/{attachment}?exp={exp}&sig={sig}"
    )
}

fn signature_valid(
    key: &Secret,
    org: OrgId,
    conversation: ConversationId,
    attachment: AttachmentId,
    exp: Option<&str>,
    sig: Option<&str>,
) -> bool {
    let Some(exp) = exp.and_then(|value| value.trim().parse::<u64>().ok()) else {
        return false;
    };
    let Some(sig) = sig.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    if exp < now_seconds() {
        return false;
    }
    let Some(expected) = crate::forwarding::decode_hex(sig) else {
        return false;
    };
    let mac = hmac::Key::new(hmac::HMAC_SHA256, key.expose().as_bytes());
    let input = signing_input(org, conversation, attachment, exp);
    hmac::verify(&mac, input.as_bytes(), &expected).is_ok()
}

#[utoipa::path(get, path="/admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}", tag="conversations", operation_id="conversations_attachment_content", security(("bearer"=[])), params(("org_id"=String, Path), ("conversation_id"=String, Path), ("attachment_id"=String, Path), ("exp"=Option<String>, Query), ("sig"=Option<String>, Query)), responses((status=200, description="Attachment content (bytes with the stored MIME)", body=Vec<u8>, content_type="application/octet-stream"), (status=403, description="Signature sent and invalid or expired, or the token is from another org", body=crate::error::ErrorResponse), (status=404, description="Attachment or content not found in the org and conversation", body=crate::error::ErrorResponse)))]
pub async fn content(
    State(state): State<ServerState>,
    ident: Identity,
    Path(c): Path<AttachmentPath>,
    Query(q): Query<SignedQuery>,
) -> Result<axum::response::Response, ApiError> {
    let started = std::time::Instant::now();
    let org = parse_path_id::<OrgId>(&c.org_id)?;
    ident.require_org(org)?;
    let conversation = parse_path_id::<ConversationId>(&c.conversation_id)?;
    let attachment_id = parse_path_id::<AttachmentId>(&c.attachment_id)?;
    let found = state.store.conversations().get(org, conversation)?;
    if found.channel == poph_store::CHANNEL_INTERNAL {
        state
            .store
            .internal_chat()
            .conversation_for(org, conversation, &ident.actor_id())?;
    } else {
        let visibility = visibility_of(&state, org, &ident)?;
        require_visible(&state, org, &visibility, &found)?;
    }
    let attachment = state
        .store
        .messages()
        .attachment_of_conversation(org, conversation, attachment_id)?
        .ok_or_else(|| ApiError::not_found("attachment", &c.attachment_id))?;
    if q.exp.is_some() || q.sig.is_some() {
        let valid = state.media_signing_key.as_deref().is_some_and(|key| {
            signature_valid(
                key,
                org,
                conversation,
                attachment_id,
                q.exp.as_deref(),
                q.sig.as_deref(),
            )
        });
        if !valid {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "invalid_signature",
                "the signature of this attachment URL is invalid or expired",
            ));
        }
    }
    let bytes = read_attachment_bytes(&state, org, conversation, &attachment).await?;
    tracing::info!(
        target: "poph_server::files",
        org = %org,
        conversation = %conversation,
        attachment = %attachment_id,
        size_bytes = bytes.len(),
        mime = %attachment.mime,
        outcome = "served",
        latency_ms = started.elapsed().as_millis(),
        "attachment content served"
    );
    Ok(super::content::response(
        bytes,
        &attachment.mime,
        &attachment.name,
        &attachment.sha256,
    ))
}

async fn read_local(
    state: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    attachment_id: AttachmentId,
    sha256: &str,
    limit: u64,
) -> Result<Vec<u8>, ApiError> {
    let folder = state.config.blobs();
    let sha256 = sha256.to_owned();
    let result = tokio::task::spawn_blocking(move || {
        super::content::read_blob_with_limit(&folder, org, &sha256, limit)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    if result.is_err() {
        tracing::warn!(
            target: "poph_server::files",
            org = %org,
            conversation = %conversation,
            attachment = %attachment_id,
            outcome = "unavailable",
            "attachment content is not in the local copy"
        );
    }
    result
}

async fn read_attachment_bytes(
    state: &ServerState,
    org: OrgId,
    conversation: ConversationId,
    attachment: &poph_store::AttachmentRecord,
) -> Result<Vec<u8>, ApiError> {
    let limit = state.media_limit();
    if attachment.stored_at.is_some() {
        match state.media().get(org, &attachment.sha256, limit).await {
            Ok(bytes) => return Ok(bytes),
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::files",
                    org = %org,
                    conversation = %conversation,
                    attachment = %attachment.id,
                    outcome = "local_fallback",
                    error = %error,
                    "attachment was not read from the media store; using the local copy"
                );
            }
        }
        return read_local(
            state,
            org,
            conversation,
            attachment.id,
            &attachment.sha256,
            limit,
        )
        .await;
    }
    match read_local(
        state,
        org,
        conversation,
        attachment.id,
        &attachment.sha256,
        limit,
    )
    .await
    {
        Ok(bytes) => Ok(bytes),
        Err(local_error) => match state.media().get(org, &attachment.sha256, limit).await {
            Ok(bytes) => Ok(bytes),
            Err(store_error) => {
                tracing::warn!(
                    target: "poph_server::files",
                    org = %org,
                    conversation = %conversation,
                    attachment = %attachment.id,
                    outcome = "unavailable",
                    error = %store_error,
                    "attachment content is unavailable in the media store and in the local copy"
                );
                Err(local_error)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Secret {
        Secret::new("test-media-signing-key".to_owned())
    }

    #[test]
    fn signed_path_verifies_and_carries_exp_and_sig() {
        let org = OrgId::generate();
        let conversation = ConversationId::generate();
        let attachment = AttachmentId::generate();
        let path = signed_path(&key(), org, conversation, attachment);
        assert!(
            path.contains(&format!("/attachments/{attachment}?exp=")),
            "{path}"
        );
        assert!(path.contains("&sig="), "{path}");
        let (exp, sig) = path
            .split_once("?exp=")
            .and_then(|(_, rest)| rest.split_once("&sig="))
            .expect("signed query");
        assert!(signature_valid(
            &key(),
            org,
            conversation,
            attachment,
            Some(exp),
            Some(sig)
        ));
    }

    #[test]
    fn signature_binds_org_conversation_attachment_and_expiry() {
        let org = OrgId::generate();
        let conversation = ConversationId::generate();
        let attachment = AttachmentId::generate();
        let path = signed_path(&key(), org, conversation, attachment);
        let (exp, sig) = path
            .split_once("?exp=")
            .and_then(|(_, rest)| rest.split_once("&sig="))
            .expect("signed query");
        assert!(!signature_valid(
            &key(),
            OrgId::generate(),
            conversation,
            attachment,
            Some(exp),
            Some(sig)
        ));
        assert!(!signature_valid(
            &key(),
            org,
            ConversationId::generate(),
            attachment,
            Some(exp),
            Some(sig)
        ));
        assert!(!signature_valid(
            &key(),
            org,
            conversation,
            AttachmentId::generate(),
            Some(exp),
            Some(sig)
        ));
        assert!(!signature_valid(
            &key(),
            org,
            conversation,
            attachment,
            Some("0"),
            Some(sig)
        ));
        assert!(!signature_valid(
            &key(),
            org,
            conversation,
            attachment,
            Some(exp),
            Some("zz")
        ));
        assert!(!signature_valid(
            &key(),
            org,
            conversation,
            attachment,
            None,
            Some(sig)
        ));
        assert!(!signature_valid(
            &Secret::new("another-key".to_owned()),
            org,
            conversation,
            attachment,
            Some(exp),
            Some(sig)
        ));
    }
}
