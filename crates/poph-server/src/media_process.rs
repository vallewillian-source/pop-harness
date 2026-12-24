use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use poph_core::transcription::{TranscriptionError, format_for_mime};
use poph_files::FileConfig;
use poph_files::blob;
use poph_files::error::FileError;
use poph_files::extraction::{
    DEFAULT_CHARACTER_LIMIT, MAX_EXTRACTION_INPUT_BYTES, extract_with_reason,
};
use poph_store::{
    AttachmentRecord, MediaLease, MediaWorkKind, Page, ReadingOutcome, TranscriptionOutcome,
};
use poph_types::OrgId;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::task::JoinSet;

use crate::state::ServerState;

pub const MEDIA_PROCESS_LEASE_MS: i64 = 30 * 60 * 1000;
pub const MAX_CONCURRENT_READINGS: usize = 4;
pub const MAX_CONCURRENT_TRANSCRIPTIONS: usize = 4;
pub const PENDING_SCAN_LIMIT: u32 = 100;
pub const ORG_PAGE_LIMIT: u32 = 200;
pub const MAX_IDLE_RESCAN_MS: u64 = 60_000;
pub const TRANSCRIPTION_MAX_ATTEMPTS: u32 = 3;
pub const TRANSCRIPTION_RETRY_BASE_MS: u64 = 250;
pub const DEFAULT_MAX_SECONDS: u64 = 120;

static WORKER_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct MediaProcess {
    stop: Option<oneshot::Sender<()>>,
    join: tokio::task::JoinHandle<()>,
}

impl MediaProcess {
    pub async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.join.await;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessPassReport {
    pub reserved: usize,
    pub readings: usize,
    pub transcriptions: usize,
    pub completed: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobOutcome {
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, Default)]
struct SpawnCounts {
    total: usize,
    readings: usize,
    transcriptions: usize,
}

fn worker_name() -> String {
    let counter = WORKER_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("media-process-{}-{}-{counter}", std::process::id(), nanos)
}

pub fn start(state: &ServerState) -> MediaProcess {
    let state = state.clone();
    let owner = worker_name();
    let (stop_tx, mut stop_rx) = oneshot::channel();
    let join = tokio::spawn(async move {
        let wake = state.media_process_wake();
        let reading_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_READINGS));
        let transcription_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSCRIPTIONS));
        let mut jobs: JoinSet<JobOutcome> = JoinSet::new();
        loop {
            reserve_and_spawn(
                &state,
                &mut jobs,
                &reading_slots,
                &transcription_slots,
                &owner,
            );
            let timer = tokio::time::sleep(Duration::from_millis(MAX_IDLE_RESCAN_MS));
            tokio::select! {
                _ = &mut stop_rx => {
                    jobs.abort_all();
                    while jobs.join_next().await.is_some() {}
                    release_worker_leases(&state, &owner);
                    break;
                }
                _ = wake.notified() => {}
                _ = timer => {}
                Some(joined) = jobs.join_next(), if !jobs.is_empty() => {
                    if let Err(error) = joined {
                        tracing::warn!(
                            target: "poph_server::media_process",
                            reason = %error,
                            "media processing task ended unexpectedly"
                        );
                    }
                }
            }
        }
    });
    MediaProcess {
        stop: Some(stop_tx),
        join,
    }
}

pub async fn run_pass(state: &ServerState) -> ProcessPassReport {
    let owner = worker_name();
    let reading_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_READINGS));
    let transcription_slots = Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSCRIPTIONS));
    let mut jobs: JoinSet<JobOutcome> = JoinSet::new();
    let mut report = ProcessPassReport::default();
    loop {
        let counts = reserve_and_spawn(
            state,
            &mut jobs,
            &reading_slots,
            &transcription_slots,
            &owner,
        );
        report.reserved += counts.total;
        report.readings += counts.readings;
        report.transcriptions += counts.transcriptions;
        if counts.total == 0 && jobs.is_empty() {
            break;
        }
        while let Some(joined) = jobs.join_next().await {
            match joined {
                Ok(JobOutcome::Completed) => report.completed += 1,
                Ok(JobOutcome::Failed) => report.failed += 1,
                Err(error) => {
                    report.failed += 1;
                    tracing::warn!(
                        target: "poph_server::media_process",
                        reason = %error,
                        "media processing task ended unexpectedly"
                    );
                }
            }
        }
    }
    report
}

fn reserve_and_spawn(
    state: &ServerState,
    jobs: &mut JoinSet<JobOutcome>,
    reading_slots: &Arc<Semaphore>,
    transcription_slots: &Arc<Semaphore>,
    worker: &str,
) -> SpawnCounts {
    let mut counts = SpawnCounts::default();
    let store = Arc::clone(&state.store);
    let mut after = None;
    loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::media_process",
                    reason = %error,
                    "could not list organizations for media processing"
                );
                return counts;
            }
        };
        if page.is_empty() {
            break;
        }
        let count = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            let now = store.now();
            if let Ok(reclaimed) = store.media().reclaim_expired(org.id, now)
                && reclaimed > 0
            {
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org.id,
                    leases = reclaimed,
                    "expired media leases reclaimed"
                );
            }
            reserve_readings(state, org.id, now, jobs, reading_slots, worker, &mut counts);
            reserve_transcriptions(
                state,
                org.id,
                now,
                jobs,
                transcription_slots,
                worker,
                &mut counts,
            );
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
    counts
}

fn reserve_readings(
    state: &ServerState,
    org: OrgId,
    now: i64,
    jobs: &mut JoinSet<JobOutcome>,
    slots: &Arc<Semaphore>,
    worker: &str,
    counts: &mut SpawnCounts,
) {
    let pending = match state
        .store
        .media()
        .pending_readings(org, PENDING_SCAN_LIMIT, now)
    {
        Ok(pending) => pending,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                reason = %error,
                "could not list pending document readings"
            );
            return;
        }
    };
    for id in pending {
        let Ok(Some(record)) = state.store.media().attachment(org, id) else {
            continue;
        };
        if record.media_state != "ready"
            || record.kind != "document"
            || record.extraction_status != "pending"
        {
            continue;
        }
        let Ok(slot) = Arc::clone(slots).try_acquire_owned() else {
            continue;
        };
        let lease = match state.store.media().reserve(
            org,
            id,
            MediaWorkKind::Reading,
            worker,
            now.saturating_add(MEDIA_PROCESS_LEASE_MS),
        ) {
            Ok(Some(lease)) => lease,
            Ok(None) => {
                drop(slot);
                continue;
            }
            Err(error) => {
                drop(slot);
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org,
                    attachment_id = %id,
                    reason = %error,
                    "could not reserve a document reading"
                );
                continue;
            }
        };
        let task_state = state.clone();
        jobs.spawn(async move { process_reading(task_state, lease, slot).await });
        counts.total += 1;
        counts.readings += 1;
    }
}

fn reserve_transcriptions(
    state: &ServerState,
    org: OrgId,
    now: i64,
    jobs: &mut JoinSet<JobOutcome>,
    slots: &Arc<Semaphore>,
    worker: &str,
    counts: &mut SpawnCounts,
) {
    let pending = match state
        .store
        .media()
        .pending_transcriptions(org, PENDING_SCAN_LIMIT, now)
    {
        Ok(pending) => pending,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                reason = %error,
                "could not list pending audio transcriptions"
            );
            return;
        }
    };
    for id in pending {
        let Ok(Some(record)) = state.store.media().attachment(org, id) else {
            continue;
        };
        if record.media_state != "ready"
            || record.kind != "audio"
            || record.transcription_status != "pending"
        {
            continue;
        }
        let Ok(slot) = Arc::clone(slots).try_acquire_owned() else {
            continue;
        };
        let lease = match state.store.media().reserve(
            org,
            id,
            MediaWorkKind::Transcription,
            worker,
            now.saturating_add(MEDIA_PROCESS_LEASE_MS),
        ) {
            Ok(Some(lease)) => lease,
            Ok(None) => {
                drop(slot);
                continue;
            }
            Err(error) => {
                drop(slot);
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org,
                    attachment_id = %id,
                    reason = %error,
                    "could not reserve an audio transcription"
                );
                continue;
            }
        };
        let task_state = state.clone();
        jobs.spawn(async move { process_transcription(task_state, lease, slot).await });
        counts.total += 1;
        counts.transcriptions += 1;
    }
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
                    target: "poph_server::media_process",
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
                    target: "poph_server::media_process",
                    org = %org.id,
                    leases = released,
                    "media processing leases released at shutdown"
                ),
                Ok(_) => {}
                Err(error) => tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org.id,
                    reason = %error,
                    "could not release media processing leases at shutdown"
                ),
            }
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
}

async fn process_reading(
    state: ServerState,
    lease: MediaLease,
    _permit: OwnedSemaphorePermit,
) -> JobOutcome {
    let org = lease.org_id;
    let attachment_id = lease.attachment_id;
    let attachment = match state.store.media().attachment(org, attachment_id) {
        Ok(Some(attachment)) => attachment,
        Ok(None) => return JobOutcome::Failed,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                "could not read the reserved document attachment"
            );
            return JobOutcome::Failed;
        }
    };
    if attachment.media_state != "ready"
        || attachment.kind != "document"
        || attachment.extraction_status != "pending"
    {
        return JobOutcome::Completed;
    }
    let started = Instant::now();
    if attachment.dangerous {
        return finish_reading(
            &state,
            &lease,
            "failed",
            Some("dangerous"),
            false,
            None,
            started.elapsed().as_secs_f64(),
        );
    }
    if attachment.size_bytes > MAX_EXTRACTION_INPUT_BYTES {
        return finish_reading(
            &state,
            &lease,
            "failed",
            Some("too_large"),
            false,
            None,
            started.elapsed().as_secs_f64(),
        );
    }
    let bytes = match load_blob(&state, org, &attachment.sha256, MAX_EXTRACTION_INPUT_BYTES).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                "could not read the document blob for extraction"
            );
            return finish_reading(
                &state,
                &lease,
                "failed",
                Some("damaged"),
                false,
                None,
                started.elapsed().as_secs_f64(),
            );
        }
    };
    let format = document_format(&attachment);
    let config = read_file_config(&state.files);
    let result =
        tokio::task::spawn_blocking(move || extract_with_reason(&config, &format, &bytes)).await;
    let elapsed = started.elapsed().as_secs_f64();
    match result {
        Ok(Ok(extracted)) => {
            if extracted.text.trim().is_empty() || extracted.characters == 0 {
                let reason = extracted
                    .extraction_reason
                    .as_deref()
                    .and_then(static_extraction_reason)
                    .unwrap_or("no_text");
                finish_reading(
                    &state,
                    &lease,
                    "failed",
                    Some(reason),
                    extracted.extraction_truncated,
                    None,
                    elapsed,
                )
            } else {
                finish_reading(
                    &state,
                    &lease,
                    "ok",
                    None,
                    extracted.extraction_truncated,
                    Some(extracted.text),
                    elapsed,
                )
            }
        }
        Ok(Err(failure)) => {
            let reason = static_extraction_reason(failure.reason_code()).unwrap_or("damaged");
            finish_reading(&state, &lease, "failed", Some(reason), false, None, elapsed)
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                "the document extraction task ended unexpectedly"
            );
            finish_reading(
                &state,
                &lease,
                "failed",
                Some("damaged"),
                false,
                None,
                elapsed,
            )
        }
    }
}

fn finish_reading(
    state: &ServerState,
    lease: &MediaLease,
    status: &'static str,
    reason: Option<&'static str>,
    truncated: bool,
    text: Option<String>,
    elapsed_seconds: f64,
) -> JobOutcome {
    let outcome = ReadingOutcome {
        status: status.to_owned(),
        reason: reason.map(str::to_owned),
        truncated,
        text,
    };
    match state.store.media().complete_reading(lease, outcome) {
        Ok(()) => {
            let metrics = &state.metrics.media;
            metrics.reading(status);
            if let Some(reason) = reason {
                metrics.reading_failure(reason);
            }
            metrics.reading_duration(elapsed_seconds);
            JobOutcome::Completed
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %lease.org_id,
                attachment_id = %lease.attachment_id,
                status,
                reason = %error,
                "could not complete the document reading"
            );
            JobOutcome::Failed
        }
    }
}

async fn process_transcription(
    state: ServerState,
    lease: MediaLease,
    _permit: OwnedSemaphorePermit,
) -> JobOutcome {
    let org = lease.org_id;
    let attachment_id = lease.attachment_id;
    let attachment = match state.store.media().attachment(org, attachment_id) {
        Ok(Some(attachment)) => attachment,
        Ok(None) => return JobOutcome::Failed,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                attachment_id = %attachment_id,
                reason = %error,
                "could not read the reserved audio attachment"
            );
            return JobOutcome::Failed;
        }
    };
    if attachment.media_state != "ready"
        || attachment.kind != "audio"
        || attachment.transcription_status != "pending"
    {
        return JobOutcome::Completed;
    }
    let client = state.transcription_client();
    let max_seconds = state
        .config
        .transcription
        .as_ref()
        .map_or(DEFAULT_MAX_SECONDS, |config| u64::from(config.max_seconds));
    let mut bytes: Option<Vec<u8>> = None;
    let mut measured_duration_ms: Option<i64> = None;
    if attachment.size_bytes > 0
        && attachment.size_bytes <= MAX_EXTRACTION_INPUT_BYTES
        && attachment.sha256.len() == 64
    {
        match load_blob(&state, org, &attachment.sha256, MAX_EXTRACTION_INPUT_BYTES).await {
            Ok(loaded) => {
                let format = audio_reader_format(&attachment);
                let config = read_file_config(&state.files);
                let measured = tokio::task::spawn_blocking(move || {
                    let extracted = extract_with_reason(&config, &format, &loaded);
                    (loaded, extracted.ok().and_then(|item| item.duration_ms))
                })
                .await;
                match measured {
                    Ok((loaded, duration)) => {
                        measured_duration_ms = duration.and_then(|value| i64::try_from(value).ok());
                        bytes = Some(loaded);
                    }
                    Err(error) => {
                        tracing::warn!(
                            target: "poph_server::media_process",
                            org = %org,
                            attachment_id = %attachment_id,
                            reason = %error,
                            "the audio duration measurement task ended unexpectedly"
                        );
                    }
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org,
                    attachment_id = %attachment_id,
                    reason = %error,
                    "could not read the audio blob for duration measurement"
                );
            }
        }
    }
    let Some(client) = client else {
        return finish_transcription(
            &state,
            &lease,
            transcription_outcome("disabled", None, None, None, None),
            measured_duration_ms,
        );
    };
    let effective_duration = measured_duration_ms.or(attachment.duration_ms);
    let Some(duration_ms) = effective_duration else {
        return finish_transcription(
            &state,
            &lease,
            transcription_outcome("none", None, None, None, None),
            measured_duration_ms,
        );
    };
    let audio_seconds = rounded_seconds(duration_ms);
    if audio_seconds > max_seconds {
        return finish_transcription(
            &state,
            &lease,
            transcription_outcome("too_long", None, None, None, None),
            measured_duration_ms,
        );
    }
    let Some(stt_mime) = stt_mime(&attachment) else {
        return finish_transcription(
            &state,
            &lease,
            transcription_outcome("unsupported", None, None, None, None),
            measured_duration_ms,
        );
    };
    let audio_bytes = match bytes {
        Some(bytes) => bytes,
        None => match load_blob(&state, org, &attachment.sha256, state.media_limit()).await {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org,
                    attachment_id = %attachment_id,
                    reason = %error,
                    "could not read the audio blob for transcription"
                );
                state.metrics.media.transcription_failure("blob");
                return finish_transcription(
                    &state,
                    &lease,
                    transcription_outcome("failed", None, None, None, None),
                    measured_duration_ms,
                );
            }
        },
    };
    let model = client.model().to_owned();
    let started = Instant::now();
    let mut attempt = 1u32;
    let result = loop {
        match client.transcribe(&audio_bytes, &stt_mime).await {
            Ok(transcription) => break Ok(transcription),
            Err(error) if error.is_retryable() && attempt < TRANSCRIPTION_MAX_ATTEMPTS => {
                let label = transcription_failure_label(&error);
                state.metrics.media.transcription_failure(label);
                tracing::warn!(
                    target: "poph_server::media_process",
                    org = %org,
                    attachment_id = %attachment_id,
                    attempt,
                    reason = label,
                    "transcription attempt failed; retrying"
                );
                tokio::time::sleep(retry_delay(attempt)).await;
                attempt += 1;
            }
            Err(error) => break Err(error),
        }
    };
    state
        .metrics
        .media
        .transcription_duration(started.elapsed().as_secs_f64());
    state
        .metrics
        .media
        .transcription_audio_seconds(audio_seconds);
    match result {
        Ok(transcription) => {
            if let Some(cost) = transcription.cost_micros {
                state.metrics.media.transcription_cost_micros(cost);
            }
            let cost_micros = transcription
                .cost_micros
                .map(|cost| i64::try_from(cost).unwrap_or(i64::MAX));
            let trimmed = transcription.text.trim();
            if trimmed.is_empty() {
                finish_transcription(
                    &state,
                    &lease,
                    transcription_outcome(
                        "empty",
                        None,
                        transcription.language,
                        Some(model),
                        cost_micros,
                    ),
                    measured_duration_ms,
                )
            } else {
                finish_transcription(
                    &state,
                    &lease,
                    transcription_outcome(
                        "ok",
                        Some(trimmed.to_owned()),
                        transcription.language,
                        Some(model),
                        cost_micros,
                    ),
                    measured_duration_ms,
                )
            }
        }
        Err(error) => {
            let label = transcription_failure_label(&error);
            state.metrics.media.transcription_failure(label);
            let status = match error {
                TranscriptionError::UnsupportedFormat(_) => "unsupported",
                _ => "failed",
            };
            tracing::warn!(
                target: "poph_server::media_process",
                org = %org,
                attachment_id = %attachment_id,
                reason = label,
                retryable = error.is_retryable(),
                attempts = attempt,
                "audio transcription failed"
            );
            finish_transcription(
                &state,
                &lease,
                transcription_outcome(status, None, None, None, None),
                measured_duration_ms,
            )
        }
    }
}

fn transcription_outcome(
    status: &'static str,
    text: Option<String>,
    language: Option<String>,
    model: Option<String>,
    cost_micros: Option<i64>,
) -> TranscriptionOutcome {
    TranscriptionOutcome {
        status: status.to_owned(),
        text,
        language,
        model,
        cost_micros,
    }
}

fn finish_transcription(
    state: &ServerState,
    lease: &MediaLease,
    outcome: TranscriptionOutcome,
    measured_duration_ms: Option<i64>,
) -> JobOutcome {
    let status = static_transcription_status(&outcome.status).unwrap_or("failed");
    match state
        .store
        .media()
        .complete_audio_transcription(lease, outcome, measured_duration_ms)
    {
        Ok(()) => {
            state.metrics.media.transcription(status);
            JobOutcome::Completed
        }
        Err(error) => {
            tracing::warn!(
                target: "poph_server::media_process",
                org = %lease.org_id,
                attachment_id = %lease.attachment_id,
                status,
                reason = %error,
                "could not complete the audio transcription"
            );
            JobOutcome::Failed
        }
    }
}

fn static_transcription_status(status: &str) -> Option<&'static str> {
    match status {
        "ok" => Some("ok"),
        "empty" => Some("empty"),
        "failed" => Some("failed"),
        "too_long" => Some("too_long"),
        "unsupported" => Some("unsupported"),
        "disabled" => Some("disabled"),
        "none" => Some("none"),
        _ => None,
    }
}

async fn load_blob(
    state: &ServerState,
    org: OrgId,
    sha256: &str,
    limit: u64,
) -> Result<Vec<u8>, FileError> {
    let folder = state.files.blob_folder.clone();
    let sha256 = sha256.to_owned();
    tokio::task::spawn_blocking(move || blob::read(&folder, org, &sha256, limit))
        .await
        .map_err(|_| FileError::Reading("the blob read task ended unexpectedly".to_owned()))?
}

fn read_file_config(files: &FileConfig) -> FileConfig {
    let mut config = files.clone();
    config.character_limit = DEFAULT_CHARACTER_LIMIT;
    config
}

fn rounded_seconds(duration_ms: i64) -> u64 {
    let millis = duration_ms.max(0) as u64;
    millis.saturating_add(500) / 1_000
}

fn retry_delay(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(4);
    Duration::from_millis(TRANSCRIPTION_RETRY_BASE_MS.saturating_mul(1u64 << shift))
}

fn transcription_failure_label(error: &TranscriptionError) -> &'static str {
    match error {
        TranscriptionError::Rejected { status: 429, .. } => "rate_limited",
        TranscriptionError::Rejected { status, .. } if (500..=599).contains(status) => {
            "server_error"
        }
        TranscriptionError::Rejected { .. } => "rejected",
        TranscriptionError::TimedOut { .. } => "timeout",
        TranscriptionError::Network(_) => "network",
        TranscriptionError::InvalidResponse(_) => "invalid_response",
        TranscriptionError::Configuration(_) => "configuration",
        TranscriptionError::UnsupportedFormat(_) => "unsupported_format",
    }
}

fn extension_of(name: &str) -> Option<String> {
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (_, extension) = stem.rsplit_once('.')?;
    let extension = extension.trim().to_ascii_lowercase();
    (!extension.is_empty()).then_some(extension)
}

fn stt_mime(attachment: &AttachmentRecord) -> Option<String> {
    if format_for_mime(&attachment.mime).is_some() {
        return Some(attachment.mime.clone());
    }
    let extension = extension_of(&attachment.name)?;
    let canonical = match extension.as_str() {
        "ogg" | "oga" | "opus" => "audio/ogg",
        "mp3" => "audio/mpeg",
        "m4a" | "mp4" => "audio/mp4",
        "aac" => "audio/aac",
        "wav" | "wave" => "audio/wav",
        "flac" => "audio/flac",
        "webm" => "audio/webm",
        _ => return None,
    };
    Some(canonical.to_owned())
}

fn audio_reader_format(attachment: &AttachmentRecord) -> String {
    if let Some(format) = format_for_mime(&attachment.mime) {
        return format.to_owned();
    }
    extension_of(&attachment.name).unwrap_or_else(|| "unknown".to_owned())
}

fn document_format(attachment: &AttachmentRecord) -> String {
    if let Some(extension) = extension_of(&attachment.name) {
        let normalized = match extension.as_str() {
            "htm" => "html",
            "yml" => "yaml",
            other => other,
        };
        if is_document_format(normalized) {
            return normalized.to_owned();
        }
    }
    if let Some(format) = document_mime_format(&attachment.mime) {
        return format.to_owned();
    }
    extension_of(&attachment.name).unwrap_or_else(|| "unknown".to_owned())
}

fn is_document_format(format: &str) -> bool {
    matches!(
        format,
        "pdf"
            | "docx"
            | "pptx"
            | "xlsx"
            | "xls"
            | "odt"
            | "ods"
            | "odp"
            | "rtf"
            | "html"
            | "txt"
            | "md"
            | "markdown"
            | "csv"
            | "tsv"
            | "json"
            | "xml"
            | "yaml"
            | "log"
            | "ics"
            | "vcf"
            | "vcard"
            | "doc"
            | "ppt"
    )
}

fn document_mime_format(mime: &str) -> Option<&'static str> {
    let base = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match base.as_str() {
        "application/pdf" => Some("pdf"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.oasis.opendocument.text" => Some("odt"),
        "application/vnd.oasis.opendocument.spreadsheet" => Some("ods"),
        "application/vnd.oasis.opendocument.presentation" => Some("odp"),
        "application/rtf" | "text/rtf" => Some("rtf"),
        "text/html" => Some("html"),
        "text/markdown" => Some("md"),
        "text/csv" => Some("csv"),
        "text/tab-separated-values" => Some("tsv"),
        "application/json" => Some("json"),
        "text/xml" | "application/xml" => Some("xml"),
        "application/yaml" | "text/yaml" => Some("yaml"),
        "text/calendar" => Some("ics"),
        "text/vcard" | "text/x-vcard" => Some("vcf"),
        "text/plain" => Some("txt"),
        "application/msword" => Some("doc"),
        "application/vnd.ms-powerpoint" => Some("ppt"),
        _ => None,
    }
}

fn static_extraction_reason(code: &str) -> Option<&'static str> {
    match code {
        "password" => Some("password"),
        "damaged" => Some("damaged"),
        "timeout" => Some("timeout"),
        "too_large" => Some("too_large"),
        "no_text" => Some("no_text"),
        "unsupported" => Some("unsupported"),
        "dangerous" => Some("dangerous"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_seconds_matches_the_player_boundary() {
        assert_eq!(rounded_seconds(120_000), 120);
        assert_eq!(rounded_seconds(120_499), 120);
        assert_eq!(rounded_seconds(120_500), 121);
        assert_eq!(rounded_seconds(121_000), 121);
        assert_eq!(rounded_seconds(2_500), 3);
        assert_eq!(rounded_seconds(-10), 0);
    }

    #[test]
    fn mime_and_extension_choose_reading_and_stt_formats() {
        assert_eq!(document_mime_format("application/pdf"), Some("pdf"));
        assert_eq!(
            document_mime_format("text/plain; charset=utf-8"),
            Some("txt")
        );
        assert_eq!(document_mime_format("image/png"), None);
        assert_eq!(format_for_mime("audio/ogg; codecs=opus"), Some("ogg"));
        assert_eq!(format_for_mime("audio/amr"), None);
        assert!(is_document_format("odt"));
        assert!(is_document_format("doc"));
        assert!(!is_document_format("zip"));
    }

    #[test]
    fn retry_delay_grows_and_caps() {
        assert_eq!(retry_delay(1), Duration::from_millis(250));
        assert_eq!(retry_delay(2), Duration::from_millis(500));
        assert_eq!(retry_delay(9), Duration::from_millis(4_000));
    }
}
