use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_media::{MediaError, MediaStore};
use poph_store::{Page, Store};
use poph_types::metrics::{MediaMetrics, MediaOutcome, MediaUploadSource};

use crate::state::ServerState;

pub const SYNC_INTERVAL: Duration = Duration::from_secs(300);
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(3600);
pub const PENDING_BATCH: usize = 50;
pub const PENDING_SCAN_LIMIT: u32 = 1000;
pub const ORPHAN_AGE_SECONDS: i64 = 3600;
const ORG_PAGE_LIMIT: u32 = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaSyncReport {
    pub pending: usize,
    pub uploaded: usize,
    pub upload_failures: usize,
    pub deleted: usize,
    pub invalid_keys: usize,
    pub store_errors: usize,
}

pub fn start(state: &ServerState) -> Option<tokio::task::JoinHandle<()>> {
    if !state.media().is_s3() {
        return None;
    }
    let state = state.clone();
    Some(tokio::spawn(async move {
        let mut upload = tokio::time::interval(SYNC_INTERVAL);
        upload.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut sweep =
            tokio::time::interval_at(tokio::time::Instant::now() + SWEEP_INTERVAL, SWEEP_INTERVAL);
        sweep.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = upload.tick() => {
                    upload_pass(&state).await;
                }
                _ = sweep.tick() => {
                    sweep_pass(&state, unix_now()).await;
                }
            }
        }
    }))
}

pub async fn upload_pass(state: &ServerState) -> MediaSyncReport {
    let store = Arc::clone(&state.store);
    let media = state.media();
    let metrics = state.metrics.media.clone();
    let blobs = state.config.blobs();
    let now = state.store.now();
    let report = sync_pending(&store, &media, &metrics, &blobs, now).await;
    tracing::info!(
        target: "poph_server::media_sync",
        pending_rows = report.pending,
        uploaded = report.uploaded,
        upload_failures = report.upload_failures,
        store_errors = report.store_errors,
        outcome = "upload_pass",
        "media upload pass finished"
    );
    report
}

pub async fn sweep_pass(state: &ServerState, now: i64) -> MediaSyncReport {
    let store = Arc::clone(&state.store);
    let media = state.media();
    let metrics = state.metrics.media.clone();
    let report = sweep_orphans(&store, &media, &metrics, now).await;
    tracing::info!(
        target: "poph_server::media_sync",
        deleted_objects = report.deleted,
        store_errors = report.store_errors,
        outcome = "sweep_pass",
        "media orphan sweep finished"
    );
    report
}

pub async fn sync_pending(
    store: &Store,
    media: &MediaStore,
    metrics: &MediaMetrics,
    blobs: &Path,
    now: i64,
) -> MediaSyncReport {
    let mut report = MediaSyncReport::default();
    if !media.is_s3() {
        return report;
    }
    let pending = match store
        .messages()
        .pending_attachment_uploads(PENDING_SCAN_LIMIT)
    {
        Ok(pending) => pending,
        Err(error) => {
            report.store_errors += 1;
            tracing::error!(
                target: "poph_server::media_sync",
                outcome = "pending_query",
                reason = %error,
                "could not list pending attachment uploads"
            );
            return report;
        }
    };
    report.pending = pending.len();
    let mut remaining = pending.len() as i64;
    metrics.set_pending_uploads(remaining);
    if !media.available()
        && let Err(error) = media.refresh_availability().await
    {
        report.store_errors += 1;
        tracing::warn!(
            target: "poph_server::media_sync",
            outcome = media_error_category(&error),
            "media store unavailable; pending uploads are retried in the next pass"
        );
        return report;
    }
    for (org, id, sha, mime, blob_path) in pending.into_iter().take(PENDING_BATCH) {
        let Some(path) = local_blob_path(blobs, &blob_path) else {
            report.upload_failures += 1;
            metrics.upload(MediaUploadSource::Reconciler, MediaOutcome::Error);
            tracing::warn!(
                target: "poph_server::media_sync",
                org = %org,
                attachment_id = %id,
                outcome = "invalid_path",
                "pending attachment has an invalid local path"
            );
            continue;
        };
        let bytes = match read_local_blob(path).await {
            Ok(bytes) => bytes,
            Err(()) => {
                report.upload_failures += 1;
                metrics.upload(MediaUploadSource::Reconciler, MediaOutcome::Error);
                tracing::warn!(
                    target: "poph_server::media_sync",
                    org = %org,
                    attachment_id = %id,
                    outcome = "local_copy_missing",
                    "pending attachment local copy is not available"
                );
                continue;
            }
        };
        let started = Instant::now();
        match media.put(org, &sha, &mime, &bytes).await {
            Ok(()) => {
                if let Err(error) = store.messages().mark_attachment_stored(org, id, now) {
                    report.store_errors += 1;
                    tracing::error!(
                        target: "poph_server::media_sync",
                        org = %org,
                        attachment_id = %id,
                        outcome = "mark_stored",
                        reason = %error,
                        "could not mark the attachment as stored; the pass stops"
                    );
                    break;
                }
                report.uploaded += 1;
                remaining -= 1;
                metrics.set_pending_uploads(remaining);
                metrics.upload(MediaUploadSource::Reconciler, MediaOutcome::Ok);
                tracing::info!(
                    target: "poph_server::media_sync",
                    org = %org,
                    attachment_id = %id,
                    size_bytes = bytes.len(),
                    mime = %mime,
                    outcome = "ok",
                    latency_ms = duration_ms(started),
                    "pending attachment uploaded to the media store"
                );
            }
            Err(error) => {
                report.upload_failures += 1;
                report.store_errors += 1;
                metrics.upload(MediaUploadSource::Reconciler, MediaOutcome::Error);
                tracing::warn!(
                    target: "poph_server::media_sync",
                    org = %org,
                    attachment_id = %id,
                    size_bytes = bytes.len(),
                    mime = %mime,
                    outcome = media_error_category(&error),
                    latency_ms = duration_ms(started),
                    "media store upload failed; the pass stops and retries later"
                );
                break;
            }
        }
    }
    let observed = store
        .messages()
        .pending_attachment_uploads(PENDING_SCAN_LIMIT)
        .map(|rows| i64::try_from(rows.len()).unwrap_or(i64::MAX))
        .unwrap_or(remaining)
        .min(i64::from(PENDING_SCAN_LIMIT));
    metrics.set_pending_uploads(observed);
    report
}

pub async fn sweep_orphans(
    store: &Store,
    media: &MediaStore,
    _metrics: &MediaMetrics,
    now: i64,
) -> MediaSyncReport {
    let mut report = MediaSyncReport::default();
    if !media.is_s3() {
        return report;
    }
    if !media.available()
        && let Err(error) = media.refresh_availability().await
    {
        report.store_errors += 1;
        tracing::warn!(
            target: "poph_server::media_sync",
            outcome = media_error_category(&error),
            "media store unavailable; the orphan sweep stops"
        );
        return report;
    }
    let mut after = None;
    loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                report.store_errors += 1;
                tracing::error!(
                    target: "poph_server::media_sync",
                    outcome = "org_list",
                    reason = %error,
                    "could not list organizations for the media sweep"
                );
                return report;
            }
        };
        if page.is_empty() {
            break;
        }
        let count = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            let hashes = match store.messages().attachment_hashes(org.id) {
                Ok(hashes) => hashes,
                Err(error) => {
                    report.store_errors += 1;
                    tracing::error!(
                        target: "poph_server::media_sync",
                        org = %org.id,
                        outcome = "hash_query",
                        reason = %error,
                        "could not list attachment hashes; the sweep stops"
                    );
                    return report;
                }
            };
            let objects = match media.list(org.id).await {
                Ok(objects) => objects,
                Err(error) => {
                    report.store_errors += 1;
                    tracing::warn!(
                        target: "poph_server::media_sync",
                        org = %org.id,
                        outcome = media_error_category(&error),
                        "could not list attachments in the media store; the sweep stops"
                    );
                    return report;
                }
            };
            for object in objects {
                if !is_content_hash(&object.hash) {
                    report.invalid_keys += 1;
                    tracing::warn!(
                        target: "poph_server::media_sync",
                        org = %org.id,
                        outcome = "invalid_key",
                        "orphan candidate key is not a content hash; it was skipped"
                    );
                    continue;
                }
                if hashes.contains(&object.hash) {
                    continue;
                }
                let Some(modified) = object
                    .last_modified
                    .as_deref()
                    .and_then(parse_iso8601_seconds)
                else {
                    continue;
                };
                if now.saturating_sub(modified) <= ORPHAN_AGE_SECONDS {
                    continue;
                }
                match media.delete(org.id, &object.hash).await {
                    Ok(()) => {
                        report.deleted += 1;
                        tracing::info!(
                            target: "poph_server::media_sync",
                            org = %org.id,
                            outcome = "deleted",
                            "orphan attachment object deleted"
                        );
                    }
                    Err(error) => {
                        report.store_errors += 1;
                        tracing::warn!(
                            target: "poph_server::media_sync",
                            org = %org.id,
                            outcome = media_error_category(&error),
                            "could not delete an orphan attachment object; the sweep stops"
                        );
                        return report;
                    }
                }
            }
        }
        if count < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
    report
}

fn is_content_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn local_blob_path(blobs: &Path, blob_path: &str) -> Option<PathBuf> {
    let relative = Path::new(blob_path);
    let safe = !blob_path.trim().is_empty()
        && !relative.is_absolute()
        && relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    safe.then(|| blobs.join(relative))
}

async fn read_local_blob(path: PathBuf) -> Result<Vec<u8>, ()> {
    tokio::task::spawn_blocking(move || std::fs::read(path))
        .await
        .ok()
        .and_then(|result| result.ok())
        .ok_or(())
}

fn duration_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn media_error_category(error: &MediaError) -> &'static str {
    match error {
        MediaError::Configuration { .. } => "configuration",
        MediaError::MissingEnvironment { .. } => "configuration",
        MediaError::InvalidKey => "invalid_key",
        MediaError::NotFound => "not_found",
        MediaError::TooLarge => "too_large",
        MediaError::Unavailable { .. } => "unavailable",
        MediaError::Remote { .. } => "remote",
        MediaError::Protocol { .. } => "protocol",
    }
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

pub fn parse_iso8601_seconds(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let hour: i64 = text.get(11..13)?.parse().ok()?;
    let minute: i64 = text.get(14..16)?.parse().ok()?;
    let second: i64 = text.get(17..19)?.parse().ok()?;
    let rest = &text[19..];
    let rest = if let Some(rest) = rest.strip_prefix('.') {
        let end = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        &rest[end..]
    } else {
        rest
    };
    if !matches!(rest, "Z" | "z" | "+00:00" | "-00:00") {
        return None;
    }
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_timestamps_convert_to_unix_seconds() {
        assert_eq!(parse_iso8601_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_iso8601_seconds("2024-10-13T13:34:11.000Z"),
            Some(1_728_826_451)
        );
        assert_eq!(
            parse_iso8601_seconds("2020-12-01T20:43:11.794Z"),
            Some(1_606_855_391)
        );
        assert_eq!(
            parse_iso8601_seconds("2020-12-01T20:43:11+00:00"),
            Some(1_606_855_391)
        );
        assert_eq!(parse_iso8601_seconds("2020-12-01T20:43:11+03:00"), None);
        assert_eq!(parse_iso8601_seconds("not a date"), None);
        assert_eq!(parse_iso8601_seconds(""), None);
    }
}
