use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use poph_evolution::webhook::{
    AttachmentToDownload, Decision, Policy, ReactionEvent, ReceivedEntry, SECRET_HEADER,
    check_secret, interpret,
};
use poph_evolution::{
    ConfigEvolution, EventSocket, EvolutionClient, EvolutionError, SocketError, SocketOptions,
};
use poph_files::{Content, FileError};
use poph_store::{
    NewChannelAttachment, NewChannelInboxItem, NewDeviceMessage, Received, ReceivedFromDevice,
    ReceivedWithMessage, Store, TransitionOutcome, WhatsAppIntegration,
};
use poph_types::config::{EvolutionInbound, MEDIA_DEFAULT_MAX_FILE_BYTES};
use poph_types::metrics::{MediaOutcome, MediaUploadSource};
use poph_types::{
    BaseMetrics, HarnessConfig, InboundEvent, IntegrationId, OrgId, Secret, StateEvent,
    UnsupportedContent,
};
use serde_json::{Value, json};

use crate::cipher::CipherKey;
use crate::error::ApiError;
use crate::state::ServerState;

#[derive(Clone)]
pub struct EvolutionChannel {
    pub org: OrgId,
    pub instance: String,
    pub integration: IntegrationId,
    pub secret: Option<Secret>,
    pub client: Option<EvolutionClient>,
    pub attachment_limit: u64,
}

#[derive(Clone)]
pub struct EvolutionRuntime {
    url_base: String,
    key: Secret,
    metrics: Option<BaseMetrics>,
}

impl EvolutionRuntime {
    pub fn new(url_base: impl Into<String>, key: Secret) -> Result<Self, EvolutionError> {
        let url_base = url_base.into().trim().trim_end_matches('/').to_owned();
        ConfigEvolution::new(url_base.clone(), "runtime", key.clone())?;
        Ok(Self {
            url_base,
            key,
            metrics: None,
        })
    }

    pub fn with_metrics(mut self, metrics: BaseMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    pub fn client(&self, instance: &str) -> Result<EvolutionClient, EvolutionError> {
        let mut config = ConfigEvolution::new(self.url_base.clone(), instance, self.key.clone())?;
        if let Some(metrics) = &self.metrics {
            config = config.with_metrics(metrics.clone());
        }
        EvolutionClient::new(config)
    }

    pub(crate) fn event_socket(&self, options: SocketOptions) -> Result<EventSocket, SocketError> {
        EventSocket::connect(&self.url_base, self.key.clone(), options)
    }
}

impl std::fmt::Debug for EvolutionRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvolutionRuntime")
            .field("url_base", &self.url_base)
            .finish_non_exhaustive()
    }
}

pub const WHATSAPP_INSTANCE_FIELD: &str = "evolution_instance_name";
pub const WHATSAPP_INSTANCE_MAX: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct InstanceOwner {
    pub org: OrgId,
    pub integration: IntegrationId,
}

type InstanceOwners = BTreeMap<String, Vec<InstanceOwner>>;

fn add_owner(owners: &mut InstanceOwners, name: String, owner: InstanceOwner) {
    let entry = owners.entry(name).or_default();
    if !entry.contains(&owner) {
        entry.push(owner);
    }
}

fn only_owner(owners: &InstanceOwners, name: &str) -> Option<InstanceOwner> {
    let list = owners.get(name)?;
    (list.len() == 1).then_some(list[0])
}

fn unique_owner(
    owners: &InstanceOwners,
    name: &str,
    org: OrgId,
    integration: IntegrationId,
) -> bool {
    only_owner(owners, name) == Some(InstanceOwner { org, integration })
}

pub fn whatsapp_instance_name(configuration: &Value) -> Option<&str> {
    configuration
        .get(WHATSAPP_INSTANCE_FIELD)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

pub fn effective_instance_name(
    configuration: &Value,
    declared: Option<&str>,
    integration: IntegrationId,
) -> String {
    if let Some(name) = whatsapp_instance_name(configuration) {
        return name.to_owned();
    }
    if let Some(name) = declared.map(str::trim).filter(|name| !name.is_empty()) {
        return name.to_owned();
    }
    format!(
        "poph-{}",
        integration.to_string().replace('-', "").to_lowercase()
    )
}

fn is_archived(status: &str) -> bool {
    status.trim().eq_ignore_ascii_case("archived")
}

#[derive(Clone)]
pub struct WhatsAppResolver {
    store: Arc<Store>,
    declared: Vec<EvolutionChannel>,
    runtime: Option<Arc<EvolutionRuntime>>,
    cipher_key: Option<Arc<CipherKey>>,
    webhook_base_url: Option<String>,
    attachment_limit: u64,
}

impl WhatsAppResolver {
    pub fn new(
        store: Arc<Store>,
        declared: Vec<EvolutionChannel>,
        runtime: Option<Arc<EvolutionRuntime>>,
        cipher_key: Option<Arc<CipherKey>>,
        webhook_base_url: Option<String>,
    ) -> Self {
        let webhook_base_url = webhook_base_url
            .map(|value| value.trim().trim_end_matches('/').to_owned())
            .filter(|value| !value.is_empty());
        Self {
            store,
            declared,
            runtime,
            cipher_key,
            webhook_base_url,
            attachment_limit: MEDIA_DEFAULT_MAX_FILE_BYTES,
        }
    }

    pub fn with_attachment_limit(mut self, limit: u64) -> Self {
        self.attachment_limit = limit;
        self
    }

    pub fn webhook_base_url(&self) -> Option<&str> {
        self.webhook_base_url.as_deref()
    }

    fn declared_for_integration(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> Option<&EvolutionChannel> {
        self.declared
            .iter()
            .find(|channel| channel.org == org && channel.integration == integration)
    }

    fn scan(&self) -> TransitionOutcome<(InstanceOwners, Vec<WhatsAppIntegration>)> {
        let rows = self.store.list_whatsapp_integrations()?;
        let mut owners: InstanceOwners = BTreeMap::new();
        for channel in &self.declared {
            add_owner(
                &mut owners,
                channel.instance.clone(),
                InstanceOwner {
                    org: channel.org,
                    integration: channel.integration,
                },
            );
        }
        for row in &rows {
            let declared = self.declared_for_integration(row.org_id, row.id);
            let name = effective_instance_name(
                &row.config_json,
                declared.map(|channel| channel.instance.as_str()),
                row.id,
            );
            add_owner(
                &mut owners,
                name,
                InstanceOwner {
                    org: row.org_id,
                    integration: row.id,
                },
            );
        }
        Ok((owners, rows))
    }

    pub(crate) fn instance_owners(&self, name: &str) -> TransitionOutcome<Vec<InstanceOwner>> {
        let (mut owners, _) = self.scan()?;
        Ok(owners.remove(name).unwrap_or_default())
    }

    pub(crate) fn current_owner(&self, name: &str) -> TransitionOutcome<Option<InstanceOwner>> {
        let (owners, rows) = self.scan()?;
        let Some(owner) = only_owner(&owners, name) else {
            return Ok(None);
        };
        if let Some(row) = rows
            .iter()
            .find(|row| row.org_id == owner.org && row.id == owner.integration)
        {
            if is_archived(&row.status) {
                return Ok(None);
            }
            let declared = self.declared_for_integration(row.org_id, row.id);
            let effective = effective_instance_name(
                &row.config_json,
                declared.map(|channel| channel.instance.as_str()),
                row.id,
            );
            if effective != name {
                return Ok(None);
            }
        }
        Ok(Some(owner))
    }

    pub(crate) fn owns_instance_uniquely(
        &self,
        name: &str,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<bool> {
        let (owners, _) = self.scan()?;
        Ok(unique_owner(&owners, name, org, integration))
    }

    fn build_channel(
        &self,
        row: &WhatsAppIntegration,
        declared: Option<&EvolutionChannel>,
    ) -> EvolutionChannel {
        let instance = effective_instance_name(
            &row.config_json,
            declared.map(|channel| channel.instance.as_str()),
            row.id,
        );
        let secret = declared
            .and_then(|channel| channel.secret.clone())
            .or_else(|| {
                self.cipher_key
                    .as_ref()
                    .map(|key| key.webhook_secret(row.org_id, row.id))
            });
        let client = match declared {
            Some(channel) if channel.instance == instance && channel.client.is_some() => {
                channel.client.clone()
            }
            _ => self
                .runtime
                .as_ref()
                .and_then(|runtime| runtime.client(&instance).ok()),
        };
        EvolutionChannel {
            org: row.org_id,
            instance,
            integration: row.id,
            secret,
            client,
            attachment_limit: declared
                .map_or(self.attachment_limit, |channel| channel.attachment_limit),
        }
    }

    pub fn by_instance(&self, org: &str, name: &str) -> Option<EvolutionChannel> {
        let org_id: OrgId = org.parse().ok()?;
        let (owners, rows) = match self.scan() {
            Ok(scan) => scan,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    reason = %error,
                    "could not scan WhatsApp ownership while resolving an inbound webhook"
                );
                return None;
            }
        };
        let owner = only_owner(&owners, name)?;
        if let Some(channel) = self
            .declared
            .iter()
            .find(|channel| channel.org == org_id && channel.instance == name)
        {
            if owner
                != (InstanceOwner {
                    org: org_id,
                    integration: channel.integration,
                })
            {
                return None;
            }
            if let Some(row) = rows
                .iter()
                .find(|row| row.org_id == org_id && row.id == channel.integration)
            {
                if is_archived(&row.status) {
                    return None;
                }
                let effective = effective_instance_name(
                    &row.config_json,
                    Some(channel.instance.as_str()),
                    row.id,
                );
                if effective != name || effective != channel.instance {
                    return None;
                }
            }
            return Some(channel.clone());
        }
        if owner.org != org_id {
            return None;
        }
        for row in &rows {
            if row.org_id != org_id || is_archived(&row.status) {
                continue;
            }
            let declared = self.declared_for_integration(row.org_id, row.id);
            let effective = effective_instance_name(
                &row.config_json,
                declared.map(|channel| channel.instance.as_str()),
                row.id,
            );
            if effective == name && row.id == owner.integration {
                return Some(self.build_channel(row, declared));
            }
        }
        None
    }

    pub fn by_integration(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> Option<EvolutionChannel> {
        match self.by_integration_checked(org, integration) {
            Ok(channel) => channel,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    reason = %error,
                    "could not scan WhatsApp ownership while resolving an integration"
                );
                None
            }
        }
    }

    pub(crate) fn by_integration_checked(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> TransitionOutcome<Option<EvolutionChannel>> {
        let (owners, rows) = self.scan()?;
        for row in &rows {
            if row.org_id == org && row.id == integration {
                if is_archived(&row.status) {
                    return Ok(None);
                }
                let declared = self.declared_for_integration(org, integration);
                let effective = effective_instance_name(
                    &row.config_json,
                    declared.map(|channel| channel.instance.as_str()),
                    row.id,
                );
                if !unique_owner(&owners, &effective, org, integration) {
                    return Ok(None);
                }
                return Ok(Some(self.build_channel(row, declared)));
            }
        }
        Ok(self
            .declared_for_integration(org, integration)
            .filter(|channel| unique_owner(&owners, &channel.instance, org, integration))
            .cloned())
    }

    pub fn all(&self) -> Vec<EvolutionChannel> {
        let (owners, rows) = match self.scan() {
            Ok(scan) => scan,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    reason = %error,
                    "could not scan WhatsApp ownership while listing channels"
                );
                return Vec::new();
            }
        };
        let mut channels = Vec::new();
        let mut emitted: Vec<(OrgId, IntegrationId)> = Vec::new();
        for declared in &self.declared {
            if emitted.contains(&(declared.org, declared.integration)) {
                continue;
            }
            match rows
                .iter()
                .find(|row| row.org_id == declared.org && row.id == declared.integration)
            {
                Some(row) if is_archived(&row.status) => {}
                Some(row) => channels.push(self.build_channel(row, Some(declared))),
                None => channels.push(declared.clone()),
            }
            emitted.push((declared.org, declared.integration));
        }
        for row in &rows {
            if is_archived(&row.status) || emitted.contains(&(row.org_id, row.id)) {
                continue;
            }
            channels.push(self.build_channel(row, None));
            emitted.push((row.org_id, row.id));
        }
        channels.retain(|channel| {
            unique_owner(&owners, &channel.instance, channel.org, channel.integration)
        });
        channels
    }
}

pub enum Registration {
    Registered,
    NotConfigured,
}

#[derive(Debug, Default)]
pub struct ReconcileSummary {
    pub registered: usize,
    pub not_configured: usize,
    pub failed: usize,
}

#[derive(Debug, Default)]
pub struct InboundReconcileSummary {
    pub registered: usize,
    pub disabled: usize,
    pub not_configured: usize,
    pub failed: usize,
}

static WEBHOOK_IGNORED_WARNING: std::sync::Once = std::sync::Once::new();

fn warn_webhook_ignored(resolver: &WhatsAppResolver, mode: EvolutionInbound) {
    if mode == EvolutionInbound::Websocket && resolver.webhook_base_url().is_some() {
        WEBHOOK_IGNORED_WARNING.call_once(|| {
            tracing::warn!(
                target: "poph_server::evolution",
                "webhook_base_url is configured while inbound mode is websocket: the address is ignored"
            );
        });
    }
}

pub async fn register_webhook(
    resolver: &WhatsAppResolver,
    channel: &EvolutionChannel,
) -> Result<Registration, EvolutionError> {
    let (Some(client), Some(base), Some(secret)) = (
        channel.client.as_ref(),
        resolver.webhook_base_url(),
        channel.secret.as_ref(),
    ) else {
        return Ok(Registration::NotConfigured);
    };
    let base = base.trim_end_matches('/');
    let url = format!(
        "{base}/webhook/evolution/{}/{}",
        channel.org, channel.instance
    );
    client
        .set_webhook(
            &url,
            &["MESSAGES_UPSERT", "CONNECTION_UPDATE", "QRCODE_UPDATED"],
            &[(SECRET_HEADER.to_owned(), secret.expose().clone())],
        )
        .await?;
    Ok(Registration::Registered)
}

pub async fn reconcile_webhooks(resolver: &WhatsAppResolver) -> ReconcileSummary {
    let mut summary = ReconcileSummary::default();
    for channel in resolver.all() {
        match register_webhook(resolver, &channel).await {
            Ok(Registration::Registered) => summary.registered += 1,
            Ok(Registration::NotConfigured) => summary.not_configured += 1,
            Err(error) => {
                summary.failed += 1;
                tracing::warn!(
                    target: "poph_server::evolution",
                    org = %channel.org,
                    instance = %channel.instance,
                    reason = %error,
                    "webhook registration failed"
                );
            }
        }
        if let Some(client) = channel.client.as_ref()
            && let Ok(raw) = client.connection_state().await
            && raw.trim() == "open"
        {
            sync_owner_phone(resolver, &channel).await;
        }
    }
    summary
}

pub async fn reconcile_inbound(
    state: &ServerState,
    mode: EvolutionInbound,
) -> InboundReconcileSummary {
    let resolver = state.whatsapp_resolver();
    match mode {
        EvolutionInbound::Webhook => {
            let summary = reconcile_webhooks(&resolver).await;
            InboundReconcileSummary {
                registered: summary.registered,
                disabled: 0,
                not_configured: summary.not_configured,
                failed: summary.failed,
            }
        }
        EvolutionInbound::Websocket => {
            warn_webhook_ignored(&resolver, mode);
            let cluster = state.cluster();
            let mut summary = InboundReconcileSummary::default();
            for channel in resolver.all() {
                if !cluster.owns_org(&channel.org.to_string()) {
                    continue;
                }
                let Some(client) = channel.client.as_ref() else {
                    continue;
                };
                match client.disable_webhook().await {
                    Ok(_) => {
                        summary.disabled += 1;
                        tracing::info!(
                            target: "poph_server::evolution",
                            org = %channel.org,
                            instance = %channel.instance,
                            "webhook disabled for websocket inbound"
                        );
                    }
                    Err(error) => {
                        summary.failed += 1;
                        tracing::warn!(
                            target: "poph_server::evolution",
                            org = %channel.org,
                            instance = %channel.instance,
                            reason = %error,
                            "webhook disable failed in websocket inbound"
                        );
                    }
                }
                if let Ok(raw) = client.connection_state().await
                    && raw.trim() == "open"
                {
                    sync_owner_phone(&resolver, &channel).await;
                }
            }
            summary
        }
    }
}

pub async fn register_inbound(
    state: &ServerState,
    resolver: &WhatsAppResolver,
    channel: &EvolutionChannel,
) -> Result<Registration, EvolutionError> {
    match state.evolution_inbound() {
        EvolutionInbound::Webhook => register_webhook(resolver, channel).await,
        EvolutionInbound::Websocket => {
            warn_webhook_ignored(resolver, EvolutionInbound::Websocket);
            let Some(client) = channel.client.as_ref() else {
                return Ok(Registration::NotConfigured);
            };
            client.disable_webhook().await?;
            state.refresh_evolution_socket().await;
            Ok(Registration::Registered)
        }
    }
}

pub async fn sync_owner_phone(resolver: &WhatsAppResolver, channel: &EvolutionChannel) -> bool {
    let Some(client) = channel.client.as_ref() else {
        return false;
    };
    let Some(phone) = client.owner_phone().await else {
        return false;
    };
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return false;
    }
    let declared = resolver
        .declared_for_integration(channel.org, channel.integration)
        .map(|declared| declared.instance.clone());
    match resolver.store.set_integration_phone_for_instance(
        channel.org,
        channel.integration,
        declared.as_deref(),
        &channel.instance,
        &digits,
    ) {
        Ok(true) => {
            tracing::info!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                "WhatsApp connected number stored in the integration"
            );
            true
        }
        Ok(false) => false,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                reason = %error,
                "could not store the WhatsApp connected number"
            );
            false
        }
    }
}

impl std::fmt::Debug for EvolutionChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CanalEvolution")
            .field("org", &self.org)
            .field("instance", &self.instance)
            .field("integration", &self.integration)
            .field("secret", &self.secret.is_some())
            .field("client", &self.client.is_some())
            .finish()
    }
}

pub fn channels_from_config(
    config: &HarnessConfig,
    evolution_key: Option<Secret>,
    read_env: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<EvolutionChannel>, String> {
    let Some(evolution) = config.evolution.as_ref() else {
        return Ok(Vec::new());
    };
    let mut channels = Vec::with_capacity(evolution.instances.len());
    for instance in &evolution.instances {
        let org: OrgId = instance
            .org_id
            .trim()
            .parse()
            .map_err(|_| format!("invalid org in instance `{}`", instance.instance))?;
        let integration: IntegrationId = instance
            .integration_id
            .trim()
            .parse()
            .map_err(|_| format!("invalid integration in instance `{}`", instance.instance))?;
        let name = instance.instance.trim().to_owned();

        let secret = read_env(&instance.secret_env)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(Secret::new);
        if secret.is_none() {
            tracing::warn!(
                target: "poph_server::evolution",
                instance = %name,
                variable = %instance.secret_env,
                "webhook secret variable not defined: the instance answers 401 until it exists"
            );
        }

        let client = match evolution_key.clone() {
            None => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    instance = %name,
                    "EVOLUTION_API_KEY missing: the instance receives text, but does not download media"
                );
                None
            }
            Some(key) => ConfigEvolution::new(evolution.url_base.clone(), name.clone(), key)
                .map(|client_config| client_config.with_attachment_cap(config.media.max_file_bytes))
                .and_then(EvolutionClient::new)
                .map_err(|error| {
                    tracing::warn!(
                        target: "poph_server::evolution",
                        instance = %name,
                        reason = %config_error_category(&error),
                        "Evolution client not built: the instance does not download media"
                    );
                })
                .ok(),
        };

        channels.push(EvolutionChannel {
            org,
            instance: name,
            integration,
            secret,
            client,
            attachment_limit: config.media.max_file_bytes,
        });
    }
    Ok(channels)
}

fn config_error_category(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::InvalidConfiguration(_) => "configuration",
        _ => "internal client error",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSource {
    Webhook,
    Websocket,
    Catchup,
}

impl EventSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            EventSource::Webhook => "webhook",
            EventSource::Websocket => "websocket",
            EventSource::Catchup => "catchup",
        }
    }
}

pub async fn receive(
    State(state): State<ServerState>,
    Path((org_id, instance)): Path<(String, String)>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Value>, ApiError> {
    let mut channel = state
        .whatsapp_resolver()
        .by_instance(&org_id, &instance)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "WhatsApp instance not configured in this server",
            )
        })?;
    channel.attachment_limit = state.media_limit();

    let received = headers
        .get(SECRET_HEADER)
        .and_then(|value| value.to_str().ok());
    let authorized = channel
        .secret
        .as_ref()
        .is_some_and(|secret| check_secret(secret, received).is_ok());
    if !authorized {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "webhook_not_authorized",
            "webhook refused: missing or invalid secret",
        ));
    }

    let body =
        body.map_err(|_| ApiError::invalid("invalid webhook body or larger than the 1 MB limit"))?;
    let value: Value =
        serde_json::from_slice(&body).map_err(|_| ApiError::invalid("webhook body is not JSON"))?;
    if !value.is_object() {
        return Err(ApiError::invalid("webhook body must be a JSON object"));
    }

    Ok(Json(
        process_event(&state, channel, &value, EventSource::Webhook).await?,
    ))
}

pub(crate) async fn process_event(
    state: &ServerState,
    channel: EvolutionChannel,
    value: &Value,
    source: EventSource,
) -> Result<Value, ApiError> {
    let policy = Policy {
        accept_from_me: matrix_module_enabled(state, &channel)?,
    };
    let event_instance = value
        .get("instance")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_owned);
    let decision = interpret(channel.integration, value, &policy);
    match decision {
        Decision::Ignored(_) => Ok(json!({"received": true, "effect": "none"})),
        Decision::State(event) => {
            let (response, accepted) =
                receive_state(state, &channel, &event, event_instance.as_deref())?;
            if accepted && state_label(&event) == Some("connected") {
                sync_owner_phone(&state.whatsapp_resolver(), &channel).await;
                crate::reaction_sync::on_connected(state);
            }
            Ok(response.0)
        }
        Decision::Inbound(inbound) => {
            Ok(receive_inbound(state, &channel, inbound, source).await?.0)
        }
        Decision::Reaction(reaction) => Ok(receive_reaction(state, &channel, reaction)?.0),
    }
}

fn receive_reaction(
    state: &ServerState,
    channel: &EvolutionChannel,
    reaction: ReactionEvent,
) -> Result<Json<Value>, ApiError> {
    webhook_integration(state, channel)?;
    let input = crate::reaction_sync::webhook_input(&reaction);
    let prepared = input.prepare();
    state
        .store
        .reactions()
        .apply(channel.org, prepared.fresh(&reaction.chat))
        .map_err(|error| store_failure("reaction", &error))?;
    Ok(Json(json!({"received": true, "effect": "reaction"})))
}

fn receive_state(
    state: &ServerState,
    channel: &EvolutionChannel,
    event: &StateEvent,
    event_instance: Option<&str>,
) -> Result<(Json<Value>, bool), ApiError> {
    let Some(text) = state_label(event) else {
        return Ok((Json(json!({"received": true, "effect": "none"})), false));
    };
    if event_instance != Some(channel.instance.as_str()) {
        return Ok((
            Json(json!({"received": true, "effect": "integration_missing"})),
            false,
        ));
    }
    let declared = state
        .evolution_channel_for_integration(channel.org, channel.integration)
        .map(|declared| declared.instance.clone());
    let updated = state
        .store
        .set_integration_connection_state_for_instance(
            channel.org,
            channel.integration,
            declared.as_deref(),
            &channel.instance,
            text,
        )
        .map_err(|error| store_failure("integration state", &error))?;
    if !updated {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            "state received for an integration that does not exist in this org; nothing was created"
        );
        return Ok((
            Json(json!({"received": true, "effect": "integration_missing"})),
            false,
        ));
    }
    tracing::info!(
        target: "poph_server::evolution",
        org = %channel.org,
        instance = %channel.instance,
        state = text,
        "WhatsApp connection state updated"
    );
    Ok((Json(json!({"received": true, "effect": "state"})), true))
}

fn state_label(event: &StateEvent) -> Option<&'static str> {
    match event {
        StateEvent::Connected { .. } => Some("connected"),
        StateEvent::Disconnected { .. } => Some("disconnected"),
        StateEvent::Qr { .. } => Some("awaiting_scan"),
        StateEvent::Error { .. } => None,
    }
}

async fn receive_inbound(
    state: &ServerState,
    channel: &EvolutionChannel,
    inbound: ReceivedEntry,
    source: EventSource,
) -> Result<Json<Value>, ApiError> {
    if typed_on_device(&inbound.event) {
        return receive_from_device(state, channel, inbound, source);
    }

    let already_received = state
        .store
        .inbox()
        .delivery_received(channel.integration, &inbound.event.external_id)
        .map_err(|error| store_failure("input query", &error))?;
    if let Some(received) = already_received {
        tracing::info!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            source = source.as_str(),
            status = "duplicate",
            attachment_count = received_attachment_count(&received),
            "WhatsApp message recorded"
        );
        return Ok(Json(inbound_response(&received)));
    }

    webhook_integration(state, channel)?;

    let (attachments, text) =
        download_attachments(state, channel, &inbound.attachments, &inbound.event.text).await?;
    let mut event = inbound.event;
    event.text = text;
    let peer_for_avatar = event.peer.clone();
    let event_json = serde_json::to_string(&event).map_err(|_| ApiError::internal())?;
    let customer_name = event
        .metadata
        .get("push_name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let new = NewChannelInboxItem {
        integration_id: channel.integration,
        channel: "whatsapp".to_owned(),
        external_id: event.external_id,
        peer: event.peer,
        event_json,
        text: event.text,
        attachments,
        customer_name,
    };
    let received = state
        .store
        .inbox()
        .receive_from_channel(channel.org, new)
        .map_err(|error| store_failure("mensagem", &error))?;
    let _ = state.avatar_sync.request(
        channel.org,
        channel.integration,
        poph_store::AvatarKind::Contact,
        peer_for_avatar,
    );

    tracing::info!(
        target: "poph_server::evolution",
        instance = %channel.instance,
        source = source.as_str(),
        status = if matches!(received.situation, Received::New) { "new" } else { "duplicate" },
        attachment_count = received_attachment_count(&received),
        "WhatsApp message recorded"
    );
    Ok(Json(inbound_response(&received)))
}

fn matrix_module_enabled(
    state: &ServerState,
    channel: &EvolutionChannel,
) -> Result<bool, ApiError> {
    state
        .store
        .matrix()
        .state(channel.org)
        .map(|state| state.linked)
        .map_err(|error| store_failure("Matrix module state", &error))
}

fn typed_on_device(event: &InboundEvent) -> bool {
    event
        .metadata
        .get("from_me")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn webhook_integration(
    state: &ServerState,
    channel: &EvolutionChannel,
) -> Result<poph_store::ChannelIntegration, ApiError> {
    state
        .store
        .channel_integration(channel.org, channel.integration)
        .map_err(|error| store_failure("integration", &error))?
        .filter(|integration| {
            integration.kind.trim().eq_ignore_ascii_case("whatsapp")
                && integration.status != "archived"
        })
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "not_found",
                "WhatsApp integration not found in this org",
            )
        })
}

fn receive_from_device(
    state: &ServerState,
    channel: &EvolutionChannel,
    inbound: ReceivedEntry,
    source: EventSource,
) -> Result<Json<Value>, ApiError> {
    let event = inbound.event;
    let peer_for_avatar = event.peer.clone();

    let is_echo = state
        .store
        .outbox()
        .sent_with_external_id(channel.org, &event.external_id)
        .map_err(|error| store_failure("outbox query", &error))?;
    if is_echo {
        tracing::debug!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            "echo of our own sending discarded"
        );
        return Ok(Json(json!({"received": true, "effect": "echo"})));
    }

    webhook_integration(state, channel)?;

    if !inbound.attachments.is_empty() {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            "device message with media: only the text is written in this version"
        );
    }

    let received = state
        .store
        .inbox()
        .receive_from_device(
            channel.org,
            NewDeviceMessage {
                integration_id: channel.integration,
                channel: "whatsapp".to_owned(),
                peer: event.peer,
                external_id: event.external_id,
                text: event.text,
            },
        )
        .map_err(|error| store_failure("device message", &error))?;
    if received.echo {
        return Ok(Json(json!({"received": true, "effect": "echo"})));
    }
    let _ = state.avatar_sync.request(
        channel.org,
        channel.integration,
        poph_store::AvatarKind::Contact,
        peer_for_avatar,
    );
    let _ = state.avatar_sync.request(
        channel.org,
        channel.integration,
        poph_store::AvatarKind::Account,
        "",
    );

    tracing::info!(
        target: "poph_server::evolution",
        instance = %channel.instance,
        source = source.as_str(),
        status = if matches!(received.situation, Received::New) { "new" } else { "duplicate" },
        paused = received.just_transferred,
        "message typed on the device recorded"
    );
    Ok(Json(device_response(&received)))
}

fn device_response(received: &ReceivedFromDevice) -> Value {
    json!({
        "received": true,
        "effect": "device",
        "situation": if matches!(received.situation, Received::New) { "new" } else { "duplicate" },
        "conversation_id": received.conversation.to_string(),
        "message_id": received.message.id.to_string(),
    })
}

fn received_attachment_count(received: &ReceivedWithMessage) -> usize {
    serde_json::from_str::<Vec<String>>(&received.message.attachments_json)
        .map(|ids| ids.len())
        .unwrap_or(0)
}

fn inbound_response(received: &ReceivedWithMessage) -> Value {
    json!({
        "received": true,
        "situation": if matches!(received.situation, Received::New) { "new" } else { "duplicate" },
        "entry_id": received.item.id.to_string(),
        "message_id": received.message.id.to_string(),
    })
}

async fn download_attachments(
    state: &ServerState,
    channel: &EvolutionChannel,
    pending: &[AttachmentToDownload],
    caption: &str,
) -> Result<(Vec<NewChannelAttachment>, String), ApiError> {
    let limit = channel.attachment_limit;
    let mut config = (*state.files).clone();
    config.byte_limit = state.media_limit();
    let mut attachments = Vec::new();
    let mut history = Vec::new();
    for attachment in pending {
        let Some(client) = channel.client.as_ref() else {
            tracing::warn!(
                target: "poph_server::evolution",
                org = %channel.org,
                outcome = "no_client",
                "WhatsApp media not downloaded; the message continues with a history text"
            );
            history.push(UnsupportedContent::FileUnavailable);
            continue;
        };
        if attachment
            .declared_size
            .is_some_and(|declared| declared > limit)
        {
            tracing::warn!(
                target: "poph_server::evolution",
                org = %channel.org,
                declared_bytes = attachment.declared_size.unwrap_or_default(),
                limit_bytes = limit,
                outcome = "above_limit",
                "WhatsApp media above the limit; it was not downloaded"
            );
            history.push(UnsupportedContent::FileTooLarge);
            continue;
        }
        let downloaded = match client
            .download_attachment(&attachment.message_id, &attachment.data, limit)
            .await
        {
            Ok(downloaded) => downloaded,
            Err(error) => {
                let kind = match &error {
                    EvolutionError::AttachmentTooLarge { .. } => UnsupportedContent::FileTooLarge,
                    _ => UnsupportedContent::FileUnavailable,
                };
                tracing::warn!(
                    target: "poph_server::evolution",
                    org = %channel.org,
                    outcome = download_error_category(&error),
                    "WhatsApp media not downloaded; the message continues with a history text"
                );
                history.push(kind);
                continue;
            }
        };

        let name = attachment.name.clone();
        let org = channel.org;
        let worker_config = config.clone();
        let (stored, bytes) = tokio::task::spawn_blocking(move || {
            let result = poph_files::receive(&worker_config, org, &name, &downloaded.bytes);
            (result, downloaded.bytes)
        })
        .await
        .map_err(|_| ApiError::internal())?;

        let file = match stored {
            Ok(file) => file,
            Err(FileError::WriteOutcome(detail)) => {
                tracing::error!(
                    target: "poph_server::evolution",
                    org = %org,
                    reason = %detail,
                    outcome = "blob_write",
                    "media blob not written"
                );
                return Err(unavailable());
            }
            Err(error) => {
                let kind = match &error {
                    FileError::Large { .. } => UnsupportedContent::FileTooLarge,
                    FileError::UnsupportedType(_)
                    | FileError::MisleadingExtension { .. }
                    | FileError::Empty => UnsupportedContent::File,
                    _ => UnsupportedContent::FileUnavailable,
                };
                tracing::warn!(
                    target: "poph_server::evolution",
                    org = %org,
                    outcome = file_error_category(&error),
                    "received file refused or unreadable; the message continues with a history text"
                );
                history.push(kind);
                continue;
            }
        };

        let metadata = file.metadata;
        let stored_at = match state
            .media()
            .put(org, &metadata.sha256, &metadata.mime_real, &bytes)
            .await
        {
            Ok(()) => {
                state
                    .metrics
                    .media
                    .upload(MediaUploadSource::Inbound, MediaOutcome::Ok);
                Some(state.store.now())
            }
            Err(error) => {
                state
                    .metrics
                    .media
                    .upload(MediaUploadSource::Inbound, MediaOutcome::Error);
                tracing::warn!(
                    target: "poph_server::evolution",
                    org = %org,
                    size_bytes = metadata.size_bytes,
                    mime = %metadata.mime_real,
                    outcome = media_error_category(&error),
                    "media store upload failed; the attachment is kept for reconciliation"
                );
                None
            }
        };
        let blob_path = metadata
            .blob_path
            .strip_prefix(&config.blob_folder)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .map_err(|_| ApiError::internal())?;
        let (extracted_text, extraction_status) = match file.content {
            Content::Image { .. } => (None, "skipped"),
            Content::Text { envelopado, .. } => (Some(envelopado), "ok"),
            Content::NoText => (None, "failed"),
            Content::Skipped => (None, "skipped"),
        };
        attachments.push(NewChannelAttachment {
            name: metadata.original_name,
            mime: metadata.mime_real,
            size_bytes: metadata.size_bytes,
            sha256: metadata.sha256,
            blob_path,
            extracted_text,
            extraction_status,
            stored_at,
        });
    }
    let text = combined_text(caption, &history);
    Ok((attachments, text))
}

fn combined_text(caption: &str, history: &[UnsupportedContent]) -> String {
    let mut text = caption.trim().to_owned();
    for kind in history {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(kind.history_text());
    }
    text
}

fn download_error_category(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::AttachmentExpired(_) => "expired",
        EvolutionError::AttachmentTooLarge { .. } => "too_large",
        EvolutionError::Network(_) => "network",
        EvolutionError::Response { .. } => "response",
        EvolutionError::InvalidResponse(_) => "invalid_response",
        EvolutionError::ResponseTooLarge { .. } => "response_too_large",
        EvolutionError::InvalidConfiguration(_) => "configuration",
        EvolutionError::BlobUnreadable { .. } => "blob_unreadable",
    }
}

fn file_error_category(error: &FileError) -> &'static str {
    match error {
        FileError::Empty => "empty",
        FileError::Large { .. } => "above_limit",
        FileError::UnsupportedType(_) => "unsupported_type",
        FileError::MisleadingExtension { .. } => "misleading_extension",
        FileError::Reading(_) => "unreadable",
        FileError::Time { .. } => "timeout",
        FileError::Extractor(_) => "extractor",
        FileError::WriteOutcome(_) => "blob_write",
        FileError::Configuration(_) => "configuration",
        _ => "file_error",
    }
}

fn media_error_category(error: &poph_media::MediaError) -> &'static str {
    match error {
        poph_media::MediaError::Configuration { .. } => "configuration",
        poph_media::MediaError::MissingEnvironment { .. } => "configuration",
        poph_media::MediaError::InvalidKey => "invalid_key",
        poph_media::MediaError::NotFound => "not_found",
        poph_media::MediaError::TooLarge => "too_large",
        poph_media::MediaError::Unavailable { .. } => "unavailable",
        poph_media::MediaError::Remote { .. } => "remote",
        poph_media::MediaError::Protocol { .. } => "protocol",
    }
}

fn store_failure(operation: &'static str, error: &poph_store::StoreError) -> ApiError {
    tracing::error!(
        target: "poph_server::evolution",
        operation = operation,
        reason = %error,
        "could not write the WhatsApp input"
    );
    unavailable()
}

fn unavailable() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "unavailable",
        "could not write now; Evolution must resend the delivery",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use poph_store::{NewAgent, NewOrg, Store};
    use poph_types::AgentId;

    #[test]
    fn ownership_scan_propagates_store_failure_for_declared_owner() {
        let folder = std::env::temp_dir().join(format!(
            "poph-evolution-scan-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("test folder");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the store"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org A".to_owned(),
                slug: "org-a".to_owned(),
                config_json: String::new(),
            })
            .expect("org A")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Attendant A".to_owned(),
                    slug: "attendant-a".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent A")
            .id;
        let declared_id: IntegrationId = store
            .create_integration_with_config(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("declared integration")
            .id
            .parse()
            .expect("declared id");
        let competitor_org = store
            .orgs()
            .create(NewOrg {
                name: "Org B".to_owned(),
                slug: "org-b".to_owned(),
                config_json: String::new(),
            })
            .expect("org B")
            .id;
        let competitor_agent = store
            .agents()
            .create(
                competitor_org,
                NewAgent {
                    name: "Attendant B".to_owned(),
                    slug: "attendant-b".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent B")
            .id;
        let competitor_id: IntegrationId = store
            .create_integration_with_config(
                competitor_org,
                competitor_agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": "declared-scan"}),
                None,
            )
            .expect("stored competitor")
            .id
            .parse()
            .expect("competitor id");
        let unrelated_id: IntegrationId = store
            .create_integration_with_config(
                org,
                agent,
                "sms".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("unrelated integration")
            .id
            .parse()
            .expect("unrelated id");
        let connection = rusqlite::Connection::open(store.harness_path()).expect("database");
        connection
            .execute(
                "UPDATE integrations SET id = 'bad-unrelated', config_json = 'not-json' WHERE id = ?1",
                rusqlite::params![unrelated_id.to_string()],
            )
            .expect("corrupt unrelated row");
        assert_eq!(
            store
                .list_whatsapp_integrations()
                .expect("unrelated malformed row is filtered by kind")
                .len(),
            2
        );
        connection
            .execute(
                "UPDATE integrations SET id = 'bad-id' WHERE id = ?1",
                rusqlite::params![competitor_id.to_string()],
            )
            .expect("corrupt competitor id");
        assert!(
            store.list_whatsapp_integrations().is_err(),
            "malformed WhatsApp owner id propagates"
        );
        connection
            .execute(
                "UPDATE integrations SET id = ?1, config_json = 'not-json' WHERE id = 'bad-id'",
                rusqlite::params![competitor_id.to_string()],
            )
            .expect("corrupt competitor configuration");
        assert!(
            store.list_whatsapp_integrations().is_err(),
            "malformed WhatsApp configuration propagates"
        );
        connection
            .execute(
                "UPDATE integrations SET config_json = ?1 WHERE id = ?2",
                rusqlite::params![
                    json!({"evolution_instance_name": "declared-scan"}).to_string(),
                    competitor_id.to_string()
                ],
            )
            .expect("restore competitor configuration");
        assert_eq!(
            store
                .list_whatsapp_integrations()
                .expect("valid WhatsApp rows scan")
                .len(),
            2
        );
        connection
            .execute(
                "ALTER TABLE integrations RENAME TO integrations_unavailable",
                [],
            )
            .expect("hide integrations table");
        drop(connection);
        drop(store);
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the store again"),
        );
        let resolver = WhatsAppResolver::new(
            Arc::clone(&store),
            vec![EvolutionChannel {
                org,
                instance: "declared-scan".to_owned(),
                integration: declared_id,
                secret: None,
                client: None,
                attachment_limit: 0,
            }],
            None,
            None,
            None,
        );
        assert!(resolver.instance_owners("declared-scan").is_err());
        assert!(
            resolver
                .owns_instance_uniquely("declared-scan", org, declared_id)
                .is_err()
        );
        assert!(
            resolver
                .by_instance(&org.to_string(), "declared-scan")
                .is_none()
        );
        assert!(resolver.by_integration_checked(org, declared_id).is_err());
        assert!(resolver.by_integration(org, declared_id).is_none());
        assert!(resolver.all().is_empty());
        drop(resolver);
        drop(store);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
