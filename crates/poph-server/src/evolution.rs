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
use poph_evolution::{ConfigEvolution, EvolutionClient, EvolutionError};
use poph_files::{Content, FileError};
use poph_store::{
    ClaimOutcome, ConnectOutcome, InboundRouting, NewChannelAttachment, NewChannelInboxItem,
    NewDeviceMessage, Received, ReceivedFromDevice, ReceivedWithMessage, Store,
    WhatsAppIntegration,
};
use poph_types::config::MEDIA_DEFAULT_MAX_FILE_BYTES;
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

    fn whatsapp_rows(&self) -> Vec<WhatsAppIntegration> {
        match self.store.list_whatsapp_integrations() {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    reason = %error,
                    "could not list WhatsApp integrations from the database"
                );
                Vec::new()
            }
        }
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
        if let Some(channel) = self
            .declared
            .iter()
            .find(|channel| channel.org == org_id && channel.instance == name)
        {
            let archived = self.whatsapp_rows().iter().any(|row| {
                row.org_id == org_id && row.id == channel.integration && is_archived(&row.status)
            });
            if archived {
                return None;
            }
            return Some(channel.clone());
        }
        for row in self.whatsapp_rows() {
            if row.org_id != org_id || is_archived(&row.status) {
                continue;
            }
            let declared = self.declared_for_integration(row.org_id, row.id);
            let effective = effective_instance_name(
                &row.config_json,
                declared.map(|channel| channel.instance.as_str()),
                row.id,
            );
            if effective == name {
                return Some(self.build_channel(&row, declared));
            }
        }
        None
    }

    pub fn by_integration(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> Option<EvolutionChannel> {
        for row in self.whatsapp_rows() {
            if row.org_id == org && row.id == integration {
                if is_archived(&row.status) {
                    return None;
                }
                let declared = self.declared_for_integration(org, integration);
                return Some(self.build_channel(&row, declared));
            }
        }
        self.declared_for_integration(org, integration).cloned()
    }

    pub fn all(&self) -> Vec<EvolutionChannel> {
        let rows = self.whatsapp_rows();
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
    match resolver
        .store
        .claim_integration_phone(channel.org, channel.integration, &digits)
    {
        Ok(ClaimOutcome::Claimed { changed }) => {
            if changed {
                tracing::info!(
                    target: "poph_server::evolution",
                    org = %channel.org,
                    instance = %channel.instance,
                    "WhatsApp connected number stored in the integration"
                );
            }
            changed
        }
        Ok(ClaimOutcome::InUse { .. }) => false,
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

    let policy = Policy {
        accept_from_me: matrix_module_enabled(&state, &channel)?,
    };
    let decision = interpret(channel.integration, &value, &policy);
    match decision {
        Decision::Ignored(_) => Ok(Json(json!({"received": true, "effect": "none"}))),
        Decision::State(event) => {
            let connected = state_label(&event) == Some("connected");
            let response = if connected {
                connect_integration_state(&state, &channel).await?
            } else {
                receive_state(&state, &channel, &event)?
            };
            if connected {
                crate::reaction_sync::on_connected(&state);
            }
            Ok(response)
        }
        Decision::Inbound(inbound) => receive_inbound(&state, &channel, inbound).await,
        Decision::Reaction(reaction) => receive_reaction(&state, &channel, reaction),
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
) -> Result<Json<Value>, ApiError> {
    let Some(text) = state_label(event) else {
        return Ok(Json(json!({"received": true, "effect": "none"})));
    };
    apply_connection_state(state, channel, text)
}

pub(crate) struct GuardedConnected {
    pub outcome: ConnectOutcome,
    pub phone: Option<String>,
}

pub(crate) async fn guard_connected(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    client: Option<&EvolutionClient>,
) -> poph_store::TransitionOutcome<GuardedConnected> {
    let Some(token) = store.connection_token(org, integration)? else {
        return Err(poph_store::StoreError::Domain(
            poph_types::DomainError::NotFound {
                entity: "integration",
                id: integration.to_string(),
            },
        ));
    };
    let phone = match client {
        Some(client) => client.owner_phone().await,
        None => None,
    };
    let observed = phone
        .as_deref()
        .map(|raw| raw.chars().filter(char::is_ascii_digit).collect::<String>())
        .filter(|digits| !digits.is_empty());
    let outcome = store.connect_integration(org, integration, token, observed.as_deref())?;
    Ok(GuardedConnected { outcome, phone })
}

async fn connect_integration_state(
    state: &ServerState,
    channel: &EvolutionChannel,
) -> Result<Json<Value>, ApiError> {
    let guarded = match guard_connected(
        &state.store,
        channel.org,
        channel.integration,
        channel.client.as_ref(),
    )
    .await
    {
        Ok(guarded) => guarded,
        Err(error) if error.is_not_found() => {
            tracing::warn!(
                target: "poph_server::evolution",
                instance = %channel.instance,
                "state received for an integration that does not exist in this org; nothing was created"
            );
            return Ok(Json(
                json!({"received": true, "effect": "integration_missing"}),
            ));
        }
        Err(error) => return Err(store_failure("integration state", &error)),
    };
    match guarded.outcome {
        ConnectOutcome::Stale => {
            tracing::debug!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                "stale WhatsApp connected transition discarded"
            );
            Ok(Json(json!({"received": true, "effect": "state"})))
        }
        ConnectOutcome::Connected(None) => {
            tracing::info!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                state = "connected",
                "WhatsApp connection state updated"
            );
            Ok(Json(json!({"received": true, "effect": "state"})))
        }
        ConnectOutcome::Connected(Some(ClaimOutcome::Claimed { changed })) => {
            if changed {
                tracing::info!(
                    target: "poph_server::evolution",
                    org = %channel.org,
                    instance = %channel.instance,
                    "WhatsApp connected number stored in the integration"
                );
            }
            tracing::info!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                state = "connected",
                "WhatsApp connection state updated"
            );
            Ok(Json(json!({"received": true, "effect": "state"})))
        }
        ConnectOutcome::Connected(Some(ClaimOutcome::InUse { .. })) => {
            tracing::info!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                state = "disconnected",
                "WhatsApp connection state updated"
            );
            tracing::warn!(
                target: "poph_server::evolution",
                org = %channel.org,
                instance = %channel.instance,
                "WhatsApp number already in use; the integration stays disconnected"
            );
            Ok(Json(json!({"received": true, "effect": "state"})))
        }
    }
}

fn apply_connection_state(
    state: &ServerState,
    channel: &EvolutionChannel,
    text: &'static str,
) -> Result<Json<Value>, ApiError> {
    let updated = state
        .store
        .set_integration_connection_state(channel.org, channel.integration, text)
        .map_err(|error| store_failure("integration state", &error))?;
    if !updated {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            "state received for an integration that does not exist in this org; nothing was created"
        );
        return Ok(Json(
            json!({"received": true, "effect": "integration_missing"}),
        ));
    }
    tracing::info!(
        target: "poph_server::evolution",
        org = %channel.org,
        instance = %channel.instance,
        state = text,
        "WhatsApp connection state updated"
    );
    Ok(Json(json!({"received": true, "effect": "state"})))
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
) -> Result<Json<Value>, ApiError> {
    if typed_on_device(&inbound.event) {
        return receive_from_device(state, channel, inbound);
    }

    let already_received = state
        .store
        .inbox()
        .delivery_received(channel.integration, &inbound.event.external_id)
        .map_err(|error| store_failure("input query", &error))?;
    if let Some(received) = already_received {
        return Ok(Json(inbound_response(&received)));
    }

    let integration = webhook_integration(state, channel)?;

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
    let routing = if integration.has_assistant {
        InboundRouting::Assistant
    } else {
        InboundRouting::NoAssistant {
            department: integration.department_id,
        }
    };
    let new = NewChannelInboxItem {
        integration_id: channel.integration,
        agent_id: integration.agent_id,
        routing,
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
        .filter(|integration| integration.kind == "whatsapp" && integration.status != "archived")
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

    let integration = webhook_integration(state, channel)?;

    if !inbound.attachments.is_empty() {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            "device message with media: only the text is written in this version"
        );
    }

    let routing = if integration.has_assistant {
        InboundRouting::Assistant
    } else {
        InboundRouting::NoAssistant {
            department: integration.department_id,
        }
    };
    let received = state
        .store
        .inbox()
        .receive_from_device(
            channel.org,
            NewDeviceMessage {
                integration_id: channel.integration,
                agent_id: integration.agent_id,
                routing,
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
