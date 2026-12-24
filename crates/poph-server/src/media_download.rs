use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use poph_evolution::client::is_transient_download_error;
use poph_evolution::webhook::AttachmentToDownload;
use poph_evolution::{EvolutionError, TransferError};
use poph_files::{FileError, MediaKind};
use poph_store::{
    AttachmentRecord, DownloadedMedia, MediaLease, MediaWorkKind, Page, Store,
    download_retry_delay_ms, next_download_retry_at,
};
use poph_types::metrics::{MediaOutcome, MediaUploadSource};
use poph_types::{IntegrationId, OrgId};
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::task::JoinSet;

use crate::state::ServerState;

pub const DOWNLOAD_LEASE_MS: i64 = 30 * 60 * 1000;
pub use poph_store::{
    DOWNLOAD_MAX_ATTEMPTS as MAX_DOWNLOAD_ATTEMPTS, DOWNLOAD_RETRY_BASE_MS as RETRY_BASE_MS,
    DOWNLOAD_RETRY_CAP_MS as RETRY_CAP_MS, DOWNLOAD_RETRY_WINDOW_MS as RETRY_WINDOW_MS,
};
pub const MAX_IDLE_RESCAN_MS: i64 = 60 * 1000;
pub const MAX_LARGE_TRANSFERS: usize = 1;
pub const LARGE_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;
pub const MIN_FREE_DISK_BYTES: u64 = 10 * 1024 * 1024 * 1024;
pub const PENDING_SCAN_LIMIT: u32 = 100;
pub const ORG_PAGE_LIMIT: u32 = 200;
pub const MAX_CONCURRENT_DOWNLOADS: usize = 4;

const MEDIA_KINDS: [&str; 5] = ["image", "audio", "video", "sticker", "document"];

static WORKER_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct MediaDownload {
    stop: Option<oneshot::Sender<()>>,
    join: tokio::task::JoinHandle<()>,
}

impl MediaDownload {
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.join.await;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DownloadPassReport {
    pub reserved: usize,
    pub completed: usize,
    pub failed: usize,
    pub deferred: usize,
}

impl DownloadPassReport {
    fn record(&mut self, outcome: DownloadOutcome) {
        match outcome {
            DownloadOutcome::Completed => self.completed += 1,
            DownloadOutcome::Failed => self.failed += 1,
            DownloadOutcome::Deferred => self.deferred += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadOutcome {
    Completed,
    Failed,
    Deferred,
}

struct MediaDescriptor {
    kind: Option<String>,
    declared_size: Option<u64>,
    duration_ms: Option<i64>,
    voice: Option<bool>,
    forwarded: Option<bool>,
    gif: Option<bool>,
    remote_jid: Option<String>,
    from_me: Option<bool>,
}

pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    let target = existing_ancestor(path)?;
    let output = std::process::Command::new("df")
        .arg("-Pk")
        .arg(&target)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let columns: Vec<&str> = text.lines().nth(1)?.split_whitespace().collect();
    let available_kib: u64 = columns.get(3)?.parse().ok()?;
    Some(available_kib.saturating_mul(1024))
}

fn existing_ancestor(path: &Path) -> Option<std::path::PathBuf> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.exists() {
            return Some(candidate.to_path_buf());
        }
        current = candidate.parent();
    }
    Some(std::path::PathBuf::from("."))
}

pub fn retry_delay_ms(attempts_before: u32) -> i64 {
    download_retry_delay_ms(i64::from(attempts_before).saturating_add(1))
}

pub fn next_retry_at(created_at: i64, attempts_before: u32, now: i64) -> Option<i64> {
    next_download_retry_at(
        created_at,
        i64::from(attempts_before).saturating_add(1),
        now,
    )
}

fn worker_name() -> String {
    let counter = WORKER_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("media-download-{}-{}-{counter}", std::process::id(), nanos)
}

pub fn start(state: &ServerState) -> Option<MediaDownload> {
    let scan_now = reclaim_expired_and_find_pending(state);
    log_disk_space(state);
    let state = state.clone();
    let owner = worker_name();
    let (stop_tx, mut stop_rx) = oneshot::channel();
    let join = tokio::spawn(async move {
        let wake = state.media_download_wake();
        let small_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
        let large_slots = Arc::new(Semaphore::new(MAX_LARGE_TRANSFERS));
        let mut jobs: JoinSet<DownloadOutcome> = JoinSet::new();
        let mut next_due: Option<i64> = None;
        let mut scan_now = scan_now;
        loop {
            if scan_now {
                let (_, due) =
                    reserve_and_spawn(&state, &mut jobs, &small_slots, &large_slots, &owner);
                next_due = due;
            }
            scan_now = true;
            let timer = async {
                match next_due {
                    Some(at) => {
                        let now = state.store.now();
                        let wait = (at - now).clamp(100, MAX_IDLE_RESCAN_MS);
                        tokio::time::sleep(Duration::from_millis(
                            u64::try_from(wait).unwrap_or(u64::MAX),
                        ))
                        .await;
                    }
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                _ = &mut stop_rx => {
                    jobs.abort_all();
                    while jobs.join_next().await.is_some() {}
                    release_worker_leases(&state, &owner);
                    break;
                }
                _ = timer => {}
                _ = wake.notified() => {}
                Some(joined) = jobs.join_next(), if !jobs.is_empty() => {
                    if let Err(error) = joined {
                        tracing::warn!(
                            target: "poph_server::media_download",
                            reason = %error,
                            "media download task ended unexpectedly"
                        );
                    }
                }
            }
        }
    });
    Some(MediaDownload {
        stop: Some(stop_tx),
        join,
    })
}

pub async fn run_pass(state: &ServerState) -> DownloadPassReport {
    let small_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
    let large_slots = Arc::new(Semaphore::new(MAX_LARGE_TRANSFERS));
    let mut jobs: JoinSet<DownloadOutcome> = JoinSet::new();
    let mut report = DownloadPassReport::default();
    loop {
        let worker = worker_name();
        let (spawned, _) = reserve_and_spawn(state, &mut jobs, &small_slots, &large_slots, &worker);
        report.reserved += spawned;
        if spawned == 0 && jobs.is_empty() {
            break;
        }
        while let Some(joined) = jobs.join_next().await {
            match joined {
                Ok(outcome) => report.record(outcome),
                Err(error) => {
                    report.failed += 1;
                    tracing::warn!(
                        target: "poph_server::media_download",
                        reason = %error,
                        "media download task ended unexpectedly"
                    );
                }
            }
        }
        if spawned == 0 {
            break;
        }
    }
    report
}

fn reclaim_expired_and_find_pending(state: &ServerState) -> bool {
    let store = &state.store;
    let now = store.now();
    let mut has_pending = false;
    let mut after = None;
    loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::media_download",
                    reason = %error,
                    "could not list organizations to reclaim expired media leases"
                );
                return has_pending;
            }
        };
        if page.is_empty() {
            break;
        }
        let count = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            match store.media().reclaim_expired(org.id, now) {
                Ok(reclaimed) if reclaimed > 0 => {
                    tracing::warn!(
                        target: "poph_server::media_download",
                        org = %org.id,
                        leases = reclaimed,
                        "expired media leases reclaimed at startup"
                    );
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(
                        target: "poph_server::media_download",
                        org = %org.id,
                        reason = %error,
                        "could not reclaim expired media leases at startup"
                    );
                }
            }
            if let Ok(pending) = store.media().pending_downloads(org.id, 1, i64::MAX)
                && !pending.is_empty()
            {
                has_pending = true;
            }
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
    has_pending
}

fn release_worker_leases(state: &ServerState, owner: &str) {
    let store = &state.store;
    let mut after = None;
    loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::media_download",
                    reason = %error,
                    "could not list organizations to release media leases"
                );
                return;
            }
        };
        if page.is_empty() {
            break;
        }
        let count = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            match store.media().release_leases_owned(org.id, owner) {
                Ok(released) if released > 0 => tracing::info!(
                    target: "poph_server::media_download",
                    org = %org.id,
                    leases = released,
                    "media leases released at shutdown"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    target: "poph_server::media_download",
                    org = %org.id,
                    reason = %error,
                    "could not release media leases at shutdown"
                ),
            }
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
}

fn log_disk_space(state: &ServerState) {
    if let Some(free) = state.available_disk_bytes()
        && free < MIN_FREE_DISK_BYTES
    {
        tracing::warn!(
            target: "poph_server::media_download",
            free_bytes = free,
            minimum_bytes = MIN_FREE_DISK_BYTES,
            "low disk space: media files above 20 MiB wait for space"
        );
    }
}

fn reserve_and_spawn(
    state: &ServerState,
    jobs: &mut JoinSet<DownloadOutcome>,
    small_slots: &Arc<Semaphore>,
    large_slots: &Arc<Semaphore>,
    worker: &str,
) -> (usize, Option<i64>) {
    let mut spawned = 0;
    let mut next_due: Option<i64> = None;
    let store = Arc::clone(&state.store);
    let now = store.now();
    let mut after = None;
    loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                tracing::error!(
                    target: "poph_server::media_download",
                    reason = %error,
                    "could not list organizations for media download"
                );
                return (spawned, next_due);
            }
        };
        if page.is_empty() {
            break;
        }
        let count = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            if let Ok(reclaimed) = store.media().reclaim_expired(org.id, now)
                && reclaimed > 0
            {
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %org.id,
                    leases = reclaimed,
                    "expired media leases reclaimed"
                );
            }
            if let Ok(expired) = store.media().expire_exhausted_downloads(org.id, now)
                && expired > 0
            {
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %org.id,
                    attachments = expired,
                    "exhausted media downloads failed"
                );
            }
            let pending = match store
                .media()
                .pending_downloads(org.id, PENDING_SCAN_LIMIT, now)
            {
                Ok(pending) => pending,
                Err(error) => {
                    tracing::warn!(
                        target: "poph_server::media_download",
                        org = %org.id,
                        reason = %error,
                        "could not list pending media downloads"
                    );
                    continue;
                }
            };
            for attachment_id in pending {
                let Ok(Some(record)) = store.media().attachment(org.id, attachment_id) else {
                    continue;
                };
                if record.media_state != "pending" {
                    continue;
                }
                let large = record
                    .declared_size
                    .is_some_and(|size| size > LARGE_DOWNLOAD_BYTES);
                let slot = if large {
                    let Ok(slot) = Arc::clone(large_slots).try_acquire_owned() else {
                        continue;
                    };
                    slot
                } else {
                    let Ok(slot) = Arc::clone(small_slots).try_acquire_owned() else {
                        continue;
                    };
                    slot
                };
                let admitted_now = store.now();
                let lease = match store.media().reserve(
                    org.id,
                    attachment_id,
                    MediaWorkKind::Download,
                    worker,
                    admitted_now.saturating_add(DOWNLOAD_LEASE_MS),
                ) {
                    Ok(Some(lease)) => lease,
                    Ok(None) => {
                        drop(slot);
                        continue;
                    }
                    Err(error) => {
                        drop(slot);
                        tracing::warn!(
                            target: "poph_server::media_download",
                            org = %org.id,
                            attachment_id = %attachment_id,
                            reason = %error,
                            "could not reserve the media download"
                        );
                        continue;
                    }
                };
                let task_state = state.clone();
                jobs.spawn(async move { download_one(task_state, lease, slot).await });
                spawned += 1;
            }
            if let Ok(Some(at)) = store.media().next_download_deadline(org.id, now) {
                next_due = Some(next_due.map_or(at, |current| current.min(at)));
            }
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
    (spawned, next_due)
}

async fn download_one(
    state: ServerState,
    lease: MediaLease,
    _permit: OwnedSemaphorePermit,
) -> DownloadOutcome {
    let org = lease.org_id;
    let attachment_id = lease.attachment_id;
    let store = Arc::clone(&state.store);
    let attachment = match store.media().attachment(org, attachment_id) {
        Ok(Some(attachment)) => attachment,
        Ok(None) => {
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                outcome = "missing_attachment",
                "reserved media attachment disappeared"
            );
            return DownloadOutcome::Failed;
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                outcome = "read_attachment",
                "could not read the reserved media attachment"
            );
            let _ = record_rejected_download(&state, &lease, "download_failed");
            return DownloadOutcome::Failed;
        }
    };
    let context = match store.media().attachment_context(org, attachment_id) {
        Ok(Some(context)) => context,
        Ok(None) => {
            return fail_permanent(&state, &lease, "download_failed", "missing_context");
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                outcome = "read_context",
                "could not read the attachment context"
            );
            return defer_or_fail(
                &state,
                &lease,
                &attachment,
                "download_failed",
                "context_error",
            );
        }
    };
    let origin = attachment
        .download_origin
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| context.message_external_id.clone());
    let Some(origin) = origin else {
        return fail_permanent(&state, &lease, "download_failed", "missing_origin");
    };
    let device_origin = context.message_origin == "device";
    let mut descriptor = MediaDescriptor {
        kind: valid_media_kind(&attachment.kind).then(|| attachment.kind.clone()),
        declared_size: attachment.declared_size,
        duration_ms: attachment.duration_ms,
        voice: Some(attachment.voice),
        forwarded: Some(attachment.forwarded),
        gif: None,
        remote_jid: None,
        from_me: device_origin.then_some(true),
    };
    if let (Some(integration), Some(external_id)) = (
        context.integration_id,
        context.message_external_id.as_deref(),
    ) && let Some(metadata) = inbox_metadata(&store, integration, external_id)
    {
        apply_metadata(&mut descriptor, &metadata);
    }
    if descriptor.remote_jid.is_none()
        && let Some(peer) = context.external_peer.as_deref()
    {
        descriptor.remote_jid = Some(if peer.contains('@') {
            peer.to_owned()
        } else {
            format!("{peer}@s.whatsapp.net")
        });
    }
    let limit = state.media_limit();
    if descriptor
        .declared_size
        .is_some_and(|declared| declared > limit)
    {
        tracing::warn!(
            target: "poph_server::media_download",
            org = %org,
            attachment_id = %attachment_id,
            declared_bytes = descriptor.declared_size.unwrap_or_default(),
            limit_bytes = limit,
            outcome = "too_large",
            "WhatsApp media above the limit; it was not downloaded"
        );
        return fail_permanent(&state, &lease, "too_large", "above_limit");
    }
    if let Some(free) = state.available_disk_bytes() {
        let size_unknown_or_large = descriptor
            .declared_size
            .is_none_or(|declared| declared > LARGE_DOWNLOAD_BYTES);
        if free < MIN_FREE_DISK_BYTES && size_unknown_or_large {
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                free_bytes = free,
                minimum_bytes = MIN_FREE_DISK_BYTES,
                declared_bytes = descriptor.declared_size,
                outcome = "storage_low",
                "low disk space; media download waits for space"
            );
            return defer_or_fail(&state, &lease, &attachment, "storage_low", "storage_low");
        }
    }
    let Some(integration) = context.integration_id else {
        return fail_permanent(&state, &lease, "download_failed", "integration_missing");
    };
    let Some(channel) = state.whatsapp_resolver().by_integration(org, integration) else {
        return fail_permanent(&state, &lease, "download_failed", "channel_missing");
    };
    let Some(client) = channel.client.as_ref() else {
        return fail_permanent(&state, &lease, "download_failed", "no_client");
    };
    let mut key = json!({"id": origin});
    if let Some(remote_jid) = descriptor.remote_jid.as_deref() {
        key["remoteJid"] = Value::String(remote_jid.to_owned());
    }
    if let Some(from_me) = descriptor.from_me {
        key["fromMe"] = Value::Bool(from_me);
    }
    let request = AttachmentToDownload {
        name: attachment.name.clone(),
        mime: attachment.mime.clone(),
        message_id: origin.clone(),
        declared_size: descriptor.declared_size,
        data: json!({"key": key}),
    };
    let started = Instant::now();
    let downloaded = match client.download_attachment_file(&request, limit).await {
        Ok(downloaded) => downloaded,
        Err(error) => {
            let (transient, reason) = download_failure_class(&error);
            let category = download_error_category(&error);
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                outcome = category,
                reason = reason,
                transient = transient,
                "WhatsApp media download failed"
            );
            if transient {
                return defer_or_fail(&state, &lease, &attachment, "download_failed", category);
            }
            return fail_permanent(&state, &lease, reason, category);
        }
    };
    if downloaded.size_bytes == 0 {
        return fail_permanent(&state, &lease, "download_failed", "empty_download");
    }
    let mut config = (*state.files).clone();
    config.byte_limit = limit;
    let kind_hint = parse_media_kind(descriptor.kind.as_deref())
        .or_else(|| parse_media_kind(Some(attachment.kind.as_str())));
    let gif = descriptor.gif == Some(true);
    let name = attachment.name.clone();
    let temp_path = downloaded.path().to_path_buf();
    let config_for_store = config.clone();
    let stored = tokio::task::spawn_blocking(move || {
        if gif {
            poph_files::store_gif_video(&config_for_store, org, &name, &temp_path)
        } else {
            poph_files::store_path_with_kind(&config_for_store, org, &name, kind_hint, &temp_path)
        }
    })
    .await;
    drop(downloaded);
    let stored = match stored {
        Ok(Ok(stored)) => stored,
        Ok(Err(error)) => {
            let category = file_error_category(&error);
            match error {
                FileError::Large { .. } => {
                    return fail_permanent(&state, &lease, "too_large", category);
                }
                FileError::WriteOutcome(_) => {
                    tracing::warn!(
                        target: "poph_server::media_download",
                        org = %org,
                        attachment_id = %attachment_id,
                        outcome = category,
                        "could not write the media blob; the download waits for space"
                    );
                    return defer_or_fail(&state, &lease, &attachment, "storage_low", category);
                }
                _ => {
                    tracing::warn!(
                        target: "poph_server::media_download",
                        org = %org,
                        attachment_id = %attachment_id,
                        outcome = category,
                        "could not store the downloaded media"
                    );
                    return defer_or_fail(&state, &lease, &attachment, "download_failed", category);
                }
            }
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                outcome = "store_task",
                "the media storage task ended unexpectedly"
            );
            return defer_or_fail(&state, &lease, &attachment, "download_failed", "store_task");
        }
    };
    let Ok(blob_path) = stored
        .blob_path
        .strip_prefix(&config.blob_folder)
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
    else {
        return fail_permanent(&state, &lease, "download_failed", "blob_path");
    };
    let now = state.store.now();
    let stored_at = upload_to_store(
        &state,
        org,
        &stored.sha256,
        &stored.mime_real,
        &stored.blob_path,
        now,
    )
    .await;
    let latest = state
        .store
        .media()
        .attachment(org, attachment_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| attachment.clone());
    let final_kind = if gif {
        stored.kind.as_str().to_owned()
    } else {
        descriptor
            .kind
            .clone()
            .filter(|kind| valid_media_kind(kind))
            .or_else(|| valid_media_kind(&latest.kind).then(|| latest.kind.clone()))
            .or_else(|| valid_media_kind(&attachment.kind).then(|| attachment.kind.clone()))
            .unwrap_or_else(|| stored.kind.as_str().to_owned())
    };
    let voice = descriptor.voice.unwrap_or(latest.voice);
    let forwarded = descriptor.forwarded.unwrap_or(latest.forwarded);
    let duration_ms = descriptor.duration_ms.or(latest.duration_ms);
    let media = DownloadedMedia {
        name: Some(stored.original_name.clone()),
        mime: stored.mime_real.clone(),
        size_bytes: stored.size_bytes,
        sha256: stored.sha256.clone(),
        blob_path,
        kind: final_kind,
        voice,
        forwarded,
        dangerous: stored.dangerous,
        duration_ms,
        stored_at,
    };
    match state.store.media().complete_download(&lease, media) {
        Ok(completed) => {
            state.wake_media_process();
            tracing::info!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                kind = %completed.kind,
                size_bytes = completed.size_bytes,
                stored = completed.stored_at.is_some(),
                latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                outcome = "ready",
                "WhatsApp media stored"
            );
            DownloadOutcome::Completed
        }
        Err(error) => {
            let guard = record_rejected_download(&state, &lease, "download_failed");
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                guard = ?guard,
                outcome = "complete_rejected",
                "could not mark the media download as ready; attempts advanced"
            );
            DownloadOutcome::Failed
        }
    }
}

async fn upload_to_store(
    state: &ServerState,
    org: OrgId,
    sha256: &str,
    mime: &str,
    blob_path: &Path,
    now: i64,
) -> Option<i64> {
    let media = state.media();
    if !media.is_s3() {
        match media.put(org, sha256, mime, &[]).await {
            Ok(()) => {
                state
                    .metrics
                    .media
                    .upload(MediaUploadSource::Inbound, MediaOutcome::Ok);
                return Some(now);
            }
            Err(error) => {
                state
                    .metrics
                    .media
                    .upload(MediaUploadSource::Inbound, MediaOutcome::Error);
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %org,
                    outcome = media_error_category(&error),
                    "media store upload failed; the local copy is kept for reconciliation"
                );
                return None;
            }
        }
    }
    let path = blob_path.to_path_buf();
    let bytes = match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => {
            state
                .metrics
                .media
                .upload(MediaUploadSource::Inbound, MediaOutcome::Error);
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                outcome = "local_copy_missing",
                reason = error.kind().to_string(),
                "media store upload failed; the local copy could not be read"
            );
            return None;
        }
        Err(_) => {
            state
                .metrics
                .media
                .upload(MediaUploadSource::Inbound, MediaOutcome::Error);
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                outcome = "read_task",
                "media store upload failed; the read task ended unexpectedly"
            );
            return None;
        }
    };
    match media.put(org, sha256, mime, &bytes).await {
        Ok(()) => {
            state
                .metrics
                .media
                .upload(MediaUploadSource::Inbound, MediaOutcome::Ok);
            Some(now)
        }
        Err(error) => {
            state
                .metrics
                .media
                .upload(MediaUploadSource::Inbound, MediaOutcome::Error);
            tracing::warn!(
                target: "poph_server::media_download",
                org = %org,
                size_bytes = bytes.len(),
                mime = %mime,
                outcome = media_error_category(&error),
                "media store upload failed; the attachment is kept for reconciliation"
            );
            None
        }
    }
}

fn inbox_metadata(store: &Store, integration: IntegrationId, external_id: &str) -> Option<Value> {
    let received = store
        .inbox()
        .delivery_received(integration, external_id)
        .ok()
        .flatten()?;
    let payload: Value = serde_json::from_str(&received.item.event_json).ok()?;
    payload.get("channel")?.get("metadata").cloned()
}

fn apply_metadata(descriptor: &mut MediaDescriptor, metadata: &Value) {
    if let Some(remote_jid) = metadata.get("remote_jid").and_then(Value::as_str) {
        descriptor.remote_jid = Some(remote_jid.to_owned());
    }
    if let Some(from_me) = metadata.get("from_me").and_then(Value::as_bool) {
        descriptor.from_me = Some(from_me);
    }
    let Some(media) = metadata.get("media") else {
        return;
    };
    if let Some(kind) = media.get("kind").and_then(Value::as_str) {
        descriptor.kind = Some(kind.to_owned());
    }
    if let Some(size) = media.get("declared_size").and_then(Value::as_u64) {
        descriptor.declared_size = Some(size);
    }
    if let Some(duration) = media.get("duration_ms").and_then(Value::as_u64) {
        descriptor.duration_ms = i64::try_from(duration).ok();
    }
    if let Some(voice) = media.get("voice").and_then(Value::as_bool) {
        descriptor.voice = Some(voice);
    }
    if let Some(forwarded) = media.get("forwarded").and_then(Value::as_bool) {
        descriptor.forwarded = Some(forwarded);
    }
    if let Some(gif) = media.get("gif").and_then(Value::as_bool) {
        descriptor.gif = Some(gif);
    }
}

fn fail_permanent(
    state: &ServerState,
    lease: &MediaLease,
    reason: &str,
    category: &'static str,
) -> DownloadOutcome {
    let result = state.store.media().fail_download(lease, reason, None);
    match result {
        Ok(()) => tracing::warn!(
            target: "poph_server::media_download",
            org = %lease.org_id,
            attachment_id = %lease.attachment_id,
            outcome = category,
            reason = reason,
            "WhatsApp media permanently failed"
        ),
        Err(error) => {
            let guard = record_rejected_download(state, lease, reason);
            tracing::warn!(
                target: "poph_server::media_download",
                org = %lease.org_id,
                attachment_id = %lease.attachment_id,
                outcome = category,
                reason = %error,
                guard = ?guard,
                "could not mark the media download as failed; attempts advanced"
            );
        }
    }
    DownloadOutcome::Failed
}

fn defer_or_fail(
    state: &ServerState,
    lease: &MediaLease,
    attachment: &AttachmentRecord,
    reason: &str,
    category: &'static str,
) -> DownloadOutcome {
    let now = state.store.now();
    let attempts = u32::try_from(attachment.download_attempts.max(0)).unwrap_or(u32::MAX);
    match next_retry_at(attachment.created_at, attempts, now) {
        Some(next) => match state.store.media().fail_download(lease, reason, Some(next)) {
            Ok(()) => {
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %lease.org_id,
                    attachment_id = %lease.attachment_id,
                    outcome = category,
                    reason = reason,
                    attempts = attempts.saturating_add(1),
                    next_attempt_at = next,
                    "WhatsApp media download retry scheduled"
                );
                DownloadOutcome::Deferred
            }
            Err(error) => {
                let guard = record_rejected_download(state, lease, "download_failed");
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %lease.org_id,
                    attachment_id = %lease.attachment_id,
                    outcome = category,
                    reason = %error,
                    guard = ?guard,
                    "could not schedule the media download retry; attempts advanced"
                );
                DownloadOutcome::Failed
            }
        },
        None => match state
            .store
            .media()
            .fail_download(lease, "download_failed", None)
        {
            Ok(()) => {
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %lease.org_id,
                    attachment_id = %lease.attachment_id,
                    outcome = category,
                    reason = reason,
                    attempts = attempts.saturating_add(1),
                    "WhatsApp media download exhausted the retry window"
                );
                DownloadOutcome::Failed
            }
            Err(error) => {
                let guard = record_rejected_download(state, lease, "download_failed");
                tracing::warn!(
                    target: "poph_server::media_download",
                    org = %lease.org_id,
                    attachment_id = %lease.attachment_id,
                    outcome = category,
                    reason = %error,
                    guard = ?guard,
                    "could not mark the media download as failed; attempts advanced"
                );
                DownloadOutcome::Failed
            }
        },
    }
}

fn record_rejected_download(
    state: &ServerState,
    lease: &MediaLease,
    reason: &str,
) -> Result<(), poph_store::StoreError> {
    state.store.media().record_rejected_download(
        lease.org_id,
        lease.attachment_id,
        &lease.worker,
        reason,
    )
}

fn download_failure_class(error: &TransferError) -> (bool, &'static str) {
    match error {
        TransferError::Evolution(EvolutionError::AttachmentExpired(_)) => (false, "expired"),
        TransferError::Evolution(EvolutionError::AttachmentTooLarge { .. }) => (false, "too_large"),
        TransferError::Evolution(evolution) => {
            (is_transient_download_error(evolution), "download_failed")
        }
        TransferError::Io { .. } => (true, "download_failed"),
        TransferError::UnknownOutcome { .. } => (false, "download_failed"),
    }
}

fn download_error_category(error: &TransferError) -> &'static str {
    match error {
        TransferError::Evolution(evolution) => evolution_error_category(evolution),
        TransferError::Io { .. } => "io",
        TransferError::UnknownOutcome { .. } => "unknown_outcome",
    }
}

fn evolution_error_category(error: &EvolutionError) -> &'static str {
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

fn valid_media_kind(kind: &str) -> bool {
    MEDIA_KINDS.contains(&kind)
}

fn parse_media_kind(kind: Option<&str>) -> Option<MediaKind> {
    match kind? {
        "image" => Some(MediaKind::Image),
        "audio" => Some(MediaKind::Audio),
        "video" => Some(MediaKind::Video),
        "sticker" => Some(MediaKind::Sticker),
        "document" => Some(MediaKind::Document),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_disk_bytes_reads_the_filesystem() {
        let free = available_disk_bytes(&std::env::temp_dir()).expect("df reports free space");
        assert!(free > 0);
    }

    #[test]
    fn media_download_time_constants_are_milliseconds() {
        assert_eq!(DOWNLOAD_LEASE_MS, 1_800_000);
        assert_eq!(RETRY_BASE_MS, 60_000);
        assert_eq!(RETRY_CAP_MS, 21_600_000);
        assert_eq!(RETRY_WINDOW_MS, 86_400_000);
        assert_eq!(MAX_IDLE_RESCAN_MS, 60_000);
    }

    #[test]
    fn retry_delay_grows_and_caps() {
        assert_eq!(retry_delay_ms(0), 60_000);
        assert_eq!(retry_delay_ms(1), 120_000);
        assert_eq!(retry_delay_ms(2), 240_000);
        assert_eq!(retry_delay_ms(20), RETRY_CAP_MS);
    }

    #[test]
    fn retry_window_is_twenty_four_hours_from_arrival() {
        let created = 1_700_000_000_000;
        assert_eq!(next_retry_at(created, 0, created), Some(created + 60_000));
        assert_eq!(
            next_retry_at(created, 0, created + RETRY_BASE_MS - 1),
            Some(created + RETRY_BASE_MS - 1 + RETRY_BASE_MS)
        );
        assert_eq!(
            next_retry_at(created, 0, created + RETRY_WINDOW_MS - RETRY_BASE_MS),
            None
        );
        assert_eq!(next_retry_at(created, 0, created + RETRY_WINDOW_MS), None);
        assert_eq!(
            next_retry_at(created, 0, created + RETRY_WINDOW_MS - RETRY_BASE_MS - 1),
            Some(created + RETRY_WINDOW_MS - 1)
        );
    }

    #[test]
    fn retry_attempts_have_a_finite_ceiling() {
        let created = 1_700_000_000_000;
        let limit = u32::try_from(MAX_DOWNLOAD_ATTEMPTS).expect("limit fits");
        assert_eq!(next_retry_at(created, limit - 1, created), None);
        assert_eq!(
            next_retry_at(created, limit - 2, created),
            Some(created + RETRY_CAP_MS)
        );
    }
}
