use std::collections::HashMap;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{
    Path, Query, State,
    rejection::{JsonRejection, QueryRejection},
};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use poph_evolution::NumberStatus;
use poph_store::contact_names::format_phone;
use poph_store::{
    ActiveContactChannel, ActiveContactDestination, ActiveContactExisting,
    ActiveContactExistingChoice, ActiveContactOpenRequest, ActiveContactPreview,
    ActiveContactPreviewRequest, ActiveContactTarget, ContactListFilter, MAX_LIST_LIMIT,
    REASON_ASSISTANT_UNAVAILABLE, REASON_CHANNEL_DISCONNECTED, REASON_NOT_COMPATIBLE, StoreError,
};
use poph_types::{DepartmentId, DomainError, IntegrationId, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;

use super::contacts::{
    ContactVisibility, channel_not_found, contact_visibility, parse_integration_id,
    visible_channels,
};
use super::members::Authority;
use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::state::ServerState;

const NUMBER_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SEARCH_CHARS: usize = 100;
const PAGE_DEFAULT_LIMIT: u32 = 50;
const ORG_SECTION_SOURCE: &str = "org";
const ORG_SECTION_LABEL: &str = "Company contacts";

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActiveContactTargetBody {
    Phone { phone: String },
    Contact { id: String },
    ChannelContact { id: String },
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActiveContactDestinationBody {
    Personal,
    Department { department_id: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActiveContactExistingBody {
    #[default]
    Reopen,
    Separate,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ActiveContactCheckBody)]
pub struct ActiveContactCheckBody {
    pub target: ActiveContactTargetBody,
    #[serde(default)]
    pub integration_id: Option<String>,
    pub destination: ActiveContactDestinationBody,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ActiveContactOpenBody)]
pub struct ActiveContactOpenBody {
    pub target: ActiveContactTargetBody,
    #[serde(default)]
    pub integration_id: Option<String>,
    pub destination: ActiveContactDestinationBody,
    #[serde(default)]
    pub existing: ActiveContactExistingBody,
    #[serde(default)]
    pub expected_version: Option<u64>,
    #[serde(default)]
    pub with_assistant: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactTargetJson)]
pub struct ActiveContactTargetJson {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactOriginJson)]
pub struct ActiveContactOriginJson {
    pub kind: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactListItemJson)]
pub struct ActiveContactListItemJson {
    pub target: ActiveContactTargetJson,
    pub name: String,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
    pub origins: Vec<ActiveContactOriginJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactSectionJson)]
pub struct ActiveContactSectionJson {
    pub source: String,
    pub label: String,
    pub items: Vec<ActiveContactListItemJson>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactTargetsJson)]
pub struct ActiveContactTargetsJson {
    pub sections: Vec<ActiveContactSectionJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactContactJson)]
pub struct ActiveContactContactJson {
    pub name: Option<String>,
    pub phone: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactChannelJson)]
pub struct ActiveContactChannelJson {
    pub integration_id: String,
    pub label: String,
    pub personal_line: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactDepartmentJson)]
pub struct ActiveContactDepartmentJson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactAttendantJson)]
pub struct ActiveContactAttendantJson {
    pub kind: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactExistingJson)]
pub struct ActiveContactExistingJson {
    pub conversation_id: String,
    pub scope: String,
    pub version: u64,
    pub status: String,
    pub department: Option<ActiveContactDepartmentJson>,
    pub attended_by: Option<ActiveContactAttendantJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactAssistantJson)]
pub struct ActiveContactAssistantJson {
    pub agent_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactCheckJson)]
pub struct ActiveContactCheckJson {
    pub contact: ActiveContactContactJson,
    pub channels: Vec<ActiveContactChannelJson>,
    pub existing: Option<ActiveContactExistingJson>,
    pub assistant: Option<ActiveContactAssistantJson>,
    pub suggested: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ActiveContactOpenedJson)]
pub struct ActiveContactOpenedJson {
    pub conversation_id: String,
    pub outcome: String,
    pub personal: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ActiveContactTargetsQuery {
    pub q: Option<String>,
    pub source: Option<String>,
    pub cursor: Option<String>,
    pub limit: Option<u32>,
}

pub struct VerifiedNumber {
    pub status: NumberStatus,
    pub normalized_phone: Option<String>,
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route(
            "/admin/v1/orgs/{org_id}/active-contact/targets",
            get(targets),
        )
        .route("/admin/v1/orgs/{org_id}/active-contact/check", post(check))
        .route("/admin/v1/orgs/{org_id}/active-contact", post(open))
}

pub(super) fn actor_required() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "actor_required",
        "this route requires an identified person; tokens have no person",
    )
}

fn invalid_phone() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_phone",
        "provide a phone number with 8 to 15 digits",
    )
}

pub(super) fn not_on_channel() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "not_on_channel",
        "the number does not have WhatsApp",
    )
}

pub(super) fn channel_check_failed() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "channel_check_failed",
        "could not verify whether the number has WhatsApp; try again",
    )
}

fn channel_disconnected(id: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        REASON_CHANNEL_DISCONNECTED,
        "the channel is disconnected",
    )
    .with_details(json!({ "integration_id": id }))
}

fn not_compatible() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        REASON_NOT_COMPATIBLE,
        "the channel cannot start a conversation with this target",
    )
}

fn rate_limited() -> ApiError {
    ApiError::new(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "too many number checks; try again shortly",
    )
}

fn assistant_unavailable() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        REASON_ASSISTANT_UNAVAILABLE,
        "the department has no active assistant",
    )
}

fn conversation_changed(existing: Option<ActiveContactExistingJson>) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "conversation_changed",
        "the conversation changed since it was read; confirm again",
    )
    .with_details(json!({ "existing": existing }))
}

fn active_store_error(error: StoreError) -> ApiError {
    match &error {
        StoreError::Domain(DomainError::Validation { field, .. }) if *field == "phone" => {
            invalid_phone()
        }
        StoreError::Domain(DomainError::Conflict { id, reason, .. }) => match reason.as_str() {
            REASON_NOT_COMPATIBLE => not_compatible(),
            REASON_CHANNEL_DISCONNECTED => channel_disconnected(id),
            REASON_ASSISTANT_UNAVAILABLE => assistant_unavailable(),
            _ => error.into(),
        },
        _ => error.into(),
    }
}

fn require_person(
    state: &ServerState,
    org: OrgId,
    ident: &Identity,
) -> Result<(ContactVisibility, String), ApiError> {
    let visibility = contact_visibility(state, org, ident)?;
    let Some(person) = visibility.actor.person.clone() else {
        return Err(actor_required());
    };
    if visibility.actor.authority == Authority::Viewer {
        return Err(ApiError::forbidden("read level cannot use active contact"));
    }
    Ok((visibility, person))
}

fn validate_phone_shape(raw: &str) -> Result<(), ApiError> {
    let trimmed = raw.trim();
    let allowed = !trimmed.is_empty()
        && trimmed.chars().all(|character| {
            character.is_ascii_digit() || matches!(character, '+' | ' ' | '-' | '(' | ')' | '.')
        });
    if !allowed {
        return Err(invalid_phone());
    }
    let digits: String = trimmed.chars().filter(char::is_ascii_digit).collect();
    if !(8..=15).contains(&digits.len()) {
        return Err(invalid_phone());
    }
    Ok(())
}

fn phone_digits(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

fn parse_target(
    target: ActiveContactTargetBody,
) -> Result<(ActiveContactTarget, Option<String>), ApiError> {
    match target {
        ActiveContactTargetBody::Phone { phone } => {
            validate_phone_shape(&phone)?;
            Ok((ActiveContactTarget::Phone(phone), None))
        }
        ActiveContactTargetBody::Contact { id } => {
            let id = id.trim().to_owned();
            if id.is_empty() {
                return Err(ApiError::validation("target", "provide the contact id"));
            }
            Ok((ActiveContactTarget::Contact(id.clone()), Some(id)))
        }
        ActiveContactTargetBody::ChannelContact { id } => {
            let id = id.trim().to_owned();
            if id.is_empty() {
                return Err(ApiError::validation(
                    "target",
                    "provide the channel contact id",
                ));
            }
            Ok((ActiveContactTarget::ChannelContact(id.clone()), Some(id)))
        }
    }
}

fn target_contact_id(target: &ActiveContactTarget) -> Option<&str> {
    match target {
        ActiveContactTarget::Contact(id) | ActiveContactTarget::ChannelContact(id) => Some(id),
        ActiveContactTarget::Phone(_) => None,
    }
}

fn parse_destination(
    destination: ActiveContactDestinationBody,
) -> Result<ActiveContactDestination, ApiError> {
    match destination {
        ActiveContactDestinationBody::Personal => Ok(ActiveContactDestination::Personal),
        ActiveContactDestinationBody::Department { department_id } => {
            let raw = department_id.trim();
            let id = raw
                .parse::<DepartmentId>()
                .map_err(|error| ApiError::invalid_id("department", raw, error.to_string()))?;
            Ok(ActiveContactDestination::Department(id))
        }
    }
}

fn parse_optional_integration(raw: Option<&str>) -> Result<Option<IntegrationId>, ApiError> {
    match raw {
        Some(value) => Ok(Some(parse_integration_id(value)?)),
        None => Ok(None),
    }
}

fn channel_connected(channel: &poph_store::AdminIntegration) -> bool {
    channel.status == "active" && channel.connection_state == "connected"
}

fn avatar_url(org: OrgId, contact_id: Option<&str>, version: Option<&str>) -> Option<String> {
    let contact_id = contact_id?;
    let version = version?;
    Some(format!(
        "/admin/v1/orgs/{org}/contacts/{contact_id}/avatar?v={version}"
    ))
}

async fn validate_requested_channel(
    state: &ServerState,
    org: OrgId,
    actor: &str,
    integration: IntegrationId,
    destination: &ActiveContactDestination,
) -> Result<poph_store::AdminIntegration, ApiError> {
    let channel = match state.store.get_org_integration(org, integration) {
        Ok(channel) => channel,
        Err(StoreError::Domain(DomainError::NotFound { .. })) => {
            return Err(channel_not_found(integration));
        }
        Err(error) => return Err(error.into()),
    };
    if let Some(owner) = channel.owner_actor_id.as_deref()
        && owner != actor
    {
        return Err(channel_not_found(integration));
    }
    let supported = channel.kind.eq_ignore_ascii_case("whatsapp")
        && super::contact_conversations::kind_supports_start(state, &channel.kind).await;
    if !supported {
        return Err(not_compatible());
    }
    if matches!(destination, ActiveContactDestination::Department(_))
        && channel.owner_actor_id.is_some()
    {
        return Err(not_compatible());
    }
    if !channel_connected(&channel) {
        return Err(channel_disconnected(&integration.to_string()));
    }
    Ok(channel)
}

async fn compatible_visible_channels(
    state: &ServerState,
    org: OrgId,
    actor: &str,
) -> Result<Vec<poph_store::AdminIntegration>, ApiError> {
    let mut channels = Vec::new();
    let mut after = None;
    loop {
        let page = poph_store::Page { after, limit: 200 };
        let batch = state.store.list_org_integrations(org, page, None)?;
        let count = batch.len();
        after = batch
            .last()
            .and_then(|channel| channel.id.parse::<IntegrationId>().ok())
            .map(|id| id.as_uuid());
        channels.extend(batch);
        if count < 200 || after.is_none() {
            break;
        }
    }
    let mut supported = Vec::new();
    for channel in channels {
        if let Some(owner) = channel.owner_actor_id.as_deref()
            && owner != actor
        {
            continue;
        }
        if !channel.kind.eq_ignore_ascii_case("whatsapp") {
            continue;
        }
        if super::contact_conversations::kind_supports_start(state, &channel.kind).await {
            supported.push(channel);
        }
    }
    Ok(supported)
}

fn parse_cursor(raw: Option<&str>) -> Result<u32, ApiError> {
    let Some(raw) = raw else {
        return Ok(0);
    };
    raw.trim()
        .parse::<u32>()
        .map_err(|_| ApiError::validation("cursor", "provide a valid cursor"))
}

fn validate_search(query: &ActiveContactTargetsQuery) -> Result<Option<String>, ApiError> {
    let Some(raw) = query.q.as_deref() else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_SEARCH_CHARS {
        return Err(ApiError::validation(
            "q",
            format!("provide at most {MAX_SEARCH_CHARS} characters"),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

fn origin_json(origin: poph_store::ContactOrigin) -> ActiveContactOriginJson {
    ActiveContactOriginJson {
        kind: origin.kind,
        label: origin.label,
    }
}

fn section_from_list(
    source: String,
    label: String,
    list: poph_store::ContactList,
    offset: u32,
    kind: &str,
    org: OrgId,
) -> ActiveContactSectionJson {
    let count = list.items.len() as u32;
    let next_cursor =
        if offset.saturating_add(count) < u32::try_from(list.total).unwrap_or(u32::MAX) {
            Some((offset.saturating_add(count)).to_string())
        } else {
            None
        };
    let items = list
        .items
        .into_iter()
        .map(|item| ActiveContactListItemJson {
            target: ActiveContactTargetJson {
                kind: kind.to_owned(),
                id: item.id.clone(),
            },
            name: item.name,
            phone: item.phone.as_deref().map(format_phone),
            avatar_url: avatar_url(org, Some(&item.id), item.avatar_version.as_deref()),
            origins: item.origins.into_iter().map(origin_json).collect(),
        })
        .collect();
    ActiveContactSectionJson {
        source,
        label,
        items,
        next_cursor,
    }
}

#[utoipa::path(operation_id = "org_active_contact_targets", get, path = "/admin/v1/orgs/{org_id}/active-contact/targets", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("q" = Option<String>, Query), ("source" = Option<String>, Query), ("cursor" = Option<String>, Query), ("limit" = Option<u32>, Query)), responses((status = 200, description = "Company and channel contacts grouped by source", body = ActiveContactTargetsJson), (status = 400, description = "Invalid query", body = crate::error::ErrorResponse), (status = 403, description = "Identity without a person or read level", body = crate::error::ErrorResponse), (status = 404, description = "Source channel not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn targets(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
    query: Result<Query<ActiveContactTargetsQuery>, QueryRejection>,
) -> Result<Json<ActiveContactTargetsJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let (visibility, _) = require_person(&state, org, &ident)?;
    let Query(query) = query.map_err(|_| ApiError::invalid("invalid target list parameters"))?;
    let search = validate_search(&query)?;
    let limit = query
        .limit
        .unwrap_or(PAGE_DEFAULT_LIMIT)
        .clamp(1, MAX_LIST_LIMIT);
    let source = query
        .source
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let (offset, requested) = match source {
        None => (0, None),
        Some(raw) => (parse_cursor(query.cursor.as_deref())?, Some(raw.to_owned())),
    };
    let (channels, _) = visible_channels(&state, org, &visibility, &ident)?;
    let mut supported_capabilities: HashMap<String, bool> = HashMap::new();
    let mut supported_channels = Vec::new();
    for channel in channels {
        let kind = channel.kind.clone();
        let supported = match supported_capabilities.get(&kind) {
            Some(value) => *value,
            None => {
                let value = super::contact_conversations::kind_supports_start(&state, &kind).await;
                supported_capabilities.insert(kind.clone(), value);
                value
            }
        };
        if supported && kind.eq_ignore_ascii_case("whatsapp") {
            supported_channels.push(channel);
        }
    }
    let mut sections = Vec::new();
    let include_org = requested
        .as_deref()
        .is_none_or(|value| value == ORG_SECTION_SOURCE);
    if include_org {
        let list = state.store.contacts().list(
            org,
            &visibility.access,
            &ContactListFilter {
                integration_id: None,
                query: search.clone(),
                offset,
                limit,
            },
        )?;
        if requested.is_some() || !list.items.is_empty() {
            sections.push(section_from_list(
                ORG_SECTION_SOURCE.to_owned(),
                ORG_SECTION_LABEL.to_owned(),
                list,
                offset,
                "contact",
                org,
            ));
        }
    }
    match requested.as_deref() {
        Some(ORG_SECTION_SOURCE) => {}
        Some(raw) => {
            let integration = raw.parse::<IntegrationId>().map_err(|_| {
                ApiError::validation("source", "use `org` or a visible channel integration id")
            })?;
            let Some(channel) = supported_channels
                .iter()
                .find(|channel| channel.id.parse::<IntegrationId>().ok() == Some(integration))
            else {
                return Err(channel_not_found(integration));
            };
            let label = super::contacts::channel_label(channel);
            let list = state.store.contacts().list(
                org,
                &visibility.access,
                &ContactListFilter {
                    integration_id: Some(integration),
                    query: search,
                    offset,
                    limit,
                },
            )?;
            sections.push(section_from_list(
                integration.to_string(),
                label,
                list,
                offset,
                "channel_contact",
                org,
            ));
        }
        None => {
            for channel in supported_channels {
                let Ok(integration) = channel.id.parse::<IntegrationId>() else {
                    continue;
                };
                let list = state.store.contacts().list(
                    org,
                    &visibility.access,
                    &ContactListFilter {
                        integration_id: Some(integration),
                        query: search.clone(),
                        offset: 0,
                        limit,
                    },
                )?;
                if list.items.is_empty() {
                    continue;
                }
                sections.push(section_from_list(
                    integration.to_string(),
                    super::contacts::channel_label(&channel),
                    list,
                    0,
                    "channel_contact",
                    org,
                ));
            }
        }
    }
    Ok(Json(ActiveContactTargetsJson { sections }))
}

fn normalize_verified(status: &NumberStatus, input_digits: &str) -> Option<String> {
    if let Some(phone) = status.phone.as_deref() {
        let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
        if (8..=15).contains(&digits.len()) {
            return Some(digits);
        }
    }
    let key = status.external_key(input_digits);
    if key.chars().all(|character| character.is_ascii_digit()) && (8..=15).contains(&key.len()) {
        Some(key)
    } else {
        None
    }
}

fn log_check(org: OrgId, integration: IntegrationId, outcome: &'static str) {
    tracing::info!(
        target: "poph_server::active_contact",
        org = %org,
        integration = %integration,
        outcome = outcome,
        "active contact number check"
    );
}

fn finish_verified(
    status: NumberStatus,
    input_digits: String,
    org: OrgId,
    integration: IntegrationId,
) -> Result<VerifiedNumber, ApiError> {
    if !status.exists {
        log_check(org, integration, "not_on_channel");
        return Err(not_on_channel());
    }
    let normalized_phone = normalize_verified(&status, &input_digits);
    log_check(org, integration, "exists");
    Ok(VerifiedNumber {
        status,
        normalized_phone,
    })
}

pub(super) async fn verify_number(
    state: &ServerState,
    org: OrgId,
    person: &str,
    integration: IntegrationId,
    phone: &str,
) -> Result<VerifiedNumber, ApiError> {
    let Some(input_digits) = phone_digits(phone) else {
        return Err(invalid_phone());
    };
    let now = state.store.now();
    if let Some(status) = state
        .contact_profile
        .cached_number(org, integration, &input_digits, now)
    {
        return finish_verified(status, input_digits, org, integration);
    }
    if !state
        .contact_profile
        .take_active_contact_check(org, person, integration, now)
    {
        log_check(org, integration, "rate_limited");
        return Err(rate_limited());
    }
    let Some(client) = state
        .whatsapp_resolver()
        .by_integration(org, integration)
        .and_then(|channel| channel.client)
    else {
        log_check(org, integration, "channel_check_failed");
        return Err(channel_check_failed());
    };
    let status = match tokio::time::timeout(
        NUMBER_CHECK_TIMEOUT,
        client.check_whatsapp_number(&input_digits),
    )
    .await
    {
        Ok(Ok(status)) => status,
        _ => {
            log_check(org, integration, "channel_check_failed");
            return Err(channel_check_failed());
        }
    };
    if status.exists {
        state
            .contact_profile
            .store_number(org, integration, &input_digits, status.clone(), now);
    }
    finish_verified(status, input_digits, org, integration)
}

fn existing_json(existing: ActiveContactExisting) -> ActiveContactExistingJson {
    ActiveContactExistingJson {
        conversation_id: existing.conversation_id.to_string(),
        scope: existing.scope.as_text().to_owned(),
        version: existing.version,
        status: existing.status.as_text().to_owned(),
        department: existing
            .department
            .map(|department| ActiveContactDepartmentJson {
                id: department.id.to_string(),
                name: department.name,
            }),
        attended_by: existing
            .attended_by
            .map(|attendant| ActiveContactAttendantJson {
                kind: attendant.kind,
                name: attendant.name,
            }),
    }
}

fn channel_json(channel: ActiveContactChannel) -> ActiveContactChannelJson {
    ActiveContactChannelJson {
        integration_id: channel.integration_id.to_string(),
        label: channel.label,
        personal_line: channel.personal_line,
        selected: channel.selected,
    }
}

fn preview_json(
    org: OrgId,
    target: &ActiveContactTarget,
    preview: ActiveContactPreview,
) -> ActiveContactCheckJson {
    let contact_id = target_contact_id(target);
    ActiveContactCheckJson {
        contact: ActiveContactContactJson {
            name: preview.contact.name,
            phone: preview.contact.phone,
            avatar_url: avatar_url(org, contact_id, preview.contact.avatar_version.as_deref()),
        },
        channels: preview.channels.into_iter().map(channel_json).collect(),
        existing: preview.existing.map(existing_json),
        assistant: preview
            .assistant
            .map(|assistant| ActiveContactAssistantJson {
                agent_id: assistant.agent_id.to_string(),
                name: assistant.name,
            }),
        suggested: preview.suggested.as_text().to_owned(),
    }
}

async fn selected_or_default_channel(
    state: &ServerState,
    org: OrgId,
    actor: &str,
    requested: Option<IntegrationId>,
    preview: &ActiveContactPreview,
) -> Result<Option<IntegrationId>, ApiError> {
    if let Some(integration) = requested {
        if preview
            .channels
            .iter()
            .any(|channel| channel.integration_id == integration)
        {
            return Ok(Some(integration));
        }
        return Err(not_compatible());
    }
    if let Some(channel) = preview.channels.iter().find(|channel| channel.selected) {
        return Ok(Some(channel.integration_id));
    }
    if preview.channels.is_empty() {
        let channels = compatible_visible_channels(state, org, actor).await?;
        if channels.is_empty() {
            return Err(not_compatible());
        }
        if let Some(disconnected) = channels.iter().find(|channel| !channel_connected(channel)) {
            return Err(channel_disconnected(&disconnected.id));
        }
        return Err(not_compatible());
    }
    Ok(None)
}

fn target_phone_for_check(
    target: &ActiveContactTarget,
    preview: &ActiveContactPreview,
) -> Option<String> {
    match target {
        ActiveContactTarget::Phone(raw) => phone_digits(raw),
        ActiveContactTarget::Contact(_) | ActiveContactTarget::ChannelContact(_) => {
            preview.contact.phone.as_deref().and_then(phone_digits)
        }
    }
}

fn target_with_normalized_phone(
    target: &ActiveContactTarget,
    verified: Option<&VerifiedNumber>,
) -> ActiveContactTarget {
    match (target, verified) {
        (ActiveContactTarget::Phone(_), Some(verified)) => {
            match verified.normalized_phone.as_deref() {
                Some(digits) => ActiveContactTarget::Phone(digits.to_owned()),
                None => target.clone(),
            }
        }
        _ => target.clone(),
    }
}

fn preview_request(
    person: &str,
    target: &ActiveContactTarget,
    integration: Option<IntegrationId>,
    destination: &ActiveContactDestination,
) -> ActiveContactPreviewRequest {
    ActiveContactPreviewRequest {
        actor_id: person.to_owned(),
        target: target.clone(),
        integration_id: integration,
        destination: destination.clone(),
    }
}

#[utoipa::path(operation_id = "org_active_contact_check", post, path = "/admin/v1/orgs/{org_id}/active-contact/check", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path)), request_body = ActiveContactCheckBody, responses((status = 200, description = "Number verified and reopen preview without writing", body = ActiveContactCheckJson), (status = 400, description = "Invalid body or field", body = crate::error::ErrorResponse), (status = 403, description = "Identity without a person or read level (`actor_required`)", body = crate::error::ErrorResponse), (status = 404, description = "Target, channel or department not found or not visible", body = crate::error::ErrorResponse), (status = 409, description = "Number without WhatsApp (`not_on_channel`), disconnected channel (`channel_disconnected`) or incompatible channel or destination (`not_compatible`)", body = crate::error::ErrorResponse), (status = 422, description = "Impossible phone format (`invalid_phone`)", body = crate::error::ErrorResponse), (status = 429, description = "Number check rate limit reached (`rate_limited`)", body = crate::error::ErrorResponse), (status = 503, description = "Number verification failed (`channel_check_failed`)", body = crate::error::ErrorResponse)))]
pub async fn check(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<ActiveContactCheckBody>, JsonRejection>,
) -> Result<Json<ActiveContactCheckJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let (_, person) = require_person(&state, org, &ident)?;
    let Json(body) =
        body.map_err(|_| ApiError::invalid("invalid JSON body for active contact check"))?;
    let (target, _) = parse_target(body.target)?;
    let destination = parse_destination(body.destination)?;
    let requested = parse_optional_integration(body.integration_id.as_deref())?;
    if let Some(integration) = requested {
        validate_requested_channel(&state, org, &person, integration, &destination).await?;
    }
    let preview = state
        .store
        .active_contact()
        .preview(
            org,
            preview_request(&person, &target, requested, &destination),
        )
        .map_err(active_store_error)?;
    let Some(integration) =
        selected_or_default_channel(&state, org, &person, requested, &preview).await?
    else {
        return Ok(Json(preview_json(org, &target, preview)));
    };
    let verified = match target_phone_for_check(&target, &preview) {
        Some(phone) => Some(verify_number(&state, org, &person, integration, &phone).await?),
        None => None,
    };
    let final_target = target_with_normalized_phone(&target, verified.as_ref());
    let final_preview = if final_target != target {
        state
            .store
            .active_contact()
            .preview(
                org,
                preview_request(&person, &final_target, Some(integration), &destination),
            )
            .map_err(active_store_error)?
    } else {
        preview
    };
    Ok(Json(preview_json(org, &final_target, final_preview)))
}

async fn updated_existing(
    state: &ServerState,
    org: OrgId,
    person: &str,
    target: &ActiveContactTarget,
    integration: IntegrationId,
    destination: &ActiveContactDestination,
) -> Option<ActiveContactExistingJson> {
    state
        .store
        .active_contact()
        .preview(
            org,
            preview_request(person, target, Some(integration), destination),
        )
        .ok()
        .and_then(|preview| preview.existing)
        .map(existing_json)
}

#[utoipa::path(operation_id = "org_active_contact_open", post, path = "/admin/v1/orgs/{org_id}/active-contact", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path)), request_body = ActiveContactOpenBody, responses((status = 201, description = "Conversation created", body = ActiveContactOpenedJson), (status = 200, description = "Conversation reopened, taken over or unchanged", body = ActiveContactOpenedJson), (status = 400, description = "Invalid body or field", body = crate::error::ErrorResponse), (status = 403, description = "Identity without a person or read level (`actor_required`)", body = crate::error::ErrorResponse), (status = 404, description = "Target, channel or department not found or not visible", body = crate::error::ErrorResponse), (status = 409, description = "Number without WhatsApp (`not_on_channel`), disconnected channel (`channel_disconnected`), incompatible channel or destination (`not_compatible`), missing assistant (`assistant_unavailable`) or changed conversation (`conversation_changed`)", body = crate::error::ErrorResponse), (status = 422, description = "Impossible phone format (`invalid_phone`)", body = crate::error::ErrorResponse), (status = 429, description = "Number check rate limit reached (`rate_limited`)", body = crate::error::ErrorResponse), (status = 503, description = "Number verification failed (`channel_check_failed`)", body = crate::error::ErrorResponse)))]
pub async fn open(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<ActiveContactOpenBody>, JsonRejection>,
) -> Result<axum::response::Response, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let (_, person) = require_person(&state, org, &ident)?;
    let Json(body) =
        body.map_err(|_| ApiError::invalid("invalid JSON body for active contact open"))?;
    let (target, _) = parse_target(body.target)?;
    let destination = parse_destination(body.destination)?;
    if matches!(destination, ActiveContactDestination::Department(_))
        && body.existing == ActiveContactExistingBody::Separate
    {
        return Err(ApiError::validation(
            "existing",
            "`separate` only applies to a personal destination",
        ));
    }
    let requested = parse_optional_integration(body.integration_id.as_deref())?;
    if let Some(integration) = requested {
        validate_requested_channel(&state, org, &person, integration, &destination).await?;
    }
    let preview = state
        .store
        .active_contact()
        .preview(
            org,
            preview_request(&person, &target, requested, &destination),
        )
        .map_err(active_store_error)?;
    let Some(integration) =
        selected_or_default_channel(&state, org, &person, requested, &preview).await?
    else {
        return Err(not_compatible());
    };
    let verified = match target_phone_for_check(&target, &preview) {
        Some(phone) => Some(verify_number(&state, org, &person, integration, &phone).await?),
        None => None,
    };
    let final_target = target_with_normalized_phone(&target, verified.as_ref());
    let existing = match body.existing {
        ActiveContactExistingBody::Reopen => ActiveContactExistingChoice::Reopen,
        ActiveContactExistingBody::Separate => ActiveContactExistingChoice::Separate,
    };
    let opened = state.store.active_contact().open(
        org,
        ActiveContactOpenRequest {
            actor_id: person.clone(),
            target: final_target.clone(),
            integration_id: integration,
            destination: destination.clone(),
            existing,
            expected_version: body.expected_version,
            with_assistant: body.with_assistant,
        },
    );
    let opened = match opened {
        Ok(opened) => opened,
        Err(StoreError::Domain(DomainError::VersionConflict { .. })) => {
            let current = updated_existing(
                &state,
                org,
                &person,
                &final_target,
                integration,
                &destination,
            )
            .await;
            return Err(conversation_changed(current));
        }
        Err(error) => return Err(active_store_error(error)),
    };
    if let Ok(conversation) = state.store.conversations().get(org, opened.conversation_id)
        && let Some(peer) = conversation
            .external_peer
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    {
        let integration_id = conversation.integration_id.unwrap_or(integration);
        let phone = if peer.chars().all(|character| character.is_ascii_digit()) {
            Some(peer.to_owned())
        } else {
            preview.contact.phone.as_deref().and_then(phone_digits)
        };
        let alias = verified.as_ref().and_then(|value| value.status.lid.clone());
        crate::contact_profile::schedule_contact_profile(
            &state,
            org,
            integration_id,
            peer.to_owned(),
            phone,
            alias,
        );
    }
    let _ = super::internal_chat::remember_own_name(&state, org, &ident);
    let status = if opened.outcome.is_created() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(ActiveContactOpenedJson {
            conversation_id: opened.conversation_id.to_string(),
            outcome: opened.outcome.as_text().to_owned(),
            personal: opened.personal,
        }),
    )
        .into_response())
}
