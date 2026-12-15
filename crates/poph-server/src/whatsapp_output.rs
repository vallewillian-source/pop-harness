use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use poph_agent::Backoff;
use poph_agent::entry_output::SendFailure;
use poph_agent::queue_integration::{command_item, idempotency_key};
use poph_evolution::{AttachmentSource, DiskBlobs, WhatsAppEvolution};
use poph_store::{OutboxItem, Store, StoreError};
use poph_types::{OrgId, OutboxId};

use crate::evolution::{EvolutionChannel, WhatsAppResolver};
use crate::state::ServerState;

pub trait ChannelSource {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver;
}

impl ChannelSource for WhatsAppResolver {
    fn into_resolver(self, _store: &Arc<Store>) -> WhatsAppResolver {
        self
    }
}

impl ChannelSource for &WhatsAppResolver {
    fn into_resolver(self, _store: &Arc<Store>) -> WhatsAppResolver {
        self.clone()
    }
}

impl ChannelSource for Arc<WhatsAppResolver> {
    fn into_resolver(self, _store: &Arc<Store>) -> WhatsAppResolver {
        (*self).clone()
    }
}

impl ChannelSource for &[EvolutionChannel] {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), self.to_vec(), None, None, None)
    }
}

impl<const N: usize> ChannelSource for &[EvolutionChannel; N] {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), self.to_vec(), None, None, None)
    }
}

impl ChannelSource for &Vec<EvolutionChannel> {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), (*self).clone(), None, None, None)
    }
}

impl ChannelSource for Vec<EvolutionChannel> {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), self, None, None, None)
    }
}

impl ChannelSource for Arc<Vec<EvolutionChannel>> {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), (*self).clone(), None, None, None)
    }
}

impl ChannelSource for &Arc<Vec<EvolutionChannel>> {
    fn into_resolver(self, store: &Arc<Store>) -> WhatsAppResolver {
        WhatsAppResolver::new(Arc::clone(store), (**self).clone(), None, None, None)
    }
}

#[derive(Debug, Clone)]
pub struct WhatsAppOutputOptions {
    pub batch_size: u32,
    pub max_attempts: u32,
    pub backoff: Backoff,
    pub interval: Duration,
}

impl Default for WhatsAppOutputOptions {
    fn default() -> Self {
        Self {
            batch_size: 100,
            max_attempts: 8,
            backoff: Backoff::default(),
            interval: Duration::from_secs(1),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WhatsAppOutputReport {
    pub sent: u32,
    pub deferred: u32,
    pub transient_failures: u32,
    pub permanent_failures: u32,
    pub exhausted: u32,
}

pub struct WhatsAppOutput {
    store: Arc<Store>,
    resolver: WhatsAppResolver,
    attachment_source: Arc<dyn AttachmentSource>,
    options: WhatsAppOutputOptions,
    schedule: Mutex<HashMap<OutboxId, Instant>>,
}

impl WhatsAppOutput {
    pub fn new(
        store: Arc<Store>,
        channels: impl ChannelSource,
        blob_folder: PathBuf,
        options: WhatsAppOutputOptions,
    ) -> Self {
        let resolver = channels.into_resolver(&store);
        let attachment_source: Arc<dyn AttachmentSource> = Arc::new(DiskBlobs::new(blob_folder));
        Self {
            store,
            resolver,
            attachment_source,
            options,
            schedule: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_resolver(
        store: Arc<Store>,
        resolver: WhatsAppResolver,
        blob_folder: PathBuf,
        options: WhatsAppOutputOptions,
    ) -> Self {
        Self::new(store, resolver, blob_folder, options)
    }

    fn orgs(&self) -> Vec<OrgId> {
        let mut orgs: Vec<OrgId> = Vec::new();
        for channel in self.resolver.all() {
            if !orgs.contains(&channel.org) {
                orgs.push(channel.org);
            }
        }
        orgs
    }

    fn waiting(&self, id: OutboxId) -> bool {
        let now = Instant::now();
        self.schedule
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&id)
            .is_some_and(|next| now < *next)
    }

    fn schedule_retry(&self, id: OutboxId, delay: Duration) {
        self.schedule
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(id, Instant::now() + delay);
    }

    fn clear_retry(&self, id: OutboxId) {
        self.schedule
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&id);
    }

    pub async fn cycle(&self) -> Result<WhatsAppOutputReport, StoreError> {
        let mut report = WhatsAppOutputReport::default();
        for org in self.orgs() {
            let items = self
                .store
                .outbox()
                .list_pending(org, self.options.batch_size)?;
            for item in items {
                let id = item.id;
                if let Err(error) = self.process(org, item, &mut report).await {
                    tracing::warn!(
                        target: "poph_server::saida_whatsapp",
                        outbox_id = %id,
                        reason = %error,
                        "WhatsApp outbox item could not be updated; it goes on in the next cycle"
                    );
                }
            }
        }
        Ok(report)
    }

    async fn process(
        &self,
        org: OrgId,
        item: OutboxItem,
        report: &mut WhatsAppOutputReport,
    ) -> Result<(), StoreError> {
        let conversation = self.store.conversations().get(org, item.conversation_id)?;
        let external_peer = conversation.external_peer.clone();
        let Some(integration) = conversation.integration_id else {
            return Ok(());
        };
        let Some(channel) = self.resolver.by_integration(org, integration) else {
            return Ok(());
        };
        let Some(client) = channel.client.clone() else {
            report.deferred += 1;
            return Ok(());
        };
        let channel = Arc::new(WhatsAppEvolution::for_output(
            client,
            integration,
            Arc::clone(&self.attachment_source),
            channel.attachment_limit,
        ));

        let id = item.id;
        let conversation_id = item.conversation_id;
        let kind = kind_label(&item.kind);
        if self.waiting(id) {
            report.deferred += 1;
            return Ok(());
        }
        if item.attempts >= self.options.max_attempts {
            self.store
                .outbox()
                .fail_send(org, id, RETRY_LIMIT_REASON, true)?;
            self.clear_retry(id);
            report.exhausted += 1;
            tracing::warn!(
                target: "poph_server::saida_whatsapp",
                outbox_id = %id,
                conversation_id = %conversation_id,
                kind,
                "WhatsApp sending given up: attempts exhausted"
            );
            return Ok(());
        }

        let attempt = self.store.outbox().start_send(org, id)?;
        let Some(peer) = external_peer else {
            self.store.outbox().fail_send(
                org,
                id,
                "the conversation has no customer identifier in the channel",
                true,
            )?;
            self.clear_retry(id);
            report.permanent_failures += 1;
            tracing::warn!(
                target: "poph_server::saida_whatsapp",
                outbox_id = %id,
                conversation_id = %conversation_id,
                kind,
                "WhatsApp outbox item without a destination in the channel: it will not be retried"
            );
            return Ok(());
        };
        let command = match command_item(&item, &peer, &idempotency_key(&item)) {
            Ok(command) => command,
            Err(failure) => {
                self.store
                    .outbox()
                    .fail_send(org, id, &failure.reason, true)?;
                self.clear_retry(id);
                report.permanent_failures += 1;
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    kind,
                    reason = %failure.reason,
                    "WhatsApp outbox item could not be built: it will not be retried"
                );
                return Ok(());
            }
        };
        match channel.send_with_receipt(command).await {
            Ok(external_id) => {
                self.store
                    .outbox()
                    .confirm_send_with_id(org, id, external_id.as_deref())?;
                self.clear_retry(id);
                report.sent += 1;
                tracing::info!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    kind,
                    has_message_id = external_id.is_some(),
                    "WhatsApp outbox item sent"
                );
            }
            Err(error) if error.is_transient() => {
                let failure = SendFailure::transient(error.to_string());
                self.store
                    .outbox()
                    .fail_send(org, id, &failure.reason, false)?;
                self.schedule_retry(id, self.options.backoff.wait(attempt));
                report.transient_failures += 1;
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    kind,
                    "attempt" = attempt,
                    reason = %failure.reason,
                    "WhatsApp sending deferred: transient failure, new attempt later"
                );
            }
            Err(error) => {
                let failure = SendFailure::definitive(error.to_string());
                self.store
                    .outbox()
                    .fail_send(org, id, &failure.reason, true)?;
                self.clear_retry(id);
                report.permanent_failures += 1;
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    kind,
                    "attempt" = attempt,
                    reason = %failure.reason,
                    "WhatsApp sending failed for good: it will not be retried"
                );
            }
        }
        Ok(())
    }
}

pub const RETRY_LIMIT_REASON: &str = "sending attempts exhausted";

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "text" => "texto",
        "file" => "media",
        "presence" => "presence",
        _ => "other",
    }
}

pub fn start(state: &ServerState) -> Option<tokio::task::JoinHandle<()>> {
    if state.evolution_runtime().is_none() && state.evolution_channels.is_empty() {
        return None;
    }
    let output = Arc::new(WhatsAppOutput::new(
        Arc::clone(&state.store),
        state
            .whatsapp_resolver()
            .with_attachment_limit(state.media_limit()),
        state.config.blobs(),
        WhatsAppOutputOptions::default(),
    ));
    let interval = output.options.interval;
    Some(tokio::spawn(async move {
        loop {
            if let Err(error) = output.cycle().await {
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    reason = %error,
                    "WhatsApp outbox cycle failed; it goes on in the next one"
                );
            }
            tokio::time::sleep(interval).await;
        }
    }))
}
