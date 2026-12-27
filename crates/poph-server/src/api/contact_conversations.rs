use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Path, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use poph_store::{
    AddressBookName, AdminIntegration, ContactObservation, ObservationSource, PriorConversation,
    StartChannelKey, StartConversationOutcome, StartConversationRequest, StartableContact,
    StoreError,
};
use poph_types::{ConversationId, DomainError, IntegrationId, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use super::contacts::{
    ContactOwnerKind, ContactVisibility, channel_label, channel_not_found, channel_visible,
    contact_not_found, contact_visibility, parse_integration_id, primary_identifier,
    visible_channels,
};
use super::internal_chat::remember_own_name;
use super::members::Authority;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::manifests::ManifestFailure;
use crate::state::ServerState;

const LIMIT_HUMAN_TEXT_BYTES: usize = 16 * 1024;
const LIMIT_CLIENT_MESSAGE_ID: usize = 128;
const NUMBER_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const REASON_CONVERSATION_EXISTS: &str = "conversation_exists";
const REASON_CHANNEL_DISCONNECTED: &str = "channel_disconnected";

#[derive(Debug, Clone, Deserialize)]
pub struct ContactConversationPath {
    org_id: String,
    contact_id: String,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = StartConversationBody)]
pub struct StartConversationBody {
    pub integration_id: String,
    #[schema(min_length = 1)]
    pub text: String,
    #[schema(min_length = 1, max_length = 128)]
    pub client_message_id: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = StartedConversationJson)]
pub struct StartedConversationJson {
    pub conversation_id: String,
    pub message_id: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactChannelsJson)]
pub struct ContactChannelsJson {
    pub items: Vec<ContactChannelJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactChannelJson)]
pub struct ContactChannelJson {
    pub integration_id: String,
    pub label: String,
    pub kind: String,
    pub primary_identifier: Option<String>,
    #[schema(inline)]
    pub owner_kind: Option<ContactOwnerKind>,
    pub owner_display_name: Option<String>,
    pub personal: bool,
    pub status: String,
    pub connection_state: String,
    pub available: bool,
    pub open_conversation_id: Option<String>,
    pub reason: Option<String>,
}

struct ChannelPlan {
    peer: Option<String>,
    keys: Vec<String>,
    verify_phone: Option<String>,
    origin_key: Option<String>,
    origin_alias: Option<String>,
}

struct ChannelCorrection {
    recording_key: String,
    phone: Option<String>,
    alias: Option<String>,
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels",
            get(channels),
        )
        .route(
            "/admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations",
            post(start),
        )
}

fn all_digits(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty() && trimmed.chars().all(|character| character.is_ascii_digit()))
        .then(|| trimmed.to_owned())
}

fn channel_plan(contact: &StartableContact, integration: IntegrationId) -> ChannelPlan {
    let origins: Vec<&StartChannelKey> = contact
        .channels
        .iter()
        .filter(|channel| channel.integration_id == integration)
        .collect();
    let mut keys = BTreeSet::new();
    for origin in &origins {
        if !origin.external_key.trim().is_empty() {
            keys.insert(origin.external_key.clone());
        }
        if let Some(alias) = origin
            .alias
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            keys.insert(alias.to_owned());
        }
        if let Some(phone) = origin
            .phone
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            keys.insert(phone.to_owned());
        }
    }
    if let Some(phone) = contact
        .phone
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        keys.insert(phone.to_owned());
    }
    let origin_key = origins
        .first()
        .map(|origin| origin.external_key.clone())
        .filter(|value| !value.trim().is_empty());
    let origin_alias = origins.iter().find_map(|origin| origin.alias.clone());
    let origin_phone = origins.iter().find_map(|origin| origin.phone.clone());
    let peer = origin_key
        .clone()
        .or_else(|| contact.phone.clone())
        .filter(|value| !value.trim().is_empty());
    let verify_phone = contact
        .phone
        .clone()
        .or(origin_phone.clone())
        .or_else(|| origin_key.as_deref().and_then(all_digits))
        .or_else(|| peer.as_deref().and_then(all_digits));
    ChannelPlan {
        peer,
        keys: keys.into_iter().collect(),
        verify_phone,
        origin_key,
        origin_alias,
    }
}

async fn kind_supports_start(state: &ServerState, kind: &str) -> bool {
    match state.manifests.manifest(kind).await {
        Ok(manifest) => manifest.capabilities.start_conversation,
        Err(ManifestFailure::Undeclared) => kind.eq_ignore_ascii_case("whatsapp"),
        Err(ManifestFailure::Unavailable { .. }) => false,
    }
}

fn channel_connected(channel: &AdminIntegration) -> bool {
    channel.status == "active" && channel.connection_state == "connected"
}

fn conversation_visible(
    state: &ServerState,
    org: OrgId,
    visibility: &ContactVisibility,
    id: ConversationId,
) -> Result<bool, ApiError> {
    let Ok(conversation) = state.store.conversations().get(org, id) else {
        return Ok(false);
    };
    Ok(super::conversations::require_visible(state, org, &visibility.actor, &conversation).is_ok())
}

fn conversation_exists_error(id: ConversationId, visible: bool) -> ApiError {
    let error = ApiError::new(
        StatusCode::CONFLICT,
        REASON_CONVERSATION_EXISTS,
        "there is already an ongoing conversation with this contact",
    );
    if visible {
        error.with_details(json!({ "conversation_id": id.to_string() }))
    } else {
        error
    }
}

fn not_on_channel() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "not_on_channel",
        "the number does not have WhatsApp",
    )
}

fn not_compatible() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "not_compatible",
        "the channel cannot start a conversation with this contact",
    )
}

fn channel_disconnected(integration: IntegrationId) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        REASON_CHANNEL_DISCONNECTED,
        "the channel is disconnected",
    )
    .with_details(json!({ "integration_id": integration.to_string() }))
}

fn channel_check_failed() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "channel_check_failed",
        "could not verify whether the number has WhatsApp; try again",
    )
}

fn idempotency_conflict() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "idempotency_conflict",
        "this client_message_id was already used for another content",
    )
}

fn started_json(
    conversation_id: ConversationId,
    message_id: poph_types::MessageId,
) -> StartedConversationJson {
    StartedConversationJson {
        conversation_id: conversation_id.to_string(),
        message_id: message_id.to_string(),
    }
}

#[utoipa::path(operation_id = "org_contact_channels", get, path = "/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("contact_id" = String, Path)), responses((status = 200, description = "Channels that can start a conversation with the contact, with connection state, visible open conversation and the blocking reason", body = ContactChannelsJson), (status = 404, description = "Contact not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn channels(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<ContactConversationPath>,
) -> Result<Json<ContactChannelsJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let contact_id = path.contact_id.trim();
    if contact_id.is_empty() {
        return Err(contact_not_found(contact_id));
    }
    let visibility = contact_visibility(&state, org, &ident)?;
    let Some(contact) =
        state
            .store
            .conversation_start()
            .contact_for_start(org, &visibility.access, contact_id)?
    else {
        return Err(contact_not_found(contact_id));
    };
    let (org_channels, owners) = visible_channels(&state, org, &visibility, &ident)?;
    let mut capabilities: HashMap<String, bool> = HashMap::new();
    let mut items = Vec::new();
    for channel in org_channels {
        let supported = match capabilities.get(&channel.kind) {
            Some(value) => *value,
            None => {
                let value = kind_supports_start(&state, &channel.kind).await;
                capabilities.insert(channel.kind.clone(), value);
                value
            }
        };
        if !supported {
            continue;
        }
        let integration = channel
            .id
            .parse::<IntegrationId>()
            .map_err(|_| ApiError::internal())?;
        let plan = channel_plan(&contact, integration);
        if plan.peer.is_none() {
            continue;
        }
        let prior =
            state
                .store
                .conversation_start()
                .prior_conversation(org, integration, &plan.keys)?;
        let mut has_open = false;
        let mut open_conversation_id = None;
        if let Some(PriorConversation::Active(id)) = prior {
            has_open = true;
            if conversation_visible(&state, org, &visibility, id)? {
                open_conversation_id = Some(id.to_string());
            }
        }
        let connected = channel_connected(&channel);
        let (available, reason) = if has_open {
            (false, Some(REASON_CONVERSATION_EXISTS))
        } else if !connected {
            (false, Some(REASON_CHANNEL_DISCONNECTED))
        } else {
            (true, None)
        };
        let (owner_kind, owner_display_name) = owners.owner(&channel);
        items.push(ContactChannelJson {
            integration_id: channel.id.clone(),
            label: channel_label(&channel),
            kind: channel.kind.clone(),
            primary_identifier: primary_identifier(&channel),
            owner_kind,
            owner_display_name,
            personal: channel.owner_actor_id.is_some(),
            status: channel.status.clone(),
            connection_state: channel.connection_state.clone(),
            available,
            open_conversation_id,
            reason: reason.map(str::to_owned),
        });
    }
    Ok(Json(ContactChannelsJson { items }))
}

#[utoipa::path(operation_id = "org_contact_conversation_start", post, path = "/admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("contact_id" = String, Path)), request_body = StartConversationBody, responses((status = 201, description = "Conversation, case and first message created, or the closed conversation reopened", body = StartedConversationJson), (status = 200, description = "Identical repetition of `client_message_id`", body = StartedConversationJson), (status = 400, description = "Invalid body, empty text or malformed field", body = crate::error::ErrorResponse), (status = 403, description = "Read level cannot start a conversation", body = crate::error::ErrorResponse), (status = 404, description = "Contact or channel not found or not visible", body = crate::error::ErrorResponse), (status = 409, description = "Open conversation (`conversation_exists`), disconnected channel (`channel_disconnected`), number without WhatsApp (`not_on_channel`), channel unable to reach the contact (`not_compatible`) or repeated key with another content (`idempotency_conflict`)", body = crate::error::ErrorResponse), (status = 503, description = "Number verification failed (`channel_check_failed`)", body = crate::error::ErrorResponse)))]
pub async fn start(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<ContactConversationPath>,
    body: Result<Json<StartConversationBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let contact_id = path.contact_id.trim();
    if contact_id.is_empty() {
        return Err(contact_not_found(contact_id));
    }
    let visibility = contact_visibility(&state, org, &ident)?;
    let Some(contact) =
        state
            .store
            .conversation_start()
            .contact_for_start(org, &visibility.access, contact_id)?
    else {
        return Err(contact_not_found(contact_id));
    };
    if visibility.actor.authority == Authority::Viewer {
        return Err(ApiError::forbidden(
            "read level cannot start a conversation",
        ));
    }
    let Json(data) = body.map_err(|_| {
        ApiError::invalid(
            "invalid JSON body: use {\"integration_id\": ..., \"text\": ..., \"client_message_id\": ...}",
        )
    })?;
    let integration = parse_integration_id(&data.integration_id)?;
    let channel = match state.store.get_org_integration(org, integration) {
        Ok(channel) => channel,
        Err(StoreError::Domain(DomainError::NotFound { .. })) => {
            return Err(channel_not_found(integration));
        }
        Err(error) => return Err(error.into()),
    };
    if !channel_visible(&state, org, &visibility, &channel)? {
        return Err(channel_not_found(integration));
    }
    let text = data.text.trim().to_owned();
    if text.is_empty() {
        return Err(ApiError::validation("text", "provide the message text"));
    }
    if text.len() > LIMIT_HUMAN_TEXT_BYTES {
        return Err(ApiError::validation(
            "text",
            format!("provide at most {LIMIT_HUMAN_TEXT_BYTES} bytes"),
        ));
    }
    let client_message_id = data.client_message_id.trim().to_owned();
    if client_message_id.is_empty() || client_message_id.chars().count() > LIMIT_CLIENT_MESSAGE_ID {
        return Err(ApiError::validation(
            "client_message_id",
            format!("provide 1 to {LIMIT_CLIENT_MESSAGE_ID} characters"),
        ));
    }
    let plan = channel_plan(&contact, integration);
    if !plan.keys.is_empty()
        && let Some(repeated) = state.store.conversation_start().repeated_start(
            org,
            integration,
            &plan.keys,
            &client_message_id,
        )?
    {
        if repeated.text == text && repeated.attachments_json == "[]" {
            return Ok((
                StatusCode::OK,
                Json(started_json(repeated.conversation_id, repeated.message_id)),
            )
                .into_response());
        }
        return Err(idempotency_conflict());
    }
    if !kind_supports_start(&state, &channel.kind).await {
        return Err(not_compatible());
    }
    let Some(base_peer) = plan.peer.clone() else {
        return Err(not_compatible());
    };
    if !channel_connected(&channel) {
        return Err(channel_disconnected(integration));
    }
    let prior = if plan.keys.is_empty() {
        None
    } else {
        state
            .store
            .conversation_start()
            .prior_conversation(org, integration, &plan.keys)?
    };
    let mut had_closed = false;
    if let Some(prior) = prior {
        match prior {
            PriorConversation::Active(id) => {
                let visible = conversation_visible(&state, org, &visibility, id)?;
                return Err(conversation_exists_error(id, visible));
            }
            PriorConversation::Closed(_) => had_closed = true,
        }
    }
    let mut peer = base_peer;
    let mut keys = plan.keys.clone();
    let mut correction: Option<ChannelCorrection> = None;
    if !had_closed && let Some(phone) = plan.verify_phone.clone() {
        let client = state
            .whatsapp_resolver()
            .by_integration(org, integration)
            .and_then(|channel| channel.client);
        let Some(client) = client else {
            return Err(channel_check_failed());
        };
        let status =
            match tokio::time::timeout(NUMBER_CHECK_TIMEOUT, client.check_whatsapp_number(&phone))
                .await
            {
                Ok(Ok(status)) => status,
                _ => return Err(channel_check_failed()),
            };
        if !status.exists {
            return Err(not_on_channel());
        }
        peer = status.external_key(&phone);
        let corrected_phone = status.phone.clone().or_else(|| all_digits(&peer));
        let corrected_alias = status.lid.clone().or_else(|| plan.origin_alias.clone());
        if !peer.is_empty() {
            keys.push(peer.clone());
        }
        if let Some(value) = corrected_phone.as_deref() {
            keys.push(value.to_owned());
        }
        if let Some(value) = corrected_alias.as_deref() {
            keys.push(value.to_owned());
        }
        let recording_key = plan
            .origin_key
            .clone()
            .or_else(|| plan.peer.clone())
            .unwrap_or_else(|| phone.clone());
        correction = Some(ChannelCorrection {
            recording_key,
            phone: corrected_phone,
            alias: corrected_alias,
        });
    }
    if let Some(correction) = correction.as_ref() {
        let observation = ContactObservation {
            external_key: correction.recording_key.clone(),
            phone: correction.phone.clone(),
            alias: correction.alias.clone(),
            address_book_name: AddressBookName::Keep,
            business_name: None,
            profile_name: None,
            details: None,
            source: ObservationSource::Snapshot,
            line_phone: channel
                .configuration
                .get("phone")
                .and_then(Value::as_str)
                .map(str::to_owned),
            observed_at: state.store.now(),
        };
        state
            .store
            .contacts()
            .apply_observations(org, integration, &[observation])?;
    }
    remember_own_name(&state, org, &ident)?;
    let name = super::conversations::display_name(&state, org, &ident)?;
    let personal_line = channel.owner_actor_id.is_some();
    let sent_text = if personal_line {
        text.clone()
    } else {
        crate::matrix_response::queued_text(&name, &text)
    };
    let outcome = state.store.conversation_start().start(
        org,
        StartConversationRequest {
            integration_id: integration,
            peer: &peer,
            keys: &keys,
            client_message_id: &client_message_id,
            raw_text: &text,
            sent_text: &sent_text,
            author_id: &ident.actor_id(),
            author_name: &name,
        },
    )?;
    match outcome {
        StartConversationOutcome::Created {
            conversation_id,
            message_id,
        }
        | StartConversationOutcome::Reopened {
            conversation_id,
            message_id,
        } => Ok((
            StatusCode::CREATED,
            Json(started_json(conversation_id, message_id)),
        )
            .into_response()),
        StartConversationOutcome::Repeated {
            conversation_id,
            message_id,
        } => Ok((
            StatusCode::OK,
            Json(started_json(conversation_id, message_id)),
        )
            .into_response()),
        StartConversationOutcome::Conflict => Err(idempotency_conflict()),
        StartConversationOutcome::ConversationExists { conversation_id } => {
            let visible = conversation_visible(&state, org, &visibility, conversation_id)?;
            Err(conversation_exists_error(conversation_id, visible))
        }
    }
}
