use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use poph_agent::Backoff;
use poph_agent::entry_output::SendFailure;
use poph_agent::queue_integration::{
    OutboundCitation, command_item_with_reply, idempotency_key, outbound_citation,
};
use poph_evolution::{AttachmentSource, DiskBlobs, WhatsAppEvolution};
use poph_files::FileConfig;
use poph_store::{
    OutboxItem, OutboxLane, ReplyDelivery, Store, StoreError, awaiting_confirmation_deadline,
    awaits_confirmation,
};
use poph_types::{OrgId, OutboundCommand, OutboxId, SendFile};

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
    pub confirmation_window: Duration,
    pub files: Option<FileConfig>,
}

impl Default for WhatsAppOutputOptions {
    fn default() -> Self {
        Self {
            batch_size: 100,
            max_attempts: 8,
            backoff: Backoff::default(),
            interval: Duration::from_secs(1),
            confirmation_window: CONFIRMATION_WINDOW,
            files: None,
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

impl WhatsAppOutputReport {
    fn confirmed_progress(self) -> u32 {
        self.sent
            .saturating_add(self.permanent_failures)
            .saturating_add(self.exhausted)
    }

    fn absorb(&mut self, other: Self) {
        self.sent += other.sent;
        self.deferred += other.deferred;
        self.transient_failures += other.transient_failures;
        self.permanent_failures += other.permanent_failures;
        self.exhausted += other.exhausted;
    }
}

pub struct WhatsAppOutput {
    store: Arc<Store>,
    resolver: WhatsAppResolver,
    attachment_source: Arc<dyn AttachmentSource>,
    options: WhatsAppOutputOptions,
    blob_folder: PathBuf,
    files: FileConfig,
    prepared_counter: AtomicU64,
    schedule: Mutex<HashMap<OutboxId, Instant>>,
}

enum MediaFailure {
    UnknownOutcome(String),
    Transient(String),
    Permanent(String),
}

struct PreparedMedia {
    path: PathBuf,
    relative: String,
    mime: String,
    name: String,
    size: u64,
}

impl Drop for PreparedMedia {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl WhatsAppOutput {
    pub fn new(
        store: Arc<Store>,
        channels: impl ChannelSource,
        blob_folder: PathBuf,
        options: WhatsAppOutputOptions,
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
            options,
            blob_folder,
            files,
            prepared_counter: AtomicU64::new(0),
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
        let mut total = WhatsAppOutputReport::default();
        for _ in 0..8 {
            let before = total.confirmed_progress();
            let text = self.cycle_lane(OutboxLane::Text).await?;
            total.absorb(text);
            let media = self.cycle_lane(OutboxLane::Media).await?;
            total.absorb(media);
            if total.confirmed_progress() == before {
                break;
            }
        }
        Ok(total)
    }

    pub async fn cycle_lane(&self, lane: OutboxLane) -> Result<WhatsAppOutputReport, StoreError> {
        self.cycle_lane_until(lane, None).await
    }

    async fn cycle_lane_until(
        &self,
        lane: OutboxLane,
        stop: Option<&tokio::sync::watch::Receiver<bool>>,
    ) -> Result<WhatsAppOutputReport, StoreError> {
        let mut report = WhatsAppOutputReport::default();
        for org in self.orgs() {
            if stop.is_some_and(|receiver| *receiver.borrow()) {
                break;
            }
            let items =
                self.store
                    .outbox()
                    .list_pending_lane(org, lane, self.options.batch_size)?;
            for item in items {
                if stop.is_some_and(|receiver| *receiver.borrow()) {
                    break;
                }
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
        let id = item.id;
        if self.store.outbox().blocked_by_earlier(org, id)? {
            report.deferred += 1;
            return Ok(());
        }
        if awaits_confirmation(item.last_error.as_deref()) {
            if let Some(deadline) = awaiting_confirmation_deadline(item.last_error.as_deref())
                && self.store.now() < deadline
            {
                report.deferred += 1;
                return Ok(());
            }
            let changed = self
                .store
                .outbox()
                .fail_unconfirmed(org, id, UNCONFIRMED_REASON)?;
            if changed {
                report.permanent_failures += 1;
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %item.conversation_id,
                    "WhatsApp media send was not confirmed in time; marked failed for manual resend"
                );
            } else {
                report.deferred += 1;
            }
            return Ok(());
        }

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
        let citation = if matches!(item.kind.as_str(), "text" | "file") {
            outbound_citation(&self.store, org, &item)?
        } else {
            None
        };
        let reply = citation
            .as_ref()
            .and_then(|citation| citation.reply.clone());
        let command = match command_item_with_reply(&item, &peer, &idempotency_key(&item), reply) {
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

        let command = match command {
            OutboundCommand::File(file) => {
                return self
                    .process_media(org, item, channel, file, attempt, citation, report)
                    .await;
            }
            other => other,
        };

        match channel.send_with_receipt(command).await {
            Ok(external_id) => {
                self.record_sent(
                    org,
                    id,
                    conversation_id,
                    kind,
                    external_id,
                    citation.as_ref(),
                    report,
                )?;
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

    #[allow(clippy::too_many_arguments)]
    fn record_sent(
        &self,
        org: OrgId,
        id: OutboxId,
        conversation_id: poph_types::ConversationId,
        kind: &'static str,
        external_id: Option<String>,
        citation: Option<&OutboundCitation>,
        report: &mut WhatsAppOutputReport,
    ) -> Result<(), StoreError> {
        self.store
            .outbox()
            .confirm_send_with_id(org, id, external_id.as_deref())?;
        self.clear_retry(id);
        if let Some(citation) = citation {
            let delivery = if citation.reply.is_some() {
                ReplyDelivery::Sent
            } else {
                ReplyDelivery::Skipped
            };
            if let Err(error) =
                self.store
                    .replies()
                    .mark_delivery(org, citation.message_id, delivery)
            {
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    reason = %error,
                    "WhatsApp outbox item sent, but the reply delivery could not be marked"
                );
            }
        }
        report.sent += 1;
        tracing::info!(
            target: "poph_server::saida_whatsapp",
            outbox_id = %id,
            conversation_id = %conversation_id,
            kind,
            has_message_id = external_id.is_some(),
            "WhatsApp outbox item sent"
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn process_media(
        &self,
        org: OrgId,
        item: OutboxItem,
        channel: Arc<WhatsAppEvolution>,
        file: SendFile,
        attempt: u32,
        citation: Option<OutboundCitation>,
        report: &mut WhatsAppOutputReport,
    ) -> Result<(), StoreError> {
        let id = item.id;
        let conversation_id = item.conversation_id;
        let kind = kind_label(&item.kind);
        match self.send_media(&channel, file, org).await {
            Ok(external_id) => {
                self.record_sent(
                    org,
                    id,
                    conversation_id,
                    kind,
                    external_id,
                    citation.as_ref(),
                    report,
                )?;
            }
            Err(MediaFailure::UnknownOutcome(reason)) => {
                let window_ms =
                    i64::try_from(self.options.confirmation_window.as_millis()).unwrap_or(i64::MAX);
                let deadline = self.store.now().saturating_add(window_ms);
                self.store
                    .outbox()
                    .mark_awaiting_confirmation(org, id, deadline)?;
                self.clear_retry(id);
                report.deferred += 1;
                tracing::warn!(
                    target: "poph_server::saida_whatsapp",
                    outbox_id = %id,
                    conversation_id = %conversation_id,
                    kind,
                    "attempt" = attempt,
                    reason = %reason,
                    "WhatsApp media send outcome is unknown; waiting for WhatsApp confirmation before any resend"
                );
            }
            Err(MediaFailure::Transient(reason)) => {
                let failure = SendFailure::transient(reason);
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
            Err(MediaFailure::Permanent(reason)) => {
                let failure = SendFailure::definitive(reason);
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

    async fn send_media(
        &self,
        channel: &WhatsAppEvolution,
        file: SendFile,
        org: OrgId,
    ) -> Result<Option<String>, MediaFailure> {
        let prepared = self.prepare_media(&file, org).await;
        let command = match &prepared {
            Some(prepared) => SendFile {
                idempotency: file.idempotency.clone(),
                peer: file.peer.clone(),
                name: prepared.name.clone(),
                mime: prepared.mime.clone(),
                size_bytes: prepared.size,
                sha256: file.sha256.clone(),
                blob_ref: prepared.relative.clone(),
                caption: file.caption.clone(),
                reply: file.reply.clone(),
            },
            None => file,
        };
        let result = channel.send_file_multipart(command).await;
        drop(prepared);
        match result {
            Ok(external_id) => Ok(external_id),
            Err(error) if error.is_unknown_outcome() => {
                Err(MediaFailure::UnknownOutcome(error.to_string()))
            }
            Err(error) if error.is_transient() => Err(MediaFailure::Transient(error.to_string())),
            Err(error) => Err(MediaFailure::Permanent(error.to_string())),
        }
    }

    async fn prepare_media(&self, file: &SendFile, org: OrgId) -> Option<PreparedMedia> {
        let mime = file.mime.trim().to_ascii_lowercase();
        if !(mime.starts_with("image/png") || mime.starts_with("image/webp")) {
            return None;
        }
        let folder = self.blob_folder.clone();
        let files = self.files.clone();
        let file = file.clone();
        let org_text = org.to_string();
        let sequence = self.prepared_counter.fetch_add(1, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || {
            prepare_outbound_image(&files, &folder, &org_text, &file, sequence)
        })
        .await
        .ok()
        .flatten()
    }
}

pub const RETRY_LIMIT_REASON: &str = "sending attempts exhausted";
pub const UNCONFIRMED_REASON: &str = "not confirmed by WhatsApp after the wait; resend manually";
pub const CONFIRMATION_WINDOW: Duration = Duration::from_secs(300);

const PREPARE_PREFIX_CHECKS: usize = 1024 * 1024;
const IMAGE_PREPARE_TIMEOUT_SECS: u64 = 30;

fn prepare_outbound_image(
    files: &FileConfig,
    blob_folder: &Path,
    org: &str,
    file: &SendFile,
    sequence: u64,
) -> Option<PreparedMedia> {
    let source = DiskBlobs::new(blob_folder).path_for(&file.blob_ref).ok()?;
    if !transparent_image(&source) {
        return None;
    }
    let program = match files.effective_extractor_path() {
        Ok(program) if program.is_file() => program,
        _ => {
            tracing::warn!(
                target: "poph_server::saida_whatsapp",
                "image preparation program is not available; sending the original file"
            );
            return None;
        }
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let relative = format!(
        "{org}/.prepared-{}-{nanos}-{sequence}.jpg",
        std::process::id()
    );
    let output = blob_folder.join(&relative);
    if let Some(parent) = output.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let prepared = run_prepare_image(
        &program,
        files.extraction_memory_bytes,
        files
            .extraction_time
            .max(Duration::from_secs(IMAGE_PREPARE_TIMEOUT_SECS)),
        &source,
        &output,
    );
    let Some(mime) = prepared else {
        let _ = std::fs::remove_file(&output);
        tracing::warn!(
            target: "poph_server::saida_whatsapp",
            "image preparation did not finish; sending the original file"
        );
        return None;
    };
    let size = std::fs::metadata(&output)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if size == 0 {
        let _ = std::fs::remove_file(&output);
        return None;
    }
    let name = prepared_file_name(&file.name, &mime);
    Some(PreparedMedia {
        path: output,
        relative,
        mime,
        name,
        size,
    })
}

fn transparent_image(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = vec![0u8; PREPARE_PREFIX_CHECKS];
    let read = file.read(&mut bytes).unwrap_or(0);
    let bytes = &bytes[..read];
    png_has_alpha(bytes) || webp_has_alpha(bytes)
}

fn png_has_alpha(bytes: &[u8]) -> bool {
    if !bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return false;
    }
    let mut position = 8usize;
    loop {
        if position + 8 > bytes.len() {
            return false;
        }
        let length = u32::from_be_bytes([
            bytes[position],
            bytes[position + 1],
            bytes[position + 2],
            bytes[position + 3],
        ]) as usize;
        let kind = &bytes[position + 4..position + 8];
        if kind == b"IHDR" {
            if position + 8 + 13 > bytes.len() {
                return false;
            }
            let color_type = bytes[position + 8 + 9];
            if color_type == 4 || color_type == 6 {
                return true;
            }
        } else if kind == b"tRNS" {
            return true;
        } else if kind == b"IDAT" {
            return false;
        }
        let Some(next) = position
            .checked_add(12)
            .and_then(|base| base.checked_add(length))
        else {
            return false;
        };
        if next > bytes.len() {
            return false;
        }
        position = next;
    }
}

fn webp_has_alpha(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return false;
    }
    let mut position = 12usize;
    while position + 8 <= bytes.len() {
        let kind = &bytes[position..position + 4];
        let length = u32::from_le_bytes([
            bytes[position + 4],
            bytes[position + 5],
            bytes[position + 6],
            bytes[position + 7],
        ]) as usize;
        let data_start = position + 8;
        match kind {
            b"VP8X" => {
                if data_start < bytes.len() && bytes[data_start] & 0x10 != 0 {
                    return true;
                }
            }
            b"ALPH" => return true,
            b"VP8L" => {
                if data_start + 5 <= bytes.len()
                    && bytes[data_start] == 0x2f
                    && bytes[data_start + 4] & 0x10 != 0
                {
                    return true;
                }
            }
            b"VP8 " => return false,
            _ => {}
        }
        let Some(next) = data_start
            .checked_add(length)
            .and_then(|end| end.checked_add(length & 1))
        else {
            return false;
        };
        if next > bytes.len() {
            return false;
        }
        position = next;
    }
    false
}

fn run_prepare_image(
    program: &Path,
    memory_cap: u64,
    timeout: Duration,
    input: &Path,
    output: &Path,
) -> Option<String> {
    let mut child = Command::new(program)
        .arg("prepare-image")
        .arg("white")
        .arg(memory_cap.to_string())
        .arg(input)
        .arg(output)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let mut stdout = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let _ = pipe.read_to_end(&mut stdout);
    }
    let _ = child.wait();
    let value: serde_json::Value = serde_json::from_slice(&stdout).ok()?;
    if value.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
        return None;
    }
    let mime = value
        .get("mime_type")
        .and_then(serde_json::Value::as_str)?
        .to_owned();
    if mime != "image/jpeg" && mime != "image/png" {
        return None;
    }
    Some(mime)
}

fn prepared_file_name(name: &str, mime: &str) -> String {
    let extension = if mime == "image/png" { "png" } else { "jpg" };
    match name.rsplit_once('.') {
        Some((base, _)) if !base.is_empty() => format!("{base}.{extension}"),
        _ => format!("{name}.{extension}"),
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "text" => "texto",
        "file" => "media",
        "presence" => "presence",
        _ => "other",
    }
}

async fn run_lane(
    output: Arc<WhatsAppOutput>,
    lane: OutboxLane,
    interval: Duration,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    while !*stop.borrow() {
        if let Err(error) = output.cycle_lane_until(lane, Some(&stop)).await {
            tracing::warn!(
                target: "poph_server::saida_whatsapp",
                reason = %error,
                "WhatsApp outbox cycle failed; it goes on in the next one"
            );
        }
        if *stop.borrow() {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = stop.changed() => {}
        }
    }
}

pub fn start(state: &ServerState) -> Option<tokio::task::JoinHandle<()>> {
    if state.evolution_runtime().is_none() && state.evolution_channels.is_empty() {
        return None;
    }
    let options = WhatsAppOutputOptions {
        files: Some((*state.files).clone()),
        ..WhatsAppOutputOptions::default()
    };
    let output = Arc::new(WhatsAppOutput::new(
        Arc::clone(&state.store),
        state
            .whatsapp_resolver()
            .with_attachment_limit(state.media_limit()),
        state.config.blobs(),
        options,
    ));
    let interval = output.options.interval;
    let text_stop = state.output_stop();
    let media_stop = state.output_stop();
    Some(tokio::spawn(async move {
        let text = run_lane(Arc::clone(&output), OutboxLane::Text, interval, text_stop);
        let media = run_lane(output, OutboxLane::Media, interval, media_stop);
        tokio::join!(text, media);
    }))
}
