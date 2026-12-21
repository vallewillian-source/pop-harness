use std::collections::BTreeMap;
use std::sync::Arc;

use super::members::{Authority, authority_of};
use super::{ListJson, PageQuery, if_match_version, next_cursor};
use crate::{
    auth::Identity,
    cipher::CipherKey,
    error::{ApiError, id_from_url as parse_path_id},
    evolution::{
        WHATSAPP_INSTANCE_FIELD, WHATSAPP_INSTANCE_MAX, effective_instance_name,
        whatsapp_instance_name,
    },
    manifests::{ManifestFailure, validate_object},
    state::ServerState,
};
use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
};
use poph_store::{
    AdminIntegration, IntegrationAgentChange, IntegrationChange, IntegrationOwner, LIMIT_ACTOR_ID,
    Page, Status, StoreError,
};
use poph_types::{AgentId, DepartmentId, DomainError, IntegrationId, Manifest, OrgId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct PathParams {
    org_id: String,
    agent_id: String,
}
#[derive(Deserialize)]
pub struct ItemPath {
    org_id: String,
    agent_id: String,
    integration_id: String,
}
#[derive(Deserialize)]
pub struct OrgPathParams {
    org_id: String,
}
#[derive(Deserialize)]
pub struct OrgItemPath {
    org_id: String,
    integration_id: String,
}
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(as = IntegrationData)]
pub struct IntegrationData {
    #[doc = " Integration kind (`whatsapp`, ...). Required at creation and cannot be changed."]
    kind: Option<String>,
    #[doc = " Integration configuration. On `whatsapp`: `evolution_instance_name` and, only on a channel without an assistant, `department_id` (an active department of the organization)."]
    config_json: Option<Value>,
    #[doc = " Integration secrets, by manifest field name."]
    secrets: Option<BTreeMap<String, String>>,
    #[doc = " Integration status: `active`, `inactive` or `archived`."]
    status: Option<String>,
    #[schema(ignore = true)]
    #[serde(default, deserialize_with = "present_value")]
    #[doc = " Connection state of the channel. Not allowed at creation."]
    connection_state: Option<Value>,
    #[doc = " Assistant that answers the channel. On the org `POST`, send an active agent id of the organization, `null` or omit it for no assistant, or `owner_actor_id` instead; `agent_id` and `owner_actor_id` are mutually exclusive only when both are non-null (a `null` value beside a non-null value of the other key is ignored). On the org `PATCH`, omit it to keep the current assistant, send `null` for no assistant (with `config_json.department_id` when the organization has active departments), an active agent id to change the assistant, or combine it with `owner_actor_id` only as both `null` (any other combined value answers `422 validation_error` on `owner_actor_id`); a `PATCH` that changes the owner or the assistant refuses `config_json.evolution_instance_name` (`422 validation_error`). A channel without an assistant answers `agent_id: null`. The per-agent route refuses `agent_id`."]
    #[schema(value_type = Option<String>)]
    #[serde(default, deserialize_with = "present_value")]
    agent_id: Option<Value>,
    #[doc = " Internal user (`user:<id>`) that owns the channel. On the org `POST`, a string makes the channel member-owned: the value is trimmed and requires 1 to 200 characters, an actor that is not offboarded and the manager authority; `null` or omitted leaves it without a member owner, and a non-null value is mutually exclusive with a non-null `agent_id` (a `null` value beside a non-null value of the other key is ignored; both `null` target no assistant and no owner). On the org `PATCH`, a string changes the channel to member-owned under the same rules, `null` releases the owner and leaves the channel ownerless and connected, and `owner_actor_id` may appear together with `agent_id` only as both `null` (both target no assistant and no owner); any other mixed `null`+value or two-value combination answers `422 validation_error` on `owner_actor_id`. A member-owned channel refuses a `department_id` key in `config_json`, and a `PATCH` that changes the owner or the assistant refuses `config_json.evolution_instance_name` (`422 validation_error`). The per-agent routes refuse it."]
    #[schema(value_type = Option<String>)]
    #[serde(default, deserialize_with = "present_value")]
    owner_actor_id: Option<Value>,
}

fn present_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[schema(as = IntegrationJson)]
pub struct IntegrationJson {
    #[doc = " Integration id."]
    pub id: String,
    #[doc = " Assistant id, or `null` when the channel has no assistant."]
    pub agent_id: Option<String>,
    #[doc = " Owner kind of the channel: `agent` when an assistant answers it, `member` when an internal user owns it and `none` when it has no assistant and no owner."]
    pub owner_kind: String,
    #[doc = " Internal user (`user:<id>`) that owns the channel, or `null` when no member owns it."]
    pub owner_actor_id: Option<String>,
    #[doc = " Integration kind."]
    pub kind: String,
    #[doc = " Integration status: `active`, `inactive` or `archived`."]
    pub status: String,
    #[doc = " Connection state of the channel."]
    pub connection_state: String,
    #[doc = " Optimistic concurrency version."]
    pub version: u64,
    #[doc = " Whether a secret is stored."]
    pub has_secret: bool,
    #[doc = " Integration configuration; on a WhatsApp channel without an assistant it carries `department_id`."]
    pub configuration: Value,
    #[doc = " Names of the filled secret fields; `null` when there is a stored secret and no cipher key."]
    pub secrets_filled: Option<Vec<String>>,
}
fn validate_status(status: Option<String>) -> Result<Option<String>, ApiError> {
    if let Some(s) = &status {
        super::request_status(s)?;
    }
    Ok(status)
}
fn ids(org: &str, agent_id: &str, ident: &Identity) -> Result<(OrgId, AgentId), ApiError> {
    let org = parse_path_id::<OrgId>(org)?;
    ident.require_org(org)?;
    Ok((org, parse_path_id::<AgentId>(agent_id)?))
}

#[derive(Clone, Copy)]
enum IntegrationScope {
    Agent(AgentId),
    Org,
}

fn org_id(raw: &str, ident: &Identity) -> Result<OrgId, ApiError> {
    let org = parse_path_id::<OrgId>(raw)?;
    ident.require_org(org)?;
    Ok(org)
}

fn current_integration(
    store: &poph_store::Store,
    org: OrgId,
    scope: IntegrationScope,
    id: IntegrationId,
) -> Result<AdminIntegration, ApiError> {
    match scope {
        IntegrationScope::Agent(agent) => Ok(store.get_integration(org, agent, id)?),
        IntegrationScope::Org => Ok(store.get_org_integration(org, id)?),
    }
}

pub(super) fn reject_reserved_agent(
    store: &poph_store::Store,
    org: OrgId,
    agent: AgentId,
) -> Result<(), ApiError> {
    if store.agents().is_reserved(org, agent)? {
        return Err(ApiError::not_found("agent", &agent.to_string()));
    }
    Ok(())
}

fn value(v: AdminIntegration, key: Option<&CipherKey>) -> IntegrationJson {
    let owner_kind = v.owner_kind().to_owned();
    let owner_actor_id = v.owner_actor_id.clone();
    let filled = match (&v.encrypted_secrets, key) {
        (None, _) => Some(Vec::<String>::new()),
        (Some(_), None) => None,
        (Some(blob), Some(key)) => key
            .decifrar(blob)
            .ok()
            .map(|secrets| secrets.into_keys().collect()),
    };
    IntegrationJson {
        id: v.id,
        agent_id: v.has_assistant.then(|| v.agent_id.to_string()),
        owner_kind,
        owner_actor_id,
        kind: v.kind,
        status: v.status,
        connection_state: v.connection_state,
        version: v.version,
        has_secret: v.has_secret,
        configuration: v.configuration,
        secrets_filled: filled,
    }
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

fn sent_configuration(value: &Option<Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

fn sent_secrets(value: &Option<BTreeMap<String, String>>) -> bool {
    value.as_ref().is_some_and(|map| !map.is_empty())
}

fn check(
    field: &'static str,
    values: Option<&Value>,
    schema: &poph_types::JsonSchema,
) -> Result<(), ApiError> {
    let Some(values) = values else {
        return Ok(());
    };
    validate_object(values, &schema.0, field)
        .map_err(|failure| ApiError::validation(failure.field, failure.reason))
}

async fn kind_manifest(e: &ServerState, kind: &str) -> Result<Option<Manifest>, ApiError> {
    match e.manifests.manifest(kind).await {
        Ok(manifest) => Ok(Some(manifest)),
        Err(ManifestFailure::Undeclared) => Ok(None),
        Err(failure @ ManifestFailure::Unavailable { .. }) => Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "manifest_unavailable",
            failure.message(),
        )
        .with_details(json!({ "kind": kind }))),
    }
}

fn without_manifest() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "manifest_unavailable",
        "integration configuration requires the plugin manifest, available in the plugin hosting delivery",
    )
}

const WHATSAPP_KIND: &str = "whatsapp";

fn whatsapp_kind(kind: &str) -> bool {
    kind.trim().eq_ignore_ascii_case(WHATSAPP_KIND)
}

fn canonical_kind(kind: &str) -> String {
    let trimmed = kind.trim();
    if trimmed.eq_ignore_ascii_case(WHATSAPP_KIND) {
        WHATSAPP_KIND.to_owned()
    } else {
        trimmed.to_owned()
    }
}

const WHATSAPP_DEPARTMENT_FIELD: &str = "department_id";
const WHATSAPP_PHONE_FIELD: &str = "phone";
const OWNER_ACTOR_FIELD: &str = "owner_actor_id";

fn parse_owner_value(value: Option<&Value>) -> Result<Option<String>, ApiError> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => Ok(Some(raw.clone())),
        Some(_) => Err(unprocessable(OWNER_ACTOR_FIELD, "must be text or null")),
    }
}

fn reject_owner_department(configuration: Option<&Value>) -> Result<(), ApiError> {
    if configuration
        .and_then(Value::as_object)
        .is_some_and(|map| map.contains_key(WHATSAPP_DEPARTMENT_FIELD))
    {
        return Err(unprocessable(
            WHATSAPP_DEPARTMENT_FIELD,
            "a channel owned by a member does not accept a department",
        ));
    }
    Ok(())
}

pub(super) fn require_manager_for_member_owned(
    e: &ServerState,
    ident: &Identity,
    integration: &AdminIntegration,
) -> Result<(), ApiError> {
    if integration.owner_actor_id.is_some() && authority_of(e, ident) != Authority::Manager {
        return Err(ApiError::forbidden(
            "only a manager changes or disconnects a channel owned by a member",
        ));
    }
    Ok(())
}

fn require_manager_for_owner_change(e: &ServerState, ident: &Identity) -> Result<(), ApiError> {
    if authority_of(e, ident) != Authority::Manager {
        return Err(ApiError::forbidden(
            "only a manager changes the owner of a channel",
        ));
    }
    Ok(())
}

fn validate_owner_actor(e: &ServerState, org: OrgId, raw: &str) -> Result<String, ApiError> {
    let clean = raw.trim();
    if clean.is_empty() || clean.chars().count() > LIMIT_ACTOR_ID {
        return Err(unprocessable_field(
            OWNER_ACTOR_FIELD.to_owned(),
            format!("provide 1 to {LIMIT_ACTOR_ID} characters"),
        ));
    }
    if e.store
        .actor_offboarding()
        .state(org, clean)?
        .is_some_and(|state| state.inactive_at.is_some())
    {
        return Err(ApiError::conflict(
            "the actor was offboarded and waits for a new authenticated session",
        ));
    }
    Ok(clean.to_owned())
}

fn owner_filter(value: Option<&str>) -> Result<Option<String>, ApiError> {
    match value.map(str::trim) {
        None => Ok(None),
        Some("") => Err(ApiError::validation(
            "owner_actor_id",
            "provide a non-empty `owner_actor_id`",
        )),
        Some(text) => Ok(Some(text.to_owned())),
    }
}

fn unprocessable(field: &'static str, reason: impl Into<String>) -> ApiError {
    let field: String = field.to_owned();
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({ "field": field, "reason": reason.into() }))
}

fn department_required() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "department_required",
        "a channel without an assistant needs a department when the organization has active departments",
    )
    .with_details(json!({ "field": WHATSAPP_DEPARTMENT_FIELD }))
}

fn whatsapp_department(configuration: Option<&Value>) -> Result<Option<DepartmentId>, ApiError> {
    let Some(value) = configuration else {
        return Ok(None);
    };
    let Some(raw) = value.get(WHATSAPP_DEPARTMENT_FIELD) else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(text) = raw.as_str() else {
        return Err(unprocessable(WHATSAPP_DEPARTMENT_FIELD, "must be text"));
    };
    text.trim()
        .parse::<DepartmentId>()
        .map(Some)
        .map_err(|_| unprocessable(WHATSAPP_DEPARTMENT_FIELD, "provide a department id"))
}

fn validate_department(
    e: &ServerState,
    org: OrgId,
    has_assistant: bool,
    department: Option<DepartmentId>,
) -> Result<(), ApiError> {
    if has_assistant {
        if department.is_some() {
            return Err(unprocessable(
                WHATSAPP_DEPARTMENT_FIELD,
                "only a channel without an assistant accepts a department",
            ));
        }
        return Ok(());
    }
    match department {
        Some(id) => {
            let department = match e.store.departments().get(org, id) {
                Ok(department) => department,
                Err(StoreError::Domain(DomainError::NotFound { .. })) => {
                    return Err(unprocessable(
                        WHATSAPP_DEPARTMENT_FIELD,
                        "provide an active department of the organization",
                    ));
                }
                Err(error) => return Err(error.into()),
            };
            if department.status != Status::Active {
                return Err(unprocessable(
                    WHATSAPP_DEPARTMENT_FIELD,
                    "the department is not active",
                ));
            }
            Ok(())
        }
        None => {
            let (_, active) =
                e.store
                    .departments()
                    .list_query(org, None, Some(Status::Active), 1)?;
            if active > 0 {
                Err(department_required())
            } else {
                Ok(())
            }
        }
    }
}

fn set_department(configuration: &mut Value, department: DepartmentId) {
    if !configuration.is_object() {
        *configuration = empty_object();
    }
    if let Some(map) = configuration.as_object_mut() {
        map.insert(
            WHATSAPP_DEPARTMENT_FIELD.to_owned(),
            Value::String(department.to_string()),
        );
    }
}

fn whatsapp_configuration_for(instance: Option<&str>, department: Option<DepartmentId>) -> Value {
    match (instance, department) {
        (Some(instance), Some(department)) => json!({
            WHATSAPP_INSTANCE_FIELD: instance,
            WHATSAPP_DEPARTMENT_FIELD: department.to_string(),
        }),
        (Some(instance), None) => json!({ WHATSAPP_INSTANCE_FIELD: instance }),
        (None, Some(department)) => {
            json!({ WHATSAPP_DEPARTMENT_FIELD: department.to_string() })
        }
        (None, None) => empty_object(),
    }
}

enum RequestedInstance {
    Omitted,
    Removed,
    Named(String),
}

fn requested_instance_update(configuration: Option<&Value>) -> Result<RequestedInstance, ApiError> {
    let Some(object) = configuration.and_then(Value::as_object) else {
        return Ok(RequestedInstance::Omitted);
    };
    match object.get(WHATSAPP_INSTANCE_FIELD) {
        None => Ok(RequestedInstance::Omitted),
        Some(Value::Null) => Ok(RequestedInstance::Removed),
        Some(_) => whatsapp_instance(configuration)?
            .map(RequestedInstance::Named)
            .ok_or_else(|| invalid_instance_name("must be text")),
    }
}

fn live_instance_change_conflict() -> ApiError {
    ApiError::conflict(
        "disconnect the current Evolution instance before changing the effective instance name (`evolution_instance_name`)",
    )
    .with_details(json!({ "field": WHATSAPP_INSTANCE_FIELD }))
}

fn existing_instance_conflict() -> ApiError {
    ApiError::conflict(
        "the Evolution instance already exists and is connected or its state could not be verified; disconnect it before reusing the name",
    )
    .with_details(json!({ "field": WHATSAPP_INSTANCE_FIELD }))
}

struct WhatsappUpdateCheck<'a> {
    org: OrgId,
    id: IntegrationId,
    existing: &'a AdminIntegration,
    desired_explicit: Option<&'a str>,
    send_configuration: bool,
    check_prospective: bool,
    version: u64,
    initial_effective: Option<&'a str>,
}

fn whatsapp_update_guards(
    e: &ServerState,
    check: WhatsappUpdateCheck<'_>,
) -> Result<bool, ApiError> {
    let WhatsappUpdateCheck {
        org,
        id,
        existing,
        desired_explicit,
        send_configuration,
        check_prospective,
        version,
        initial_effective,
    } = check;
    if existing.version != version {
        return Err(ApiError::version_conflict(
            "integration",
            &id.to_string(),
            version,
            existing.version,
        ));
    }
    let declared = e
        .evolution_channel_for_integration(org, id)
        .map(|channel| channel.instance.as_str());
    let current_name = effective_instance_name(&existing.configuration, declared, id);
    if initial_effective.is_some_and(|initial| current_name != initial) {
        return Err(ApiError::version_conflict(
            "integration",
            &id.to_string(),
            version,
            existing.version,
        ));
    }
    if !e
        .whatsapp_resolver()
        .owns_instance_uniquely(&current_name, org, id)?
    {
        return Err(instance_name_conflict(&current_name));
    }
    if !send_configuration {
        return Ok(false);
    }
    let fresh_old = whatsapp_instance_name(&existing.configuration);
    let desired_effective = desired_explicit
        .map(str::to_owned)
        .unwrap_or_else(|| effective_instance_name(&empty_object(), declared, id));
    let release =
        current_name != desired_effective || (fresh_old.is_some() && fresh_old != desired_explicit);
    if release
        && !existing
            .connection_state
            .trim()
            .eq_ignore_ascii_case("disconnected")
    {
        return Err(live_instance_change_conflict());
    }
    if check_prospective {
        check_instance_name(e, org, &desired_effective, Some((org, id)))?;
    }
    Ok(release)
}

fn set_explicit_instance(configuration: &mut Value, instance: Option<&str>) {
    if !configuration.is_object() {
        *configuration = empty_object();
    }
    if let Some(map) = configuration.as_object_mut() {
        match instance {
            Some(name) => {
                map.insert(
                    WHATSAPP_INSTANCE_FIELD.to_owned(),
                    Value::String(name.to_owned()),
                );
            }
            None => {
                map.remove(WHATSAPP_INSTANCE_FIELD);
            }
        }
    }
}

fn invalid_instance_name(reason: &str) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_instance_name",
        format!("the Evolution instance name is invalid: {reason}"),
    )
    .with_details(json!({ "field": WHATSAPP_INSTANCE_FIELD }))
}

fn whatsapp_instance(configuration: Option<&Value>) -> Result<Option<String>, ApiError> {
    let Some(value) = configuration else {
        return Ok(None);
    };
    let Some(raw) = value.get(WHATSAPP_INSTANCE_FIELD) else {
        return Ok(None);
    };
    let Some(text) = raw.as_str() else {
        return Err(invalid_instance_name("must be text"));
    };
    let name = text.trim();
    let valid = !name.is_empty()
        && name.chars().count() <= WHATSAPP_INSTANCE_MAX
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid {
        return Err(
            invalid_instance_name("must have 1 to 120 letters, digits, `_` or `-`").with_details(
                json!({
                    "field": WHATSAPP_INSTANCE_FIELD,
                    "instance_name": name,
                }),
            ),
        );
    }
    Ok(Some(name.to_owned()))
}

fn derived_instance_name(integration: IntegrationId) -> String {
    format!(
        "poph-{}",
        integration.to_string().replace('-', "").to_lowercase()
    )
}

fn instance_name_taken(name: &str, integration: IntegrationId, same_org: bool) -> ApiError {
    let mut details = json!({
        "field": WHATSAPP_INSTANCE_FIELD,
        "instance_name": name,
    });
    if same_org {
        details["integration_id"] = json!(integration.to_string());
    }
    ApiError::new(
        StatusCode::CONFLICT,
        "instance_name_taken",
        "the Evolution instance name is already used by another integration",
    )
    .with_details(details)
}

pub(super) fn instance_name_conflict(name: &str) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "instance_name_taken",
        "the Evolution instance name is already used by another integration",
    )
    .with_details(json!({
        "field": WHATSAPP_INSTANCE_FIELD,
        "instance_name": name,
    }))
}

fn instance_name_lock(e: &ServerState) -> Arc<tokio::sync::Mutex<()>> {
    Arc::clone(&e.instance_name_lock)
}

pub(super) fn whatsapp_mutation_lock(e: &ServerState) -> Arc<tokio::sync::Mutex<()>> {
    Arc::clone(&e.whatsapp_mutation_lock)
}

fn check_instance_name(
    e: &ServerState,
    org: OrgId,
    name: &str,
    owner: Option<(OrgId, IntegrationId)>,
) -> Result<(), ApiError> {
    if name.starts_with("poph-")
        && owner
            .map(|(_, integration)| derived_instance_name(integration))
            .as_deref()
            != Some(name)
    {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "instance_name_reserved",
            "instance names starting with `poph-` belong to the integration that owns the derived name",
        )
        .with_details(json!({
            "field": WHATSAPP_INSTANCE_FIELD,
            "instance_name": name,
        })));
    }
    let resolver = e.whatsapp_resolver();
    let conflicts: Vec<_> = resolver
        .instance_owners(name)?
        .into_iter()
        .filter(|current| owner != Some((current.org, current.integration)))
        .collect();
    if conflicts.is_empty() {
        return Ok(());
    }
    if conflicts.len() == 1 && conflicts[0].org == org {
        return Err(instance_name_taken(name, conflicts[0].integration, true));
    }
    Err(instance_name_conflict(name))
}

async fn provision_whatsapp(e: &ServerState, instance: &str) -> Result<(), ApiError> {
    let Some(runtime) = e.evolution_runtime() else {
        tracing::warn!(
            target: "poph_server::integrations",
            instance = %instance,
            "without `[evolution].url_base`/`EVOLUTION_API_KEY`: refusing to bind an explicit instance name that cannot be verified or provisioned"
        );
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "whatsapp_not_configured",
            "this server has no Evolution environment (`[evolution].url_base` and `EVOLUTION_API_KEY`): a reusable explicit instance name cannot be verified or provisioned",
        ));
    };
    let client = runtime
        .client(instance)
        .map_err(|error| super::whatsapp::evolution_error(error, "provision instance"))?;
    match client.create_instance().await {
        Ok(_) => Ok(()),
        Err(error) if error.instance_already_exists() => {
            let Ok(state) = client.connection_state().await else {
                return Err(existing_instance_conflict());
            };
            if matches!(
                state.trim().to_ascii_lowercase().as_str(),
                "close" | "closed" | "disconnected"
            ) {
                Ok(())
            } else {
                Err(existing_instance_conflict())
            }
        }
        Err(error) => Err(super::whatsapp::evolution_error(
            error,
            "provision instance",
        )),
    }
}

struct Prepared {
    configuration: Option<Value>,
    secrets: Option<Option<Vec<u8>>>,
}

fn prepare(
    e: &ServerState,
    manifest: &Manifest,
    configuration: Option<&Value>,
    secrets: Option<BTreeMap<String, String>>,
) -> Result<Prepared, ApiError> {
    let configuration = match configuration {
        None => None,
        Some(Value::Null) => Some(empty_object()),
        Some(value) => {
            check("config_json", Some(value), &manifest.configuration)?;
            Some(value.clone())
        }
    };
    let Some(secrets) = secrets else {
        return Ok(Prepared {
            configuration,
            secrets: None,
        });
    };
    let secrets: BTreeMap<String, String> = secrets
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
    let as_value = Value::Object(
        secrets
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect(),
    );
    check("secrets", Some(&as_value), &manifest.secrets)?;
    if secrets.is_empty() {
        return Ok(Prepared {
            configuration,
            secrets: Some(None),
        });
    }
    let key = e.encryption_key.as_deref().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "cipher_unavailable",
            "the server is without the cipher key (`POPH_CIPHER_KEY`): an integration secret is not written in clear",
        )
    })?;
    let blob = key.cifrar(&secrets).map_err(|failure| {
        tracing::error!(%failure, "failed to encrypt integration secret");
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cipher_failed",
            "could not encrypt the integration secret",
        )
    })?;
    Ok(Prepared {
        configuration,
        secrets: Some(Some(blob)),
    })
}

fn merge_secrets(
    e: &ServerState,
    new: BTreeMap<String, String>,
    previous: Option<&[u8]>,
) -> Result<BTreeMap<String, String>, ApiError> {
    let mut merged = match previous {
        None => BTreeMap::new(),
        Some(blob) => {
            let key = e.encryption_key.as_deref().ok_or_else(|| {
                ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "cipher_unavailable",
                    "the server is without the cipher key (`POPH_CIPHER_KEY`): I cannot read the secrets already written to merge the new ones",
                )
            })?;
            key.decifrar(blob).map_err(|failure| {
                tracing::error!(%failure, "integration secret unreadable with the current key");
                ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "cipher_unavailable",
                    format!("the stored secrets do not open with the current key: {failure}"),
                )
            })?
        }
    };
    for (name, value) in new {
        if value.is_empty() {
            merged.remove(&name);
        } else {
            merged.insert(name, value);
        }
    }
    Ok(merged)
}

#[utoipa::path(operation_id = "integrations_list", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("limit"=Option<u32>,Query),("cursor"=Option<String>,Query)),security(("bearer"=[])),responses((status=200,description="Integrations",body=ListJson<IntegrationJson>)))]
pub async fn list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    query: Result<Query<PageQuery>, QueryRejection>,
) -> Result<Json<ListJson<IntegrationJson>>, ApiError> {
    let (org, agent_id) = ids(&c.org_id, &c.agent_id, &ident)?;
    reject_reserved_agent(&e.store, org, agent_id)?;
    let Query(q) = query.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let page = q.page()?;
    let items = e.store.list_integrations(org, agent_id, page)?;
    Ok(Json(page_json(&e, page, items)))
}

#[utoipa::path(operation_id = "integrations_show", get,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Integration",body=IntegrationJson)))]
pub async fn show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
) -> Result<Json<IntegrationJson>, ApiError> {
    let (org, agent_id) = ids(&c.org_id, &c.agent_id, &ident)?;
    reject_reserved_agent(&e.store, org, agent_id)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    Ok(Json(value(
        e.store.get_integration(org, agent_id, id)?,
        e.encryption_key.as_deref(),
    )))
}

#[utoipa::path(operation_id = "org_integrations_list", get,path="/admin/v1/orgs/{org_id}/integrations",tag="integrations",params(("org_id"=String,Path),("owner_actor_id"=Option<String>,Query,description="Only integrations owned by this internal user (`user:<id>`); empty answers `400 validation_error`"),("limit"=Option<u32>,Query),("cursor"=Option<String>,Query)),security(("bearer"=[])),responses((status=200,description="Integrations of the organization",body=ListJson<IntegrationJson>),(status=400,description="Invalid `owner_actor_id` or pagination parameters",body=crate::error::ErrorResponse),(status=403,description="Identity of another organization",body=crate::error::ErrorResponse)))]
pub async fn org_list(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPathParams>,
    query: Result<Query<OrgIntegrationsQuery>, QueryRejection>,
) -> Result<Json<ListJson<IntegrationJson>>, ApiError> {
    let org = org_id(&c.org_id, &ident)?;
    let Query(q) = query.map_err(|_| ApiError::invalid("invalid pagination parameters"))?;
    let page = PageQuery {
        limit: q.limit,
        cursor: q.cursor,
    }
    .page()?;
    let owner = owner_filter(q.owner_actor_id.as_deref())?;
    let items = e.store.list_org_integrations(org, page, owner.as_deref())?;
    Ok(Json(page_json(&e, page, items)))
}

#[derive(Debug, Default, Deserialize)]
pub struct OrgIntegrationsQuery {
    limit: Option<u32>,
    cursor: Option<String>,
    #[serde(rename = "owner_actor_id")]
    owner_actor_id: Option<String>,
}

#[utoipa::path(operation_id = "org_integrations_show", get,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Integration",body=IntegrationJson),(status=404,description="Integration not found in the org",body=crate::error::ErrorResponse)))]
pub async fn org_show(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgItemPath>,
) -> Result<Json<IntegrationJson>, ApiError> {
    let org = org_id(&c.org_id, &ident)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    Ok(Json(value(
        e.store.get_org_integration(org, id)?,
        e.encryption_key.as_deref(),
    )))
}

fn page_json(
    e: &ServerState,
    page: Page,
    items: Vec<AdminIntegration>,
) -> ListJson<IntegrationJson> {
    let items: Vec<IntegrationJson> = items
        .into_iter()
        .map(|item| value(item, e.encryption_key.as_deref()))
        .collect();
    let next_cursor = next_cursor(&items, page.limit, |item| item.id.clone());
    ListJson { items, next_cursor }
}

fn apply_department(configuration: &mut Option<Value>, department: Option<DepartmentId>) {
    let Some(department) = department else {
        return;
    };
    match configuration {
        Some(value) => set_department(value, department),
        None => {
            let mut value = empty_object();
            set_department(&mut value, department);
            *configuration = Some(value);
        }
    }
}

fn unprocessable_field(field: String, reason: impl Into<String>) -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "validation_error",
        format!("field `{field}` is invalid"),
    )
    .with_details(json!({ "field": field, "reason": reason.into() }))
}

fn reject_phone_configuration(configuration: Option<&Value>) -> Result<(), ApiError> {
    let Some(map) = configuration.and_then(Value::as_object) else {
        return Ok(());
    };
    if map.contains_key(WHATSAPP_PHONE_FIELD) {
        return Err(unprocessable(
            "config_json.phone",
            "the phone is managed by the server and cannot be changed through this route",
        ));
    }
    Ok(())
}

fn reject_unauthorized_whatsapp_configuration(
    configuration: Option<&Value>,
) -> Result<(), ApiError> {
    let Some(map) = configuration.and_then(Value::as_object) else {
        return Ok(());
    };
    for key in map.keys() {
        if key != WHATSAPP_INSTANCE_FIELD
            && key != WHATSAPP_DEPARTMENT_FIELD
            && key != WHATSAPP_PHONE_FIELD
        {
            return Err(unprocessable_field(
                format!("config_json.{key}"),
                "only `evolution_instance_name` and `department_id` can be changed through this route",
            ));
        }
    }
    Ok(())
}

fn validated_agent_configuration(
    is_whatsapp: bool,
    configuration: Option<&Value>,
) -> Result<Option<Value>, ApiError> {
    let Some(configuration) = configuration else {
        return Ok(None);
    };
    if matches!(configuration, Value::Null) {
        return Ok(None);
    }
    let Value::Object(map) = configuration else {
        return Err(unprocessable("config_json", "must be an object"));
    };
    if map.contains_key(WHATSAPP_PHONE_FIELD) {
        return Err(unprocessable(
            "config_json.phone",
            "the phone is managed by the server and cannot be changed through this route",
        ));
    }
    if is_whatsapp {
        reject_unauthorized_whatsapp_configuration(Some(configuration))?;
    }
    Ok(Some(Value::Object(map.clone())))
}

fn validate_change_target(
    e: &ServerState,
    org: OrgId,
    id: IntegrationId,
    owner: &IntegrationOwner,
    department: Option<DepartmentId>,
    version: u64,
) -> Result<(), ApiError> {
    match e
        .store
        .validate_integration_change_target(org, id, owner, department, version)
    {
        Ok(()) => Ok(()),
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            Err(unprocessable(field, reason))
        }
        Err(error) => Err(error.into()),
    }
}

async fn create_integration(
    e: &ServerState,
    ident: &Identity,
    org: OrgId,
    agent: Option<AgentId>,
    owner: Option<String>,
    d: IntegrationData,
) -> Result<(StatusCode, Json<IntegrationJson>), ApiError> {
    if d.connection_state.is_some() {
        return Err(ApiError::validation(
            "connection_state",
            "not allowed at creation",
        ));
    }
    let member_owner = match owner {
        Some(raw) => Some(validate_owner_actor(e, org, &raw)?),
        None => None,
    };
    if member_owner.is_some() {
        reject_owner_department(d.config_json.as_ref())?;
    }
    let raw_kind = d
        .kind
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| ApiError::validation("kind", "required"))?;
    let kind = canonical_kind(&raw_kind);
    let status = validate_status(d.status)?.unwrap_or_else(|| "active".into());
    let send = sent_configuration(&d.config_json) || sent_secrets(&d.secrets);
    let whatsapp = whatsapp_kind(&kind);
    let instance = if whatsapp {
        whatsapp_instance(d.config_json.as_ref())?
    } else {
        None
    };
    let department = if whatsapp && member_owner.is_none() {
        whatsapp_department(d.config_json.as_ref())?
    } else {
        None
    };
    if whatsapp && member_owner.is_none() {
        validate_department(e, org, agent.is_some(), department)?;
    }
    let (configuration, secrets) = match kind_manifest(e, &kind).await? {
        Some(manifest) => {
            let without_configuration = empty_object();
            let prepared = prepare(
                e,
                &manifest,
                Some(d.config_json.as_ref().unwrap_or(&without_configuration)),
                Some(d.secrets.clone().unwrap_or_default()),
            )?;
            let mut configuration = prepared.configuration;
            if whatsapp {
                apply_department(&mut configuration, department);
            }
            (
                configuration.unwrap_or_else(empty_object),
                prepared.secrets.flatten(),
            )
        }
        None if whatsapp && !sent_secrets(&d.secrets) => (
            whatsapp_configuration_for(instance.as_deref(), department),
            None,
        ),
        None if send => return Err(without_manifest()),
        None => (empty_object(), None),
    };
    let mut name_guard = None;
    if whatsapp && let Some(instance) = instance.as_deref() {
        name_guard = Some(instance_name_lock(e).lock_owned().await);
        check_instance_name(e, org, instance, None)?;
        provision_whatsapp(e, instance).await?;
    }
    let created = match (agent, member_owner) {
        (Some(agent_id), _) => e.store.create_integration_with_config(
            org,
            agent_id,
            kind,
            status,
            configuration,
            secrets,
        ),
        (None, Some(actor)) => e.store.create_org_integration(
            org,
            IntegrationOwner::Member(actor),
            kind,
            status,
            configuration,
            secrets,
        ),
        (None, None) => e.store.create_org_integration(
            org,
            IntegrationOwner::None,
            kind,
            status,
            configuration,
            secrets,
        ),
    };
    drop(name_guard);
    let v = match created {
        Ok(v) => v,
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            return Err(unprocessable(field, reason));
        }
        Err(error) => return Err(error.into()),
    };
    super::audit::register(e, ident, Some(org), "create", "integration", v.id.clone())?;
    e.wake_evolution_socket();
    Ok((
        StatusCode::CREATED,
        Json(value(v, e.encryption_key.as_deref())),
    ))
}

#[utoipa::path(operation_id = "integrations_create", post,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path)),security(("bearer"=[])),request_body=IntegrationData,responses((status=201,description="Integration created",body=IntegrationJson)))]
pub async fn create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<PathParams>,
    body: Result<Json<IntegrationData>, JsonRejection>,
) -> Result<(StatusCode, Json<IntegrationJson>), ApiError> {
    let (org, agent_id) = ids(&c.org_id, &c.agent_id, &ident)?;
    reject_reserved_agent(&e.store, org, agent_id)?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid integration JSON body"))?;
    if d.owner_actor_id.is_some() {
        return Err(unprocessable(
            OWNER_ACTOR_FIELD,
            "create a channel owned by a member on the org route",
        ));
    }
    if d.agent_id.is_some() {
        return Err(unprocessable(
            "agent_id",
            "the assistant is defined by the route",
        ));
    }
    create_integration(&e, &ident, org, Some(agent_id), None, d).await
}

#[utoipa::path(operation_id = "org_integrations_create", post,path="/admin/v1/orgs/{org_id}/integrations",tag="integrations",params(("org_id"=String,Path)),security(("bearer"=[])),request_body=IntegrationData,responses((status=201,description="Integration created; `agent_id` is `null` when the channel has no assistant; `owner_kind` is `agent`, `member` or `none`",body=IntegrationJson),(status=403,description="Creating a channel owned by a member requires the manager authority",body=crate::error::ErrorResponse),(status=404,description="Assistant not found in the org or reserved",body=crate::error::ErrorResponse),(status=409,description="The member owner was offboarded or an instance name conflict",body=crate::error::ErrorResponse),(status=422,description="Invalid configuration, department (`department_required`), `owner_actor_id` (format, type or mutually exclusive with `agent_id`) or a department on a member-owned channel",body=crate::error::ErrorResponse)))]
pub async fn org_create(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgPathParams>,
    body: Result<Json<IntegrationData>, JsonRejection>,
) -> Result<(StatusCode, Json<IntegrationJson>), ApiError> {
    let org = org_id(&c.org_id, &ident)?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid integration JSON body"))?;
    if !matches!(d.owner_actor_id, None | Some(Value::Null))
        && authority_of(&e, &ident) != Authority::Manager
    {
        return Err(ApiError::forbidden(
            "only a manager creates a channel owned by a member",
        ));
    }
    let owner = parse_owner_value(d.owner_actor_id.as_ref())?;
    let agent = match d.agent_id.as_ref() {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => {
            let agent: AgentId = raw
                .trim()
                .parse()
                .map_err(|_| unprocessable("agent_id", "provide an agent id"))?;
            reject_reserved_agent(&e.store, org, agent)?;
            Some(agent)
        }
        Some(_) => return Err(unprocessable("agent_id", "must be text or null")),
    };
    if owner.is_some() && agent.is_some() {
        return Err(unprocessable(
            OWNER_ACTOR_FIELD,
            "mutually exclusive with `agent_id`",
        ));
    }
    create_integration(&e, &ident, org, agent, owner, d).await
}

async fn update_integration(
    e: &ServerState,
    ident: &Identity,
    org: OrgId,
    scope: IntegrationScope,
    id: IntegrationId,
    h: HeaderMap,
    body: Result<Json<IntegrationData>, JsonRejection>,
) -> Result<Json<IntegrationJson>, ApiError> {
    let version = if_match_version(&h, "integration")?;
    let Json(d) = body.map_err(|_| ApiError::invalid("invalid integration JSON body"))?;
    let requested: Option<IntegrationOwner> =
        match (scope, d.agent_id.as_ref(), d.owner_actor_id.as_ref()) {
            (IntegrationScope::Agent(_), Some(_), _) => {
                return Err(unprocessable(
                    "agent_id",
                    "changing the assistant is not supported",
                ));
            }
            (IntegrationScope::Agent(_), _, Some(_)) => {
                return Err(unprocessable(
                    OWNER_ACTOR_FIELD,
                    "the per-agent route does not change the owner",
                ));
            }
            (IntegrationScope::Org, Some(agent), Some(owner)) => {
                if matches!(agent, Value::Null) && matches!(owner, Value::Null) {
                    Some(IntegrationOwner::None)
                } else {
                    return Err(unprocessable(
                        OWNER_ACTOR_FIELD,
                        "provide either `agent_id` or `owner_actor_id`, not both",
                    ));
                }
            }
            (IntegrationScope::Org, Some(Value::Null), None) => Some(IntegrationOwner::None),
            (IntegrationScope::Org, Some(Value::String(raw)), None) => {
                let agent = raw
                    .trim()
                    .parse::<AgentId>()
                    .map_err(|_| unprocessable("agent_id", "provide an agent id"))?;
                Some(IntegrationOwner::Agent(agent))
            }
            (IntegrationScope::Org, Some(_), None) => {
                return Err(unprocessable("agent_id", "must be text or null"));
            }
            (IntegrationScope::Org, None, Some(Value::Null)) => Some(IntegrationOwner::None),
            (IntegrationScope::Org, None, Some(Value::String(raw))) => {
                Some(IntegrationOwner::Member(raw.clone()))
            }
            (IntegrationScope::Org, None, Some(_)) => {
                return Err(unprocessable(OWNER_ACTOR_FIELD, "must be text or null"));
            }
            (IntegrationScope::Org, None, None) | (IntegrationScope::Agent(_), None, None) => None,
        };
    let changing_target = requested.is_some();
    if d.kind.is_some() {
        return Err(ApiError::validation("kind", "cannot be changed"));
    }
    if d.connection_state.is_some() {
        return Err(ApiError::validation(
            "connection_state",
            "not allowed on update; use the WhatsApp state or disconnect route",
        ));
    }
    let send_configuration = sent_configuration(&d.config_json);
    let touches_configuration = send_configuration || sent_secrets(&d.secrets);
    reject_phone_configuration(d.config_json.as_ref())?;
    if d.status.is_none() && !touches_configuration && !changing_target {
        return Err(ApiError::invalid("nothing to change"));
    }
    let status = validate_status(d.status)?;
    let existing = current_integration(&e.store, org, scope, id)?;
    if changing_target {
        if existing.owner_actor_id.is_some() {
            require_manager_for_member_owned(e, ident, &existing)?;
        } else if matches!(requested.as_ref(), Some(IntegrationOwner::Member(_))) {
            require_manager_for_owner_change(e, ident)?;
        }
    }
    if existing.version != version {
        return Err(ApiError::version_conflict(
            "integration",
            &id.to_string(),
            version,
            existing.version,
        ));
    }
    let requested = match requested {
        Some(IntegrationOwner::Member(raw)) => Some(IntegrationOwner::Member(
            validate_owner_actor(e, org, &raw)?,
        )),
        other => other,
    };
    let effective_member_owned = match requested.as_ref() {
        Some(IntegrationOwner::Member(_)) => true,
        Some(_) => false,
        None => existing.owner_actor_id.is_some(),
    };
    if effective_member_owned {
        reject_owner_department(d.config_json.as_ref())?;
    }
    let is_whatsapp = whatsapp_kind(&existing.kind);
    if is_whatsapp {
        reject_unauthorized_whatsapp_configuration(d.config_json.as_ref())?;
    }
    let effective_has_assistant = match requested.as_ref() {
        Some(IntegrationOwner::Agent(_)) => true,
        Some(_) => false,
        None => existing.has_assistant,
    };
    let change_overlay = if changing_target && send_configuration {
        validated_agent_configuration(is_whatsapp, d.config_json.as_ref())?
    } else {
        None
    };
    let mut department = None;
    if is_whatsapp && !effective_member_owned {
        if changing_target {
            let requested_department = whatsapp_department(d.config_json.as_ref())?;
            validate_department(e, org, effective_has_assistant, requested_department)?;
            department = requested_department;
        } else if touches_configuration && send_configuration {
            let requested_department = whatsapp_department(d.config_json.as_ref())?;
            validate_department(e, org, existing.has_assistant, requested_department)?;
            department = requested_department;
        }
    }
    if let Some(target) = requested.as_ref() {
        validate_change_target(e, org, id, target, department, version)?;
    }
    if changing_target
        && is_whatsapp
        && d.config_json
            .as_ref()
            .and_then(Value::as_object)
            .is_some_and(|configuration| configuration.contains_key(WHATSAPP_INSTANCE_FIELD))
    {
        return Err(unprocessable(
            WHATSAPP_INSTANCE_FIELD,
            "changing the owner or the assistant cannot change `evolution_instance_name`",
        ));
    }
    let declared_instance = is_whatsapp
        .then(|| {
            e.evolution_channel_for_integration(org, id)
                .map(|channel| channel.instance.clone())
        })
        .flatten();
    let old_explicit = is_whatsapp
        .then(|| whatsapp_instance_name(&existing.configuration).map(str::to_owned))
        .flatten();
    let current_effective = is_whatsapp.then(|| {
        effective_instance_name(&existing.configuration, declared_instance.as_deref(), id)
    });
    let mut desired_explicit = old_explicit.clone();
    let mut provision_instance = None;
    if is_whatsapp && send_configuration {
        match requested_instance_update(d.config_json.as_ref())? {
            RequestedInstance::Omitted => {}
            RequestedInstance::Removed => desired_explicit = None,
            RequestedInstance::Named(name) => {
                desired_explicit = Some(name.clone());
                if current_effective.as_deref() != Some(name.as_str()) {
                    provision_instance = Some(name);
                }
            }
        }
        let desired_effective = desired_explicit.clone().unwrap_or_else(|| {
            effective_instance_name(&empty_object(), declared_instance.as_deref(), id)
        });
        let explicit_changed = old_explicit.is_some() && desired_explicit != old_explicit;
        let effective_changed = current_effective.as_deref() != Some(desired_effective.as_str());
        if (explicit_changed || effective_changed)
            && !existing
                .connection_state
                .trim()
                .eq_ignore_ascii_case("disconnected")
        {
            return Err(live_instance_change_conflict());
        }
    }
    let current = touches_configuration.then_some(&existing);
    if is_whatsapp {
        let current_name =
            effective_instance_name(&existing.configuration, declared_instance.as_deref(), id);
        if !e
            .whatsapp_resolver()
            .owns_instance_uniquely(&current_name, org, id)?
        {
            return Err(instance_name_conflict(&current_name));
        }
        if touches_configuration && send_configuration && provision_instance.is_none() {
            let prospective = desired_explicit.clone().unwrap_or_else(|| {
                effective_instance_name(&empty_object(), declared_instance.as_deref(), id)
            });
            check_instance_name(e, org, &prospective, Some((org, id)))?;
        }
    }
    let prepared = match current {
        Some(current) => match kind_manifest(e, &current.kind).await? {
            Some(manifest) => {
                let secrets = match d.secrets.clone() {
                    None => None,
                    Some(new) => Some(merge_secrets(e, new, current.encrypted_secrets.as_deref())?),
                };
                let configuration = if send_configuration {
                    d.config_json.as_ref()
                } else {
                    None
                };
                let mut prepared = prepare(e, &manifest, configuration, secrets)?;
                if changing_target {
                    prepared.configuration = None;
                } else if is_whatsapp && send_configuration {
                    apply_department(&mut prepared.configuration, department);
                    match prepared.configuration.as_mut() {
                        Some(configuration) => {
                            set_explicit_instance(configuration, desired_explicit.as_deref())
                        }
                        None => {
                            let mut configuration = empty_object();
                            set_explicit_instance(&mut configuration, desired_explicit.as_deref());
                            prepared.configuration = Some(configuration);
                        }
                    }
                }
                Some(prepared)
            }
            None if is_whatsapp && !sent_secrets(&d.secrets) => {
                if changing_target {
                    Some(Prepared {
                        configuration: None,
                        secrets: None,
                    })
                } else {
                    Some(Prepared {
                        configuration: Some(whatsapp_configuration_for(
                            desired_explicit.as_deref(),
                            department,
                        )),
                        secrets: None,
                    })
                }
            }
            None => return Err(without_manifest()),
        },
        None => None,
    };
    let mut name_guard = None;
    let mut state_guard = None;
    let mut require_disconnect = false;
    if is_whatsapp {
        if provision_instance.is_some() {
            let pre_guard = whatsapp_mutation_lock(e).lock_owned().await;
            let fresh = current_integration(&e.store, org, scope, id)?;
            whatsapp_update_guards(
                e,
                WhatsappUpdateCheck {
                    org,
                    id,
                    existing: &fresh,
                    desired_explicit: desired_explicit.as_deref(),
                    send_configuration,
                    check_prospective: false,
                    version,
                    initial_effective: current_effective.as_deref(),
                },
            )?;
            if let Some(target) = requested.as_ref() {
                validate_change_target(e, org, id, target, department, version)?;
            }
            drop(pre_guard);
        }
        if let Some(instance) = provision_instance.as_deref() {
            name_guard = Some(instance_name_lock(e).lock_owned().await);
            check_instance_name(e, org, instance, Some((org, id)))?;
            if let Some(target) = requested.as_ref() {
                validate_change_target(e, org, id, target, department, version)?;
            }
            provision_whatsapp(e, instance).await?;
        }
        state_guard = Some(whatsapp_mutation_lock(e).lock_owned().await);
        let fresh = current_integration(&e.store, org, scope, id)?;
        require_disconnect = whatsapp_update_guards(
            e,
            WhatsappUpdateCheck {
                org,
                id,
                existing: &fresh,
                desired_explicit: desired_explicit.as_deref(),
                send_configuration,
                check_prospective: true,
                version,
                initial_effective: current_effective.as_deref(),
            },
        )?;
    }
    let (configuration, secrets) = match prepared {
        None => (None, None),
        Some(prepared) => (prepared.configuration, prepared.secrets),
    };
    let v = match (scope, requested.as_ref()) {
        (IntegrationScope::Org, Some(target)) => {
            let actor_id = ident.actor_id();
            let target_agent = match target {
                IntegrationOwner::Agent(agent) => Some(*agent),
                IntegrationOwner::Member(_) | IntegrationOwner::None => None,
            };
            let changed = e.store.change_integration_agent(
                org,
                id,
                IntegrationAgentChange {
                    target: target_agent,
                    owner_target: Some(target.clone()),
                    department,
                    expected_version: version,
                    require_disconnected: require_disconnect,
                    status: status.as_deref(),
                    configuration: change_overlay.as_ref(),
                    secrets: secrets.as_ref().map(|blob| blob.as_deref()),
                    actor_kind: super::audit::actor_kind(ident),
                    actor_id: &actor_id,
                },
            );
            match changed {
                Ok(v) => v,
                Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
                    return Err(unprocessable(field, reason));
                }
                Err(StoreError::Domain(DomainError::Conflict { .. })) if require_disconnect => {
                    return Err(live_instance_change_conflict());
                }
                Err(error) => return Err(error.into()),
            }
        }
        _ => {
            let change = IntegrationChange {
                version,
                status: status.as_deref(),
                state: None,
                configuration: configuration.as_ref(),
                secrets: secrets.as_ref().map(|blob| blob.as_deref()),
            };
            let updated = if require_disconnect {
                match scope {
                    IntegrationScope::Agent(agent_id) => e
                        .store
                        .update_integration_requiring_disconnect(org, agent_id, id, change),
                    IntegrationScope::Org => e
                        .store
                        .update_org_integration_requiring_disconnect(org, id, change),
                }
            } else {
                match scope {
                    IntegrationScope::Agent(agent_id) => {
                        e.store.update_integration(org, agent_id, id, change)
                    }
                    IntegrationScope::Org => e.store.update_org_integration(org, id, change),
                }
            };
            match updated {
                Ok(v) => v,
                Err(StoreError::Domain(DomainError::Conflict { .. })) if require_disconnect => {
                    return Err(live_instance_change_conflict());
                }
                Err(error) => return Err(error.into()),
            }
        }
    };
    drop(state_guard);
    drop(name_guard);
    e.wake_evolution_socket();
    if !changing_target {
        super::audit::register(e, ident, Some(org), "update", "integration", id.to_string())?;
    }
    Ok(Json(value(v, e.encryption_key.as_deref())))
}

#[utoipa::path(operation_id = "integrations_update", patch,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=IntegrationData,responses((status=200,description="Integration changed",body=IntegrationJson),(status=412,description="Conflict",body=crate::error::ErrorResponse)))]
pub async fn update(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
    h: HeaderMap,
    body: Result<Json<IntegrationData>, JsonRejection>,
) -> Result<Json<IntegrationJson>, ApiError> {
    let (org, agent_id) = ids(&c.org_id, &c.agent_id, &ident)?;
    reject_reserved_agent(&e.store, org, agent_id)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    update_integration(
        &e,
        &ident,
        org,
        IntegrationScope::Agent(agent_id),
        id,
        h,
        body,
    )
    .await
}

#[utoipa::path(operation_id = "org_integrations_update", patch,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path),("If-Match"=String,Header)),security(("bearer"=[])),request_body=IntegrationData,responses((status=200,description="Integration changed; `agent_id` is `null` when the channel has no assistant. Changing `agent_id` or `owner_actor_id` re-points the non-closed conversations and open Cases of the integration in the same transaction",body=IntegrationJson),(status=403,description="Changing the owner or the assistant of a channel owned by a member, or changing the owner to a member, requires the manager authority",body=crate::error::ErrorResponse),(status=404,description="Integration not found in the org",body=crate::error::ErrorResponse),(status=409,description="The member owner was offboarded, or a live effective instance name change requires disconnecting first",body=crate::error::ErrorResponse),(status=412,description="Conflict",body=crate::error::ErrorResponse),(status=422,description="Invalid configuration, `evolution_instance_name` (live effective change, or sent together with an owner or assistant change), department (`department_required`), `agent_id` or `owner_actor_id` (format, type or ambiguous combination with `agent_id`) or a department on a member-owned channel",body=crate::error::ErrorResponse)))]
pub async fn org_update(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgItemPath>,
    h: HeaderMap,
    body: Result<Json<IntegrationData>, JsonRejection>,
) -> Result<Json<IntegrationJson>, ApiError> {
    let org = org_id(&c.org_id, &ident)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    update_integration(&e, &ident, org, IntegrationScope::Org, id, h, body).await
}

async fn remove_evolution(
    e: &ServerState,
    org: OrgId,
    id: IntegrationId,
    integration: &AdminIntegration,
) -> Option<&'static str> {
    let mut evolution_outcome: Option<&str> = None;
    if whatsapp_kind(&integration.kind) {
        let declared = e.evolution_channel_for_integration(org, id).cloned();
        let instance = effective_instance_name(
            &integration.configuration,
            declared.as_ref().map(|channel| channel.instance.as_str()),
            id,
        );
        let declared_shares = e
            .evolution_channels
            .iter()
            .any(|channel| channel.instance == instance);
        if declared_shares {
            evolution_outcome = Some("skipped_declared");
        } else {
            let resolved = match e.whatsapp_resolver().by_integration_checked(org, id) {
                Ok(channel) => channel,
                Err(error) => {
                    tracing::warn!(
                        target: "poph_server::integrations",
                        instance = %instance,
                        reason = %error,
                        "could not scan WhatsApp ownership while deleting the integration"
                    );
                    return Some("failed");
                }
            };
            let client = resolved
                .filter(|channel| channel.instance == instance)
                .and_then(|channel| channel.client)
                .filter(|client| client.instance() == instance)
                .or_else(|| e.evolution_client(&instance));
            match client {
                None => evolution_outcome = Some("skipped_unconfigured"),
                Some(client) => {
                    let mut failed = false;
                    if let Err(error) = client.disconnect().await
                        && !error.instance_not_found()
                        && !super::whatsapp::already_disconnected(&error)
                    {
                        tracing::warn!(
                            target: "poph_server::integrations",
                            instance = %instance,
                            reason = %error,
                            "could not disconnect the Evolution instance while deleting the integration"
                        );
                        failed = true;
                    }
                    if let Err(error) = client.delete().await
                        && !error.instance_not_found()
                    {
                        tracing::warn!(
                            target: "poph_server::integrations",
                            instance = %instance,
                            reason = %error,
                            "could not delete the Evolution instance while deleting the integration"
                        );
                        failed = true;
                    }
                    evolution_outcome = Some(if failed { "failed" } else { "cleaned" });
                }
            }
        }
    }
    evolution_outcome
}

async fn delete_integration(
    e: &ServerState,
    ident: &Identity,
    org: OrgId,
    scope: IntegrationScope,
    id: IntegrationId,
) -> Result<Json<Value>, ApiError> {
    let first = current_integration(&e.store, org, scope, id)?;
    require_manager_for_member_owned(e, ident, &first)?;
    let whatsapp = whatsapp_kind(&first.kind);
    let _guard = if whatsapp {
        Some(whatsapp_mutation_lock(e).lock_owned().await)
    } else {
        None
    };
    let integration = if whatsapp {
        current_integration(&e.store, org, scope, id)?
    } else {
        first
    };
    if whatsapp {
        let declared = e
            .evolution_channel_for_integration(org, id)
            .map(|channel| channel.instance.as_str());
        let instance = effective_instance_name(&integration.configuration, declared, id);
        let declared_shares = e
            .evolution_channels
            .iter()
            .any(|channel| channel.instance == instance);
        let owners = e.whatsapp_resolver().instance_owners(&instance)?;
        let unique = owners.len() == 1 && owners[0].org == org && owners[0].integration == id;
        if !declared_shares && !unique {
            return Err(instance_name_conflict(&instance));
        }
    }
    let evolution_outcome = remove_evolution(e, org, id, &integration).await;
    match scope {
        IntegrationScope::Agent(agent_id) => e.store.delete_integration(org, agent_id, id)?,
        IntegrationScope::Org => e.store.delete_org_integration(org, id)?,
    }
    super::audit::register(e, ident, Some(org), "delete", "integration", id.to_string())?;
    e.wake_evolution_socket();
    let mut response = json!({"deleted":true});
    if let Some(outcome) = evolution_outcome {
        response["details"] = json!({ "evolution": outcome });
    }
    Ok(Json(response))
}

#[utoipa::path(operation_id = "integrations_delete", delete,path="/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("agent_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Integration deleted",body=Value)))]
pub async fn delete(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<ItemPath>,
) -> Result<Json<Value>, ApiError> {
    let (org, agent_id) = ids(&c.org_id, &c.agent_id, &ident)?;
    reject_reserved_agent(&e.store, org, agent_id)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    delete_integration(&e, &ident, org, IntegrationScope::Agent(agent_id), id).await
}

#[utoipa::path(operation_id = "org_integrations_delete", delete,path="/admin/v1/orgs/{org_id}/integrations/{integration_id}",tag="integrations",params(("org_id"=String,Path),("integration_id"=String,Path)),security(("bearer"=[])),responses((status=200,description="Integration deleted",body=Value),(status=403,description="Deleting a channel owned by a member requires the manager authority",body=crate::error::ErrorResponse),(status=404,description="Integration not found in the org",body=crate::error::ErrorResponse)))]
pub async fn org_delete(
    State(e): State<ServerState>,
    ident: Identity,
    Path(c): Path<OrgItemPath>,
) -> Result<Json<Value>, ApiError> {
    let org = org_id(&c.org_id, &ident)?;
    let id = parse_path_id::<IntegrationId>(&c.integration_id)?;
    delete_integration(&e, &ident, org, IntegrationScope::Org, id).await
}
