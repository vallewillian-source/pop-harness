use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::Backoff;
use poph_evolution::{AttachmentSource, DiskBlobs, WhatsAppEvolution};
use poph_files::FileConfig;
use poph_store::{FlowEffect, NewOutboxItem, Store, StoreError};
use poph_types::config::DocumentsConfig;
use poph_types::{ClosedBy, EventActor, IntegrationId, OrgId, RecordEventKind, TurnId};
use serde_json::Value;

use crate::api::test_chat::CHANNEL_OF_TEST;
use crate::document_delivery::{
    self, ChannelCapability, DocumentJob, DocumentTarget, NO_FILE_CHANNEL_REASON,
    SendDocumentPayload,
};
use crate::evolution::WhatsAppResolver;
use crate::flow_metrics::FlowMetrics;
use crate::http_effects::{
    CALENDAR_KIND, CalendarContext, HttpEffect, HttpEffectRegistry, calendar_body,
};
use crate::manifests::ManifestCatalog;
use crate::state::ServerState;
use crate::whatsapp_output::ChannelSource;

#[derive(Debug, Clone)]
pub struct FlowEffectOptions {
    pub batch_size: u32,
    pub max_attempts: u32,
    pub backoff: Backoff,
    pub interval: Duration,
    pub missing_integration_delay: Duration,
    pub files: Option<FileConfig>,
    pub documents: DocumentsConfig,
    pub channel_capability: Option<ChannelCapability>,
}

impl Default for FlowEffectOptions {
    fn default() -> Self {
        Self {
            batch_size: 100,
            max_attempts: 8,
            backoff: Backoff::default(),
            interval: Duration::from_secs(1),
            missing_integration_delay: Duration::from_secs(30),
            files: None,
            documents: DocumentsConfig::default(),
            channel_capability: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlowEffectReport {
    pub sent: u32,
    pub deferred: u32,
    pub transient_failures: u32,
    pub permanent_failures: u32,
    pub exhausted: u32,
}

pub struct FlowEffects {
    store: Arc<Store>,
    resolver: WhatsAppResolver,
    attachment_source: Arc<dyn AttachmentSource>,
    metrics: Option<Arc<FlowMetrics>>,
    options: FlowEffectOptions,
    files: FileConfig,
    http_effects: Arc<HttpEffectRegistry>,
    manifests: Option<Arc<ManifestCatalog>>,
}

enum Plan {
    Deliver(Delivery),
    Wait {
        reason: &'static str,
        delay: Duration,
    },
    Fail(String),
}

const TURN_IN_PROGRESS: &str = "the conversation turn is still in progress";

enum Delivery {
    CustomerText {
        conversation_id: poph_types::ConversationId,
        text: String,
    },
    Whatsapp {
        channel: Arc<WhatsAppEvolution>,
        to: String,
        message: String,
    },
    Transfer {
        conversation_id: poph_types::ConversationId,
        department: poph_types::DepartmentId,
        name: String,
    },
    Http {
        endpoint: Arc<HttpEffect>,
        key: String,
        body: Vec<u8>,
    },
    Document(Box<DocumentJob>),
}

impl FlowEffects {
    pub fn new(
        store: Arc<Store>,
        channels: impl ChannelSource,
        blob_folder: PathBuf,
        metrics: Option<Arc<FlowMetrics>>,
        options: FlowEffectOptions,
    ) -> Self {
        let resolver = channels.into_resolver(&store);
        let attachment_source: Arc<dyn AttachmentSource> = Arc::new(DiskBlobs::new(&blob_folder));
        let files = options
            .files
            .clone()
            .unwrap_or_else(|| FileConfig::default(&blob_folder));
        Self {
            store,
            resolver,
            attachment_source,
            metrics,
            options,
            files,
            http_effects: Arc::default(),
            manifests: None,
        }
    }

    pub fn with_resolver(
        store: Arc<Store>,
        resolver: WhatsAppResolver,
        blob_folder: PathBuf,
        metrics: Option<Arc<FlowMetrics>>,
        options: FlowEffectOptions,
    ) -> Self {
        Self::new(store, resolver, blob_folder, metrics, options)
    }

    pub fn with_http_effects(mut self, registry: Arc<HttpEffectRegistry>) -> Self {
        self.http_effects = registry;
        self
    }

    pub fn with_manifests(mut self, manifests: Arc<ManifestCatalog>) -> Self {
        self.manifests = Some(manifests);
        self
    }

    fn increment(&self, counter: &dyn Fn(&FlowMetrics) -> &poph_types::Counter) {
        if let Some(metrics) = self.metrics.as_ref() {
            counter(metrics).increment(1);
        }
    }

    pub async fn cycle(&self) -> Result<Vec<FlowEffectReport>, StoreError> {
        let orgs = self.store.effects().orgs_with_pending()?;
        let mut reports = Vec::with_capacity(orgs.len());
        for org in orgs {
            reports.push(self.cycle_for_org(org).await?);
        }
        Ok(reports)
    }

    pub async fn cycle_for_org(&self, org: OrgId) -> Result<FlowEffectReport, StoreError> {
        let mut report = FlowEffectReport::default();
        let effects = self
            .store
            .effects()
            .list_pending(org, self.options.batch_size)?;
        for effect in effects {
            let id = effect.id;
            if let Err(error) = self.process(org, effect, &mut report).await {
                tracing::warn!(
                    target: "poph_server::fluxos_efeitos",
                    effect_id = %id,
                    reason = %error,
                    "flow effect could not be updated; it goes on in the next cycle"
                );
            }
        }
        Ok(report)
    }

    async fn process(
        &self,
        org: OrgId,
        effect: FlowEffect,
        report: &mut FlowEffectReport,
    ) -> Result<(), StoreError> {
        let id = effect.id;
        if effect.state == poph_types::EffectState::Pending
            && effect.attempts == 0
            && effect.next_attempt.is_none()
        {
            self.increment(&|metrics| &metrics.pending_effects);
        }
        if effect.attempts >= self.options.max_attempts {
            self.fail(org, &effect, RETRY_LIMIT_REASON, true, report)
                .await?;
            return Ok(());
        }

        let plan = self.plan(org, &effect).await?;
        match plan {
            Plan::Wait { reason, delay } => {
                self.store
                    .effects()
                    .adiar(org, id, self.store.now() + delay_ms(delay))?;
                report.deferred += 1;
                tracing::debug!(
                    target: "poph_server::fluxos_efeitos",
                    effect_id = %id,
                    effect_type = %effect.kind,
                    reason,
                    delay_ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX),
                    "flow effect waiting: nothing to do now"
                );
            }
            Plan::Fail(reason) => {
                self.fail(org, &effect, &reason, false, report).await?;
            }
            Plan::Deliver(delivery) => {
                let attempt = self.store.effects().start_send(org, id)?;
                match self.deliver(org, &effect, delivery).await {
                    Ok(department) => {
                        self.store.effects().confirm_send(org, id)?;
                        self.increment(&|metrics| &metrics.sent_effects);
                        self.record_event(
                            org,
                            &effect,
                            RecordEventKind::EffectSent,
                            "enviado",
                            attempt,
                        );
                        if let Some(department) = department {
                            self.record_event(
                                org,
                                &effect,
                                RecordEventKind::ServiceTransferred,
                                &department,
                                attempt,
                            );
                        }
                        report.sent += 1;
                        tracing::info!(
                            target: "poph_server::fluxos_efeitos",
                            effect_id = %id,
                            effect_type = %effect.kind,
                            attempt,
                            "flow effect delivered"
                        );
                    }
                    Err(DeliveryFailure::Transient(reason)) => {
                        let delay = self.options.backoff.wait(attempt);
                        self.store.effects().fail_send(
                            org,
                            id,
                            &reason,
                            false,
                            Some(self.store.now() + delay_ms(delay)),
                        )?;
                        report.transient_failures += 1;
                        tracing::warn!(
                            target: "poph_server::fluxos_efeitos",
                            effect_id = %id,
                            effect_type = %effect.kind,
                            attempt,
                            reason = %reason,
                            "flow effect deferred: transient failure, new attempt later"
                        );
                    }
                    Err(DeliveryFailure::Permanent(reason)) => {
                        self.fail(org, &effect, &reason, false, report).await?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn plan(&self, org: OrgId, effect: &FlowEffect) -> Result<Plan, StoreError> {
        let payload = match serde_json::from_str::<Value>(&effect.payload_json) {
            Ok(payload) => payload,
            Err(error) => {
                return Ok(Plan::Fail(format!(
                    "the effect is stored with invalid JSON: {error}"
                )));
            }
        };
        let text = |field: &str| {
            payload
                .get(field)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        match effect.kind.as_str() {
            "message_to_customer" => {
                let Some(text) = text("text") else {
                    return Ok(Plan::Fail(
                        "customer message without `text` in the effect".to_owned(),
                    ));
                };
                let case = self.store.cases().get(org, effect.case_id)?;
                let Some(conversation_id) = case.conversation_id else {
                    return Ok(Plan::Fail(
                        "the Case of the effect has no conversation (deleted by retention)"
                            .to_owned(),
                    ));
                };
                let current = self.store.conversations().get(org, conversation_id)?;
                if current.status != poph_store::ConversationStatus::Open {
                    return Ok(Plan::Fail(format!(
                        "the conversation is {} and does not receive a flow message",
                        conversation_status_label(current.status)
                    )));
                }
                if self.store.adapter_chat().is_adapter(org, conversation_id)? {
                    return Ok(Plan::Wait {
                        reason: "the conversation is from an adapter and the delivery does not go through the outbox",
                        delay: self.options.missing_integration_delay,
                    });
                }
                if self.store.turns().in_progress(org, conversation_id)? {
                    return Ok(Plan::Wait {
                        reason: TURN_IN_PROGRESS,
                        delay: self.options.interval,
                    });
                }
                Ok(Plan::Deliver(Delivery::CustomerText {
                    conversation_id,
                    text,
                }))
            }
            "notify_whatsapp" => {
                let (Some(to), Some(message)) = (text("to"), text("message")) else {
                    return Ok(Plan::Fail(
                        "notification without `to` or without `message` in the effect".to_owned(),
                    ));
                };
                let case = self.store.cases().get(org, effect.case_id)?;
                let Some(conversation_id) = case.conversation_id else {
                    return Ok(Plan::Fail(
                        "the Case of the effect has no conversation: there is no integration to notify"
                            .to_owned(),
                    ));
                };
                let current = self.store.conversations().get(org, conversation_id)?;
                let Some(integration) = current.integration_id else {
                    return Ok(Plan::Wait {
                        reason: "the conversation has no WhatsApp integration (console or CLI)",
                        delay: self.options.missing_integration_delay,
                    });
                };
                let Some(channel) = self.resolver.by_integration(org, integration) else {
                    return Ok(Plan::Wait {
                        reason: "the conversation integration is not configured in this instance",
                        delay: self.options.missing_integration_delay,
                    });
                };
                let Some(client) = channel.client.clone() else {
                    return Ok(Plan::Wait {
                        reason: "the Evolution key is not in the environment",
                        delay: self.options.missing_integration_delay,
                    });
                };
                let channel = Arc::new(WhatsAppEvolution::for_output(
                    client,
                    integration,
                    Arc::clone(&self.attachment_source),
                    channel.attachment_limit,
                ));
                Ok(Plan::Deliver(Delivery::Whatsapp {
                    channel,
                    to,
                    message,
                }))
            }
            "forward" => {
                let Some(name) = text("department") else {
                    return Ok(Plan::Fail(
                        "handoff without `department` in the effect".to_owned(),
                    ));
                };
                let case = self.store.cases().get(org, effect.case_id)?;
                let Some(conversation_id) = case.conversation_id else {
                    return Ok(Plan::Fail(
                        "the Case of the effect has no conversation: there is nothing to hand off"
                            .to_owned(),
                    ));
                };
                let Some(department) = self.store.departments().by_name(org, &name)? else {
                    return Ok(Plan::Fail(format!(
                        "the department `{name}` does not exist in the organization"
                    )));
                };
                Ok(Plan::Deliver(Delivery::Transfer {
                    conversation_id,
                    department: department.id,
                    name: department.name,
                }))
            }
            CALENDAR_KIND => {
                let Some(endpoint) = self.http_effects.get(org, CALENDAR_KIND) else {
                    return Ok(Plan::Wait {
                        reason: "the schedule has no address configured for this organization",
                        delay: self.options.missing_integration_delay,
                    });
                };
                if !endpoint.is_authorized() {
                    return Ok(Plan::Wait {
                        reason: "the schedule credential is not in the environment",
                        delay: self.options.missing_integration_delay,
                    });
                }
                let execution = self.store.executions().get(org, effect.execution_id)?;
                let context = CalendarContext {
                    org,
                    case: effect.case_id,
                    execution: effect.execution_id,
                    effect: effect.id,
                    key: &effect.key,
                    flow: execution.flow_id,
                };
                match calendar_body(&context, &payload) {
                    Ok(body) => Ok(Plan::Deliver(Delivery::Http {
                        endpoint,
                        key: effect.id.to_string(),
                        body,
                    })),
                    Err(reason) => Ok(Plan::Fail(reason)),
                }
            }
            "send_document" => self.plan_document(org, effect, payload).await,
            other => Ok(Plan::Fail(format!(
                "unknown effect type in the queue: `{other}`"
            ))),
        }
    }

    async fn plan_document(
        &self,
        org: OrgId,
        effect: &FlowEffect,
        payload: Value,
    ) -> Result<Plan, StoreError> {
        let payload: SendDocumentPayload = match serde_json::from_value(payload) {
            Ok(payload) => payload,
            Err(_) => {
                return Ok(Plan::Fail(
                    "send_document effect with an invalid payload".to_owned(),
                ));
            }
        };
        let component = payload.component.trim();
        if component.is_empty() {
            return Ok(Plan::Fail(
                "send_document effect without `component` in the payload".to_owned(),
            ));
        }
        let document = payload.document.trim();
        if document.is_empty() {
            return Ok(Plan::Fail(
                "send_document effect without `document` in the payload".to_owned(),
            ));
        }
        let case = self.store.cases().get(org, effect.case_id)?;
        let Some(conversation_id) = case.conversation_id else {
            return Ok(Plan::Fail(
                "the Case of the effect has no conversation (deleted by retention)".to_owned(),
            ));
        };
        let current = self.store.conversations().get(org, conversation_id)?;
        if current.status == poph_store::ConversationStatus::Closed
            && case.closed_by != Some(ClosedBy::Flow)
        {
            let reason = match case.closed_by {
                Some(by) => format!(
                    "the conversation is closed ({}) and does not receive a flow document",
                    by.as_text()
                ),
                None => {
                    "the conversation is closed and does not receive a flow document".to_owned()
                }
            };
            return Ok(Plan::Fail(reason));
        }
        let target = if current.channel == CHANNEL_OF_TEST {
            DocumentTarget::Test
        } else if self.store.adapter_chat().is_adapter(org, conversation_id)? {
            DocumentTarget::Adapter
        } else {
            let Some(integration) = current.integration_id else {
                return Ok(Plan::Fail(NO_FILE_CHANNEL_REASON.to_owned()));
            };
            let Some(channel) = self.store.channel_integration(org, integration)? else {
                return Ok(Plan::Fail(NO_FILE_CHANNEL_REASON.to_owned()));
            };
            let capability = self
                .channel_capability(org, integration, &channel.kind)
                .await;
            DocumentTarget::Channel { capability }
        };
        if self.store.turns().in_progress(org, conversation_id)? {
            return Ok(Plan::Wait {
                reason: TURN_IN_PROGRESS,
                delay: self.options.interval,
            });
        }
        let execution = self.store.executions().get(org, effect.execution_id)?;
        let frozen = match self
            .store
            .flow_documents()
            .get(org, execution.revision_id, component)
        {
            Ok(document) => document,
            Err(error) if error.is_not_found() => {
                return Ok(Plan::Fail(format!(
                    "the revision document of component `{component}` is not available"
                )));
            }
            Err(error) => return Err(error),
        };
        if frozen.file_id.to_string() != document {
            return Ok(Plan::Fail(
                "the effect document does not match the document frozen in the revision".to_owned(),
            ));
        }
        let locale = document_delivery::assistant_locale(&self.store, org, current.agent_id)?;
        let message = payload
            .message
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        Ok(Plan::Deliver(Delivery::Document(Box::new(DocumentJob {
            org,
            effect_id: effect.id,
            effect_key: effect.key.clone(),
            conversation_id,
            locale,
            frozen,
            message,
            values: payload.values,
            target,
            documents: self.options.documents.clone(),
        }))))
    }

    async fn channel_capability(
        &self,
        org: OrgId,
        integration: IntegrationId,
        kind: &str,
    ) -> ChannelCapability {
        if let Some(declared) = self.options.channel_capability.clone() {
            return declared;
        }
        if let Some(manifests) = self.manifests.as_ref()
            && let Ok(manifest) = manifests.manifest(kind).await
        {
            return ChannelCapability {
                file_out: manifest.capabilities.file_out,
                max_attachment_bytes: manifest.limits.max_attachment_bytes,
                accepted_types: manifest.limits.accepted_types,
            };
        }
        if kind == "whatsapp" {
            let max_attachment_bytes = self
                .resolver
                .by_integration(org, integration)
                .map_or(self.files.byte_limit, |channel| channel.attachment_limit);
            return ChannelCapability {
                file_out: true,
                max_attachment_bytes,
                accepted_types: vec!["application/pdf".to_owned()],
            };
        }
        ChannelCapability {
            file_out: false,
            max_attachment_bytes: 0,
            accepted_types: Vec::new(),
        }
    }

    async fn deliver(
        &self,
        org: OrgId,
        effect: &FlowEffect,
        delivery: Delivery,
    ) -> Result<Option<String>, DeliveryFailure> {
        match delivery {
            Delivery::CustomerText {
                conversation_id,
                text,
            } => {
                let new = NewOutboxItem {
                    conversation_id,
                    turn_id: TurnId::generate(),
                    seq: 0,
                    kind: "text".to_owned(),
                    content_json: serde_json::json!({ "text": text }).to_string(),
                };
                self.store.outbox().enqueue(org, new).map_err(|error| {
                    DeliveryFailure::Transient(format!(
                        "could not queue the customer message: {error}"
                    ))
                })?;
                Ok(None)
            }
            Delivery::Whatsapp {
                channel,
                to,
                message,
            } => {
                let command = poph_types::SendText {
                    idempotency: format!("fluxo-efeito-{}", effect.id),
                    peer: to,
                    text: message,
                    reply: None,
                };
                match channel.send_text_receipt(command).await {
                    Ok(_) => Ok(None),
                    Err(error) if error.is_transient() => {
                        Err(DeliveryFailure::Transient(error.to_string()))
                    }
                    Err(error) => Err(DeliveryFailure::Permanent(error.to_string())),
                }
            }
            Delivery::Transfer {
                conversation_id,
                department,
                name,
            } => {
                let detail = serde_json::json!({
                    "origin": "fluxo",
                    "department": name,
                    "effect": effect.id.to_string(),
                })
                .to_string();
                self.store
                    .conversations()
                    .transfer(
                        org,
                        conversation_id,
                        Some(department),
                        Some("fluxo".to_owned()),
                        detail,
                    )
                    .map_err(|error| {
                        DeliveryFailure::Transient(format!(
                            "could not transfer the conversation: {error}"
                        ))
                    })?;
                Ok(Some(name))
            }
            Delivery::Http {
                endpoint,
                key,
                body,
            } => endpoint.post(&key, body).await.map(|()| None),
            Delivery::Document(job) => {
                document_delivery::deliver(Arc::clone(&self.store), self.files.clone(), *job)
                    .await
                    .map(|()| None)
            }
        }
    }

    async fn fail(
        &self,
        org: OrgId,
        effect: &FlowEffect,
        reason: &str,
        exhausted: bool,
        report: &mut FlowEffectReport,
    ) -> Result<(), StoreError> {
        self.store
            .effects()
            .fail_send(org, effect.id, reason, true, None)?;
        self.increment(&|metrics| &metrics.failed_effects);
        if exhausted {
            report.exhausted += 1;
        } else {
            report.permanent_failures += 1;
        }
        self.record_event(
            org,
            effect,
            RecordEventKind::EffectFailed,
            reason,
            effect.attempts,
        );
        tracing::warn!(
            target: "poph_server::fluxos_efeitos",
            effect_id = %effect.id,
            effect_type = %effect.kind,
            attempts = effect.attempts,
            reason,
            "flow effect failed for good: the transition still holds"
        );
        Ok(())
    }

    fn record_event(
        &self,
        org: OrgId,
        effect: &FlowEffect,
        kind: RecordEventKind,
        detail: &str,
        attempt: u32,
    ) {
        let idempotency_key = format!("efeito:{}:{}", effect.id, kind.as_text());
        let payload = serde_json::json!({
            "effect": effect.id.to_string(),
            "key": effect.key,
            "kind": effect.kind,
            "attempt": attempt,
            "detail": detail,
        })
        .to_string();
        let new = poph_store::NewRecordEvent {
            execution_id: Some(effect.execution_id),
            kind,
            actor_kind: EventActor::System,
            actor_ref: Some("fluxo"),
            payload_json: payload,
            idempotency_key: Some(&idempotency_key),
        };
        if let Err(error) = self.store.cases().register_event(org, effect.case_id, new) {
            tracing::warn!(
                target: "poph_server::fluxos_efeitos",
                effect_id = %effect.id,
                effect_type = kind.as_text(),
                reason = %error,
                "could not record the effect outcome in the Case"
            );
        }
    }
}

pub enum DeliveryFailure {
    Transient(String),
    Permanent(String),
}

pub const RETRY_LIMIT_REASON: &str = "effect delivery attempts exhausted";

fn conversation_status_label(status: poph_store::ConversationStatus) -> &'static str {
    match status {
        poph_store::ConversationStatus::Open => "aberta",
        poph_store::ConversationStatus::Transferred => "transferred to an attendant",
        poph_store::ConversationStatus::Closed => "encerrada",
    }
}

fn delay_ms(delay: Duration) -> i64 {
    i64::try_from(delay.as_millis()).unwrap_or(i64::MAX)
}

pub use poph_agent::flows_transition::effect_of_transition;

pub fn start(state: &ServerState) -> Option<tokio::task::JoinHandle<()>> {
    if !state.config.flows.enabled {
        return None;
    }
    let effects = Arc::new(
        FlowEffects::new(
            Arc::clone(&state.store),
            state
                .whatsapp_resolver()
                .with_attachment_limit(state.media_limit()),
            state.config.blobs(),
            state.flow_metrics(),
            FlowEffectOptions {
                files: Some((*state.files).clone()),
                documents: state.config.documents.clone(),
                ..FlowEffectOptions::default()
            },
        )
        .with_http_effects(Arc::clone(&state.http_effects))
        .with_manifests(Arc::clone(&state.manifests)),
    );
    let interval = effects.options.interval;
    Some(tokio::spawn(async move {
        loop {
            if let Err(error) = effects.cycle().await {
                tracing::warn!(
                    target: "poph_server::fluxos_efeitos",
                    reason = %error,
                    "effect queue cycle failed; it goes on in the next one"
                );
            }
            tokio::time::sleep(interval).await;
        }
    }))
}
