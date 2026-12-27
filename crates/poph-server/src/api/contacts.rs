use std::collections::HashMap;

use axum::extract::{
    Path, Query, State,
    rejection::{JsonRejection, QueryRejection},
};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use poph_store::contact_names::{LIMIT_NAME, clean_text};
use poph_store::{
    AdminIntegration, AvatarKey, ContactAccess, ContactConversationAccess, ContactDetail,
    ContactList, ContactListFilter, ContactListItem, ContactOrigin, ContactSyncState,
    DEFAULT_LIST_LIMIT, Page, StoreError,
};
use poph_types::{AgentId, DomainError, IntegrationId, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::members::{ActorVisibility, Authority, visibility_of};
use super::orgs::OrgPath;
use crate::auth::Identity;
use crate::avatar_sync::AvatarRequest;
use crate::error::{ApiError, id_from_url as parse_path_id};
use crate::manifests::ManifestFailure;
use crate::state::ServerState;

const MAX_SEARCH_CHARS: usize = 100;
const CHANNEL_LIST_PAGE: u32 = 200;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ContactsQuery {
    integration_id: Option<String>,
    q: Option<String>,
    offset: Option<u32>,
    limit: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContactPath {
    org_id: String,
    contact_id: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactsListJson)]
pub struct ContactsListJson {
    pub items: Vec<ContactItemJson>,
    pub total: u64,
    pub letters: Vec<ContactLetterJson>,
    pub sync: Option<ContactSyncJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactItemJson)]
pub struct ContactItemJson {
    pub id: String,
    pub name: String,
    pub letter: String,
    pub phone: Option<String>,
    pub avatar_version: Option<String>,
    pub origins: Vec<ContactOriginJson>,
    pub last_contact_at: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactOriginJson)]
pub struct ContactOriginJson {
    pub integration_id: Option<String>,
    pub label: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactLetterJson)]
pub struct ContactLetterJson {
    pub letter: String,
    pub count: u64,
    pub offset: u64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactSyncJson)]
pub struct ContactSyncJson {
    pub state: String,
    pub last_completed_at: Option<i64>,
    pub total: u64,
    pub hidden: u64,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactSourcesJson)]
pub struct ContactSourcesJson {
    pub items: Vec<ContactSourceJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactSourceJson)]
pub struct ContactSourceJson {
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
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactDetailJson)]
pub struct ContactDetailJson {
    pub id: String,
    pub name: String,
    pub letter: String,
    pub phone: Option<String>,
    pub avatar_version: Option<String>,
    pub integration_id: Option<String>,
    pub origins: Vec<ContactOriginDetailJson>,
    pub first_contact_at: i64,
    pub last_contact_at: i64,
    pub updated_at: i64,
    pub details: Option<Value>,
    pub details_at: Option<i64>,
    pub conversations: Vec<ContactConversationJson>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactOriginDetailJson)]
pub struct ContactOriginDetailJson {
    pub integration_id: Option<String>,
    pub label: String,
    pub kind: String,
    pub name: Option<String>,
    pub first_contact_at: i64,
    pub last_contact_at: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactConversationJson)]
pub struct ContactConversationJson {
    pub id: String,
    pub channel: String,
    pub integration_id: Option<String>,
    pub status: String,
    pub last_message_at: Option<i64>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = ContactSyncRequest)]
pub struct ContactSyncRequest {
    pub integration_id: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ContactSyncAcceptedJson)]
pub struct ContactSyncAcceptedJson {
    pub requested: bool,
}

pub(super) struct ContactVisibility {
    pub(super) actor: ActorVisibility,
    pub(super) access: ContactAccess,
    pub(super) conversations: ContactConversationAccess,
}

pub fn routes() -> Router<ServerState> {
    Router::new()
        .route("/admin/v1/orgs/{org_id}/contacts", get(list))
        .route("/admin/v1/orgs/{org_id}/contacts/sources", get(sources))
        .route("/admin/v1/orgs/{org_id}/contacts/{contact_id}", get(detail))
        .route("/admin/v1/orgs/{org_id}/contacts/sync", post(request_sync))
}

pub(super) fn contact_visibility(
    state: &ServerState,
    org: OrgId,
    ident: &Identity,
) -> Result<ContactVisibility, ApiError> {
    let actor = visibility_of(state, org, ident)?;
    let access = match actor.authority {
        Authority::Operator => {
            ContactAccess::operator(actor.actor_id.clone(), actor.departments.clone())
        }
        Authority::Manager | Authority::Viewer => ContactAccess::wide(actor.actor_id.clone()),
    };
    let conversations = match actor.authority {
        Authority::Operator => ContactConversationAccess::Operator {
            actor_id: actor.actor_id.clone(),
            departments: actor.departments.clone(),
        },
        Authority::Manager | Authority::Viewer => ContactConversationAccess::Wide,
    };
    Ok(ContactVisibility {
        actor,
        access,
        conversations,
    })
}

fn channel_department(
    state: &ServerState,
    org: OrgId,
    channel: &AdminIntegration,
) -> Result<Option<String>, ApiError> {
    if channel.has_assistant {
        let agent = state.store.agents().get(org, channel.agent_id)?;
        Ok(agent
            .default_department
            .map(|department| department.to_string()))
    } else {
        Ok(channel
            .configuration
            .get("department_id")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }
}

pub(super) fn channel_visible(
    state: &ServerState,
    org: OrgId,
    visibility: &ContactVisibility,
    channel: &AdminIntegration,
) -> Result<bool, ApiError> {
    if let Some(owner) = channel.owner_actor_id.as_deref() {
        return Ok(owner == visibility.actor.actor_id);
    }
    match visibility.actor.authority {
        Authority::Manager | Authority::Viewer => Ok(true),
        Authority::Operator => {
            let Some(department) = channel_department(state, org, channel)? else {
                return Ok(true);
            };
            Ok(visibility
                .actor
                .departments
                .iter()
                .any(|mine| mine.to_string() == department))
        }
    }
}

pub(super) async fn kind_has_contacts(state: &ServerState, kind: &str) -> bool {
    match state.manifests.manifest(kind).await {
        Ok(manifest) => manifest.capabilities.contacts,
        Err(ManifestFailure::Undeclared) => kind.eq_ignore_ascii_case("whatsapp"),
        Err(ManifestFailure::Unavailable { .. }) => false,
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContactOwnerKind {
    Agent,
    Member,
}

pub(super) fn primary_identifier(channel: &AdminIntegration) -> Option<String> {
    if !channel.kind.eq_ignore_ascii_case("whatsapp") {
        return None;
    }
    let phone = channel.configuration.get("phone")?.as_str()?.trim();
    if !phone
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '(' | ')' | '-'))
    {
        return None;
    }
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

pub(super) struct ChannelOwners {
    agents: HashMap<AgentId, String>,
    member: Option<String>,
}

impl ChannelOwners {
    pub(super) fn owner(
        &self,
        channel: &AdminIntegration,
    ) -> (Option<ContactOwnerKind>, Option<String>) {
        let (kind, name) = if channel.owner_actor_id.is_some() {
            (ContactOwnerKind::Member, self.member.as_ref())
        } else if channel.has_assistant {
            (ContactOwnerKind::Agent, self.agents.get(&channel.agent_id))
        } else {
            return (None, None);
        };
        (
            Some(kind),
            name.and_then(|name| clean_text(name, LIMIT_NAME)),
        )
    }
}

pub(super) fn channel_label(channel: &AdminIntegration) -> String {
    for key in ["label", "name", "evolution_instance_name"] {
        if let Some(value) = channel.configuration.get(key).and_then(Value::as_str)
            && let Some(clean) = clean_text(value, LIMIT_NAME)
        {
            return clean;
        }
    }
    let clean = clean_text(&channel.kind, LIMIT_NAME).unwrap_or_default();
    if clean.is_empty() {
        "channel".to_owned()
    } else {
        clean
    }
}

pub(super) fn channel_not_found(id: IntegrationId) -> ApiError {
    ApiError::not_found("integration", &id.to_string())
}

pub(super) fn contact_not_found(id: &str) -> ApiError {
    ApiError::not_found("contact", id)
}

pub(super) fn parse_integration_id(raw: &str) -> Result<IntegrationId, ApiError> {
    raw.trim()
        .parse::<IntegrationId>()
        .map_err(|_| ApiError::validation("integration_id", "provide an integration id"))
}

fn validate_search(raw: Option<String>) -> Result<Option<String>, ApiError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::validation("q", "provide at least 1 character"));
    }
    if text.chars().count() > MAX_SEARCH_CHARS {
        return Err(ApiError::validation(
            "q",
            format!("provide at most {MAX_SEARCH_CHARS} characters"),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

async fn visible_channel(
    state: &ServerState,
    org: OrgId,
    visibility: &ContactVisibility,
    integration: IntegrationId,
) -> Result<Option<AdminIntegration>, ApiError> {
    let channel = match state.store.get_org_integration(org, integration) {
        Ok(channel) => channel,
        Err(StoreError::Domain(DomainError::NotFound { .. })) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !channel_visible(state, org, visibility, &channel)? {
        return Ok(None);
    }
    if !kind_has_contacts(state, &channel.kind).await {
        return Ok(None);
    }
    Ok(Some(channel))
}

pub(super) fn visible_channels(
    state: &ServerState,
    org: OrgId,
    visibility: &ContactVisibility,
    identity: &Identity,
) -> Result<(Vec<AdminIntegration>, ChannelOwners), ApiError> {
    let mut channels = Vec::new();
    let mut after = None;
    loop {
        let page = Page {
            after,
            limit: CHANNEL_LIST_PAGE,
        };
        let batch = state.store.list_org_integrations(org, page, None)?;
        let count = batch.len();
        after = batch
            .last()
            .and_then(|channel| channel.id.parse::<IntegrationId>().ok())
            .map(|id| id.as_uuid());
        for channel in batch {
            if channel_visible(state, org, visibility, &channel)? {
                channels.push(channel);
            }
        }
        if count < CHANNEL_LIST_PAGE as usize || after.is_none() {
            break;
        }
    }
    let agent_ids: Vec<_> = channels
        .iter()
        .filter(|channel| channel.has_assistant)
        .map(|channel| channel.agent_id)
        .collect();
    let agents = state.store.agents().names(org, &agent_ids)?;
    let member = if channels
        .iter()
        .any(|channel| channel.owner_actor_id.is_some())
    {
        let actor = &visibility.actor.actor_id;
        match identity {
            Identity::External {
                name: Some(name), ..
            } if !name.trim().is_empty() => Some(name.clone()),
            _ => super::internal_chat::display_names(state, org, std::slice::from_ref(actor))?
                .remove(actor),
        }
    } else {
        None
    };
    Ok((channels, ChannelOwners { agents, member }))
}

fn origin_json(origin: ContactOrigin) -> ContactOriginJson {
    ContactOriginJson {
        integration_id: origin.integration_id.map(|id| id.to_string()),
        label: origin.label,
        kind: origin.kind,
    }
}

fn item_json(item: ContactListItem) -> ContactItemJson {
    ContactItemJson {
        id: item.id,
        name: item.name,
        letter: item.letter,
        phone: item.phone,
        avatar_version: item.avatar_version,
        origins: item.origins.into_iter().map(origin_json).collect(),
        last_contact_at: item.last_contact_at,
    }
}

fn request_list_avatars(state: &ServerState, org: OrgId, list: &ContactList) {
    let mut keys: Vec<AvatarKey> = Vec::new();
    for item in &list.items {
        let origin = item
            .origins
            .iter()
            .find(|origin| origin.integration_id.is_some() && origin.avatar_version.is_some())
            .or_else(|| {
                item.origins
                    .iter()
                    .find(|origin| origin.integration_id.is_some())
            });
        let Some(origin) = origin else {
            continue;
        };
        let Some(integration) = origin.integration_id else {
            continue;
        };
        if origin.external_key.trim().is_empty() {
            continue;
        }
        let key = AvatarKey::contact(integration, origin.external_key.clone());
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        return;
    }
    let now = state.store.now();
    let Ok(due) = state.store.avatars().keys_needing_refresh(org, &keys, now) else {
        return;
    };
    let requests: Vec<AvatarRequest> = due
        .into_iter()
        .map(|key| AvatarRequest::new(org, key.integration_id, key.kind, key.identity_key))
        .collect();
    state.avatar_sync.request_list_many(requests);
}

fn list_json(list: ContactList, sync: Option<ContactSyncJson>) -> ContactsListJson {
    ContactsListJson {
        items: list.items.into_iter().map(item_json).collect(),
        total: list.total,
        letters: list
            .letters
            .into_iter()
            .map(|letter| ContactLetterJson {
                letter: letter.letter,
                count: letter.count,
                offset: letter.offset,
            })
            .collect(),
        sync,
    }
}

fn sync_json(sync: ContactSyncState) -> ContactSyncJson {
    ContactSyncJson {
        state: sync.state,
        last_completed_at: sync.last_completed_at,
        total: sync.total,
        hidden: sync.hidden,
        error_code: sync.error_code,
    }
}

pub(super) fn detail_json(detail: ContactDetail) -> ContactDetailJson {
    ContactDetailJson {
        id: detail.id,
        name: detail.name,
        letter: detail.letter,
        phone: detail.phone,
        avatar_version: detail.avatar_version,
        integration_id: detail.integration_id.map(|id| id.to_string()),
        origins: detail
            .origins
            .into_iter()
            .map(|origin| ContactOriginDetailJson {
                integration_id: origin.integration_id.map(|id| id.to_string()),
                label: origin.label,
                kind: origin.kind,
                name: origin.name,
                first_contact_at: origin.first_contact_at,
                last_contact_at: origin.last_contact_at,
            })
            .collect(),
        first_contact_at: detail.first_contact_at,
        last_contact_at: detail.last_contact_at,
        updated_at: detail.updated_at,
        details: detail.details,
        details_at: detail.details_at,
        conversations: detail
            .conversations
            .into_iter()
            .map(|conversation| ContactConversationJson {
                id: conversation.id.to_string(),
                channel: conversation.channel,
                integration_id: conversation.integration_id.map(|id| id.to_string()),
                status: conversation.status.as_text().to_owned(),
                last_message_at: conversation.last_message_at,
                created_at: conversation.created_at,
            })
            .collect(),
    }
}

#[utoipa::path(operation_id = "org_contacts_list", get, path = "/admin/v1/orgs/{org_id}/contacts", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("integration_id" = Option<String>, Query), ("q" = Option<String>, Query), ("offset" = Option<u32>, Query), ("limit" = Option<u32>, Query)), responses((status = 200, description = "Contacts of the organization or of one visible channel", body = ContactsListJson), (status = 400, description = "Invalid query", body = crate::error::ErrorResponse), (status = 404, description = "Channel not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn list(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
    query: Result<Query<ContactsQuery>, QueryRejection>,
) -> Result<Json<ContactsListJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let Query(query) = query.map_err(|_| ApiError::invalid("invalid contact list parameters"))?;
    let visibility = contact_visibility(&state, org, &ident)?;
    let search = validate_search(query.q)?;
    let mut filter = ContactListFilter {
        integration_id: None,
        query: search,
        offset: query.offset.unwrap_or(0),
        limit: query.limit.unwrap_or(DEFAULT_LIST_LIMIT),
    };
    match query.integration_id.as_deref() {
        Some(raw) => {
            let integration = parse_integration_id(raw)?;
            if visible_channel(&state, org, &visibility, integration)
                .await?
                .is_none()
            {
                return Err(channel_not_found(integration));
            }
            filter.integration_id = Some(integration);
            let list = state
                .store
                .contacts()
                .list(org, &visibility.access, &filter)?;
            request_list_avatars(&state, org, &list);
            let sync = state.store.contacts().sync_state(org, integration)?;
            Ok(Json(list_json(list, Some(sync_json(sync)))))
        }
        None => {
            let list = state
                .store
                .contacts()
                .list(org, &visibility.access, &filter)?;
            request_list_avatars(&state, org, &list);
            Ok(Json(list_json(list, None)))
        }
    }
}

#[utoipa::path(operation_id = "org_contact_sources", get, path = "/admin/v1/orgs/{org_id}/contacts/sources", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path)), responses((status = 200, description = "Visible channels that declare contacts support", body = ContactSourcesJson)))]
pub async fn sources(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
) -> Result<Json<ContactSourcesJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let visibility = contact_visibility(&state, org, &ident)?;
    let (channels, owners) = visible_channels(&state, org, &visibility, &ident)?;
    let mut capabilities: HashMap<String, bool> = HashMap::new();
    let mut items = Vec::new();
    for channel in channels {
        let supported = match capabilities.get(&channel.kind) {
            Some(value) => *value,
            None => {
                let value = kind_has_contacts(&state, &channel.kind).await;
                capabilities.insert(channel.kind.clone(), value);
                value
            }
        };
        if !supported {
            continue;
        }
        let (owner_kind, owner_display_name) = owners.owner(&channel);
        items.push(ContactSourceJson {
            integration_id: channel.id.clone(),
            label: channel_label(&channel),
            kind: channel.kind.clone(),
            primary_identifier: primary_identifier(&channel),
            owner_kind,
            owner_display_name,
            personal: channel.owner_actor_id.is_some(),
            status: channel.status.clone(),
            connection_state: channel.connection_state.clone(),
        });
    }
    Ok(Json(ContactSourcesJson { items }))
}

#[utoipa::path(operation_id = "org_contact_detail", get, path = "/admin/v1/orgs/{org_id}/contacts/{contact_id}", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path), ("contact_id" = String, Path)), responses((status = 200, description = "Contact detail with visible origins and up to five recent conversations", body = ContactDetailJson), (status = 404, description = "Contact not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn detail(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<ContactPath>,
) -> Result<Json<ContactDetailJson>, ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let contact_id = path.contact_id.trim();
    if contact_id.is_empty() {
        return Err(contact_not_found(contact_id));
    }
    let visibility = contact_visibility(&state, org, &ident)?;
    let Some(detail) = state.store.contacts().detail(
        org,
        &visibility.access,
        &visibility.conversations,
        contact_id,
    )?
    else {
        return Err(contact_not_found(contact_id));
    };
    Ok(Json(detail_json(detail)))
}

#[utoipa::path(operation_id = "org_contact_sync_request", post, path = "/admin/v1/orgs/{org_id}/contacts/sync", tag = "contacts", security(("bearer" = [])), params(("org_id" = String, Path)), request_body = ContactSyncRequest, responses((status = 202, description = "Synchronization requested", body = ContactSyncAcceptedJson), (status = 400, description = "Invalid body", body = crate::error::ErrorResponse), (status = 403, description = "Read level cannot request synchronization", body = crate::error::ErrorResponse), (status = 404, description = "Channel not found or not visible", body = crate::error::ErrorResponse)))]
pub async fn request_sync(
    State(state): State<ServerState>,
    ident: Identity,
    Path(path): Path<OrgPath>,
    body: Result<Json<ContactSyncRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ContactSyncAcceptedJson>), ApiError> {
    let org = parse_path_id::<OrgId>(&path.org_id)?;
    ident.require_org(org)?;
    let Json(body) = body
        .map_err(|_| ApiError::invalid("invalid JSON body: use {\"integration_id\": \"...\"}"))?;
    let integration = parse_integration_id(&body.integration_id)?;
    let visibility = contact_visibility(&state, org, &ident)?;
    if visible_channel(&state, org, &visibility, integration)
        .await?
        .is_none()
    {
        return Err(channel_not_found(integration));
    }
    state
        .store
        .contacts()
        .request_sync(org, integration, state.store.now())?;
    Ok((
        StatusCode::ACCEPTED,
        Json(ContactSyncAcceptedJson { requested: true }),
    ))
}
