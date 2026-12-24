use poph_types::{AttachmentId, DomainError, OrgId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::error::{StoreError, TransitionOutcome};
use crate::model::{
    AttachmentContext, AttachmentRecord, DownloadedMedia, MediaLease, MediaWorkKind,
    ReadingOutcome, TranscriptionOutcome,
};
use crate::repos::messages::{ATTACHMENT_COLUMNS, attachment_row, publishes_org_events};
use crate::repos::org_events::publish_message_updated;

const MEDIA_REASONS: [&str; 4] = ["expired", "too_large", "download_failed", "storage_low"];
const MEDIA_KINDS: [&str; 5] = ["image", "audio", "video", "sticker", "document"];
const READING_STATUSES: [&str; 3] = ["ok", "failed", "skipped"];
const EXTRACTION_REASONS: [&str; 7] = [
    "password",
    "damaged",
    "timeout",
    "too_large",
    "no_text",
    "unsupported",
    "dangerous",
];
const TRANSCRIPTION_STATUSES: [&str; 8] = [
    "none",
    "pending",
    "ok",
    "failed",
    "too_long",
    "unsupported",
    "disabled",
    "empty",
];
const TRANSCRIPTION_FAILURES: [&str; 5] =
    ["failed", "too_long", "unsupported", "disabled", "empty"];

pub const DOWNLOAD_RETRY_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
pub const DOWNLOAD_RETRY_BASE_MS: i64 = 60 * 1000;
pub const DOWNLOAD_RETRY_CAP_MS: i64 = 6 * 60 * 60 * 1000;
pub const DOWNLOAD_MAX_ATTEMPTS: i64 = 12;

pub fn download_retry_delay_ms(attempts_after: i64) -> i64 {
    let mut delay = DOWNLOAD_RETRY_BASE_MS;
    for _ in 1..attempts_after.clamp(1, 30) {
        delay = delay.saturating_mul(2).min(DOWNLOAD_RETRY_CAP_MS);
    }
    delay
}

pub fn next_download_retry_at(created_at: i64, attempts_after: i64, now: i64) -> Option<i64> {
    if !(1..DOWNLOAD_MAX_ATTEMPTS).contains(&attempts_after) {
        return None;
    }
    let next = now.saturating_add(download_retry_delay_ms(attempts_after));
    let deadline = created_at.saturating_add(DOWNLOAD_RETRY_WINDOW_MS);
    (next < deadline).then_some(next)
}

pub fn download_retry_allowed(created_at: i64, attempts_after: i64, now: i64, next: i64) -> bool {
    (1..DOWNLOAD_MAX_ATTEMPTS).contains(&attempts_after)
        && next > now
        && next < created_at.saturating_add(DOWNLOAD_RETRY_WINDOW_MS)
}

pub struct Media<'a>(pub(crate) &'a Store);

impl Media<'_> {
    pub fn attachment(
        &self,
        org: OrgId,
        id: AttachmentId,
    ) -> TransitionOutcome<Option<AttachmentRecord>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0
            .read(move |conn| attachment_by_id_in(conn, &text_org, &text_id))
    }

    pub fn attachment_context(
        &self,
        org: OrgId,
        id: AttachmentId,
    ) -> TransitionOutcome<Option<AttachmentContext>> {
        let text_org = org.to_string();
        let text_id = id.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT a.message_id, m.conversation_id, c.integration_id, c.channel,
                        c.external_peer, m.external_id, m.origin
                   FROM attachments a
                   JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
                   JOIN conversations c ON c.org_id = m.org_id AND c.id = m.conversation_id
                  WHERE a.org_id = ?1 AND a.id = ?2",
                params![&text_org, &text_id],
                |row| {
                    Ok(AttachmentContext {
                        message_id: crate::repos::column_id(row, 0)?,
                        conversation_id: crate::repos::column_id(row, 1)?,
                        integration_id: crate::repos::id_optional(row, 2)?,
                        channel: row.get(3)?,
                        external_peer: row.get(4)?,
                        message_external_id: row.get(5)?,
                        message_origin: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
        })
    }

    pub fn reserve(
        &self,
        org: OrgId,
        id: AttachmentId,
        kind: MediaWorkKind,
        worker: &str,
        lease_until: i64,
    ) -> TransitionOutcome<Option<MediaLease>> {
        if worker.trim().is_empty() {
            return Err(validation("worker", "the worker name cannot be empty"));
        }
        let clock = std::sync::Arc::clone(&self.0.clock);
        let text_org = org.to_string();
        let text_id = id.to_string();
        let worker = worker.to_owned();
        let eligibility = match kind {
            MediaWorkKind::Download => format!(
                "media_state = 'pending'
                 AND (download_next_attempt_at IS NULL OR download_next_attempt_at <= ?6)
                 AND download_attempts < {DOWNLOAD_MAX_ATTEMPTS}
                 AND created_at + {DOWNLOAD_RETRY_WINDOW_MS} > ?6"
            ),
            MediaWorkKind::Reading => {
                "media_state = 'ready' AND extraction_status = 'pending'".to_owned()
            }
            MediaWorkKind::Transcription => {
                "media_state = 'ready' AND kind = 'audio' AND transcription_status = 'pending'"
                    .to_owned()
            }
        };
        let sql = format!(
            "UPDATE attachments
                SET lease_kind = ?3, lease_owner = ?4, lease_until = ?5
              WHERE org_id = ?1 AND id = ?2
                AND (lease_kind IS NULL OR lease_until IS NULL OR lease_until <= ?6)
                AND {eligibility}"
        );
        self.0.write(move |conn| {
            let now = clock();
            if lease_until <= now {
                return Err(validation(
                    "lease_until",
                    "the lease must end after the current time",
                ));
            }
            let changed = conn
                .execute(
                    &sql,
                    params![
                        &text_org,
                        &text_id,
                        kind.as_text(),
                        &worker,
                        lease_until,
                        now
                    ],
                )
                .map_err(StoreError::from)?;
            Ok((changed == 1).then(|| MediaLease {
                org_id: org,
                attachment_id: id,
                kind,
                worker: worker.clone(),
                until: lease_until,
            }))
        })
    }

    pub fn release_leases_owned(&self, org: OrgId, owner: &str) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        let owner = owner.to_owned();
        self.0.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE attachments
                        SET lease_kind = NULL, lease_owner = NULL, lease_until = NULL
                      WHERE org_id = ?1 AND lease_owner = ?2 AND lease_kind IS NOT NULL",
                    params![&text_org, &owner],
                )
                .map_err(StoreError::from)?;
            Ok(changed as u64)
        })
    }

    pub fn next_download_deadline(&self, org: OrgId, now: i64) -> TransitionOutcome<Option<i64>> {
        let text_org = org.to_string();
        self.0.read(move |conn| {
            conn.query_row(
                "SELECT MIN(deadline) FROM (
                    SELECT download_next_attempt_at AS deadline
                      FROM attachments
                     WHERE org_id = ?1
                       AND media_state = 'pending'
                       AND download_next_attempt_at IS NOT NULL
                       AND download_next_attempt_at > ?2
                    UNION ALL
                    SELECT lease_until AS deadline
                      FROM attachments
                     WHERE org_id = ?1
                       AND media_state = 'pending'
                       AND lease_kind IS NOT NULL
                       AND lease_until IS NOT NULL
                       AND lease_until > ?2
                 )",
                params![&text_org, now],
                |row| row.get(0),
            )
            .map_err(StoreError::from)
        })
    }

    pub fn reclaim_expired(&self, org: OrgId, now: i64) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let changed = conn
                .execute(
                    "UPDATE attachments
                        SET lease_kind = NULL, lease_owner = NULL, lease_until = NULL
                      WHERE org_id = ?1
                        AND lease_kind IS NOT NULL
                        AND (lease_until IS NULL OR lease_until <= ?2)",
                    params![&text_org, now],
                )
                .map_err(StoreError::from)?;
            Ok(changed as u64)
        })
    }

    pub fn expire_exhausted_downloads(&self, org: OrgId, now: i64) -> TransitionOutcome<u64> {
        let text_org = org.to_string();
        self.0.write(move |conn| {
            let ids: Vec<String> = {
                let mut statement = conn.prepare(
                    "SELECT id FROM attachments
                      WHERE org_id = ?1
                        AND media_state = 'pending'
                        AND (download_attempts >= ?3 OR created_at + ?4 <= ?2)
                        AND (lease_kind IS NULL OR lease_until IS NULL OR lease_until <= ?2)",
                )?;
                let rows = statement.query_map(
                    params![
                        &text_org,
                        now,
                        DOWNLOAD_MAX_ATTEMPTS,
                        DOWNLOAD_RETRY_WINDOW_MS
                    ],
                    |row| row.get(0),
                )?;
                rows.collect::<rusqlite::Result<Vec<String>>>()?
            };
            let mut changed = 0u64;
            for id in ids {
                let updated = conn
                    .execute(
                        "UPDATE attachments
                            SET media_state = 'failed',
                                media_reason = 'download_failed',
                                download_next_attempt_at = NULL,
                                transcription_status = CASE
                                    WHEN transcription_status = 'pending' THEN 'none'
                                    ELSE transcription_status
                                END,
                                lease_kind = NULL,
                                lease_owner = NULL,
                                lease_until = NULL
                          WHERE org_id = ?1 AND id = ?2 AND media_state = 'pending'",
                        params![&text_org, &id],
                    )
                    .map_err(StoreError::from)?;
                if updated == 1 {
                    publish_update(conn, &text_org, &id, now)?;
                    changed += 1;
                }
            }
            Ok(changed)
        })
    }

    pub fn pending_downloads(
        &self,
        org: OrgId,
        limit: u32,
        now: i64,
    ) -> TransitionOutcome<Vec<AttachmentId>> {
        let text_org = org.to_string();
        let limit = i64::from(limit.min(1000));
        self.0.read(move |conn| {
            let mut statement = conn.prepare(
                "SELECT id
                   FROM attachments
                  WHERE org_id = ?1
                    AND media_state = 'pending'
                    AND (download_next_attempt_at IS NULL OR download_next_attempt_at <= ?2)
                    AND (lease_kind IS NULL OR lease_until IS NULL OR lease_until <= ?2)
                  ORDER BY created_at, id
                  LIMIT ?3",
            )?;
            let rows = statement.query_map(params![&text_org, now, limit], |row| {
                crate::repos::column_id(row, 0)
            })?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?);
            }
            Ok(ids)
        })
    }

    pub fn pending_readings(
        &self,
        org: OrgId,
        limit: u32,
        now: i64,
    ) -> TransitionOutcome<Vec<AttachmentId>> {
        pending_ids(
            self.0,
            org,
            limit,
            now,
            "media_state = 'ready' AND kind = 'document' AND extraction_status = 'pending'",
        )
    }

    pub fn pending_transcriptions(
        &self,
        org: OrgId,
        limit: u32,
        now: i64,
    ) -> TransitionOutcome<Vec<AttachmentId>> {
        pending_ids(
            self.0,
            org,
            limit,
            now,
            "media_state = 'ready' AND kind = 'audio' AND transcription_status = 'pending'",
        )
    }

    pub fn complete_download(
        &self,
        lease: &MediaLease,
        media: DownloadedMedia,
    ) -> TransitionOutcome<AttachmentRecord> {
        require_kind(lease, MediaWorkKind::Download)?;
        if !MEDIA_KINDS.contains(&media.kind.as_str()) {
            return Err(validation(
                "kind",
                "value outside the allowed media kinds list",
            ));
        }
        if media.mime.trim().is_empty() {
            return Err(validation("mime", "the media mime cannot be empty"));
        }
        if media.sha256.is_empty() || media.blob_path.is_empty() {
            return Err(validation(
                "sha256",
                "a ready attachment needs a content hash and a blob path",
            ));
        }
        if media.duration_ms.is_some_and(|duration| duration < 0) {
            return Err(validation("duration_ms", "the duration cannot be negative"));
        }
        let org = lease.org_id;
        let text_org = org.to_string();
        let text_id = lease.attachment_id.to_string();
        let worker = lease.worker.clone();
        let until = lease.until;
        let clock = std::sync::Arc::clone(&self.0.clock);
        self.0.write(move |conn| {
            let now = clock();
            let changed = conn
                .execute(
                    "UPDATE attachments
                        SET media_state = 'ready',
                            media_reason = NULL,
                            download_next_attempt_at = NULL,
                            name = COALESCE(?3, name),
                            mime = ?4,
                            size_bytes = ?5,
                            sha256 = ?6,
                            blob_path = ?7,
                            stored_at = ?8,
                            kind = ?9,
                            voice = ?10,
                            forwarded = ?11,
                            dangerous = ?12,
                            duration_ms = ?13,
                            transcription_status = CASE
                                WHEN ?9 = 'audio'
                                 AND transcription_status IN ('none', 'pending')
                                THEN 'pending'
                                WHEN ?9 <> 'audio'
                                 AND transcription_status = 'pending'
                                THEN 'none'
                                ELSE transcription_status
                            END,
                            lease_kind = NULL,
                            lease_owner = NULL,
                            lease_until = NULL
                      WHERE org_id = ?1 AND id = ?2
                        AND lease_kind = 'download'
                        AND lease_owner = ?14
                        AND lease_until = ?15
                        AND lease_until > ?16",
                    params![
                        &text_org,
                        &text_id,
                        media.name.as_deref(),
                        &media.mime,
                        i64::try_from(media.size_bytes).unwrap_or(i64::MAX),
                        &media.sha256,
                        &media.blob_path,
                        media.stored_at,
                        &media.kind,
                        media.voice,
                        media.forwarded,
                        media.dangerous,
                        media.duration_ms,
                        &worker,
                        until,
                        now
                    ],
                )
                .map_err(StoreError::from)?;
            if changed != 1 {
                return Err(lease_lost(conn, &text_org, &text_id));
            }
            publish_update(conn, &text_org, &text_id, now)?;
            let record = attachment_by_id_in(conn, &text_org, &text_id)?
                .ok_or_else(|| missing_attachment(&text_id))?;
            Ok(record)
        })
    }

    pub fn fail_download(
        &self,
        lease: &MediaLease,
        reason: &str,
        retry_at: Option<i64>,
    ) -> TransitionOutcome<()> {
        require_kind(lease, MediaWorkKind::Download)?;
        if !MEDIA_REASONS.contains(&reason) {
            return Err(validation(
                "media_reason",
                "value outside the allowed media reasons list",
            ));
        }
        let org = lease.org_id;
        let text_org = org.to_string();
        let text_id = lease.attachment_id.to_string();
        let worker = lease.worker.clone();
        let until = lease.until;
        let reason = reason.to_owned();
        let clock = std::sync::Arc::clone(&self.0.clock);
        self.0.write(move |conn| {
            let now = clock();
            let before: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT created_at, download_attempts
                       FROM attachments WHERE org_id = ?1 AND id = ?2",
                    params![&text_org, &text_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(StoreError::from)?;
            let Some((created_at, attempts_before)) = before else {
                return Err(missing_attachment(&text_id));
            };
            let attempts_after = attempts_before.saturating_add(1);
            let effective_retry = retry_at
                .filter(|next| download_retry_allowed(created_at, attempts_after, now, *next));
            let terminal_reason = if retry_at.is_some() {
                "download_failed".to_owned()
            } else {
                reason.clone()
            };
            let changed = match effective_retry {
                Some(next) => conn
                    .execute(
                        "UPDATE attachments
                            SET download_attempts = ?3,
                                download_next_attempt_at = ?4,
                                lease_kind = NULL,
                                lease_owner = NULL,
                                lease_until = NULL
                          WHERE org_id = ?1 AND id = ?2
                            AND media_state = 'pending'
                            AND lease_kind = 'download'
                            AND lease_owner = ?5
                            AND lease_until = ?6
                            AND lease_until > ?7",
                        params![
                            &text_org,
                            &text_id,
                            attempts_after,
                            next,
                            &worker,
                            until,
                            now
                        ],
                    )
                    .map_err(StoreError::from)?,
                None => conn
                    .execute(
                        "UPDATE attachments
                            SET download_attempts = ?3,
                                media_state = 'failed',
                                media_reason = ?4,
                                download_next_attempt_at = NULL,
                                transcription_status = CASE
                                    WHEN transcription_status = 'pending' THEN 'none'
                                    ELSE transcription_status
                                END,
                                lease_kind = NULL,
                                lease_owner = NULL,
                                lease_until = NULL
                          WHERE org_id = ?1 AND id = ?2
                            AND media_state = 'pending'
                            AND lease_kind = 'download'
                            AND lease_owner = ?5
                            AND lease_until = ?6
                            AND lease_until > ?7",
                        params![
                            &text_org,
                            &text_id,
                            attempts_after,
                            &terminal_reason,
                            &worker,
                            until,
                            now
                        ],
                    )
                    .map_err(StoreError::from)?,
            };
            if changed != 1 {
                return Err(lease_lost(conn, &text_org, &text_id));
            }
            if effective_retry.is_none() {
                publish_update(conn, &text_org, &text_id, now)?;
            }
            Ok(())
        })
    }

    pub fn record_rejected_download(
        &self,
        org: OrgId,
        id: AttachmentId,
        worker: &str,
        reason: &str,
    ) -> TransitionOutcome<()> {
        if !MEDIA_REASONS.contains(&reason) {
            return Err(validation(
                "media_reason",
                "value outside the allowed media reasons list",
            ));
        }
        let text_org = org.to_string();
        let text_id = id.to_string();
        let worker = worker.to_owned();
        let reason = reason.to_owned();
        let clock = std::sync::Arc::clone(&self.0.clock);
        self.0.write(move |conn| {
            let now = clock();
            let Some(record) = attachment_by_id_in(conn, &text_org, &text_id)? else {
                return Ok(());
            };
            if record.media_state != "pending" {
                return Ok(());
            }
            let other_active_lease = record.lease_kind.is_some()
                && record.lease_owner.as_deref() != Some(worker.as_str())
                && record.lease_until.is_some_and(|until| until > now);
            if other_active_lease {
                return Ok(());
            }
            let attempts_after = record.download_attempts.saturating_add(1);
            match next_download_retry_at(record.created_at, attempts_after, now) {
                Some(next) => {
                    conn.execute(
                        "UPDATE attachments
                            SET download_attempts = ?3,
                                download_next_attempt_at = ?4,
                                lease_kind = NULL,
                                lease_owner = NULL,
                                lease_until = NULL
                          WHERE org_id = ?1 AND id = ?2 AND media_state = 'pending'",
                        params![&text_org, &text_id, attempts_after, next],
                    )
                    .map_err(StoreError::from)?;
                }
                None => {
                    let terminal_reason = if reason == "expired" {
                        "expired"
                    } else {
                        "download_failed"
                    };
                    let changed = conn
                        .execute(
                            "UPDATE attachments
                                SET download_attempts = ?3,
                                    media_state = 'failed',
                                    media_reason = ?4,
                                    download_next_attempt_at = NULL,
                                    transcription_status = CASE
                                        WHEN transcription_status = 'pending' THEN 'none'
                                        ELSE transcription_status
                                    END,
                                    lease_kind = NULL,
                                    lease_owner = NULL,
                                    lease_until = NULL
                              WHERE org_id = ?1 AND id = ?2 AND media_state = 'pending'",
                            params![&text_org, &text_id, attempts_after, terminal_reason],
                        )
                        .map_err(StoreError::from)?;
                    if changed == 1 {
                        publish_update(conn, &text_org, &text_id, now)?;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn complete_reading(
        &self,
        lease: &MediaLease,
        outcome: ReadingOutcome,
    ) -> TransitionOutcome<()> {
        require_kind(lease, MediaWorkKind::Reading)?;
        if !READING_STATUSES.contains(&outcome.status.as_str()) {
            return Err(validation(
                "extraction_status",
                "value outside the allowed extraction statuses list",
            ));
        }
        if let Some(reason) = outcome.reason.as_deref()
            && !EXTRACTION_REASONS.contains(&reason)
        {
            return Err(validation(
                "extraction_reason",
                "value outside the allowed extraction reasons list",
            ));
        }
        let parameters = vec![
            value_text(&lease.org_id.to_string()),
            value_text(&lease.attachment_id.to_string()),
            value_text(&outcome.status),
            value_option(outcome.reason.as_deref()),
            rusqlite::types::Value::Integer(i64::from(outcome.truncated)),
            value_option(outcome.text.as_deref()),
            value_text(&lease.worker),
            rusqlite::types::Value::Integer(lease.until),
        ];
        self.finish_stage(
            lease,
            "UPDATE attachments
                SET extraction_status = ?3,
                    extraction_reason = ?4,
                    extraction_truncated = ?5,
                    extracted_text = ?6,
                    lease_kind = NULL,
                    lease_owner = NULL,
                    lease_until = NULL
              WHERE org_id = ?1 AND id = ?2
                AND lease_kind = 'reading'
                AND lease_owner = ?7
                AND lease_until = ?8
                AND lease_until > ?9",
            parameters,
        )
    }

    pub fn fail_reading(
        &self,
        lease: &MediaLease,
        reason: &str,
        truncated: bool,
    ) -> TransitionOutcome<()> {
        self.complete_reading(
            lease,
            ReadingOutcome {
                status: "failed".to_owned(),
                reason: Some(reason.to_owned()),
                truncated,
                text: None,
            },
        )
    }

    pub fn complete_transcription(
        &self,
        lease: &MediaLease,
        outcome: TranscriptionOutcome,
    ) -> TransitionOutcome<()> {
        require_kind(lease, MediaWorkKind::Transcription)?;
        if !TRANSCRIPTION_STATUSES.contains(&outcome.status.as_str()) {
            return Err(validation(
                "transcription_status",
                "value outside the allowed transcription statuses list",
            ));
        }
        if outcome.cost_micros.is_some_and(|cost| cost < 0) {
            return Err(validation(
                "transcription_cost_micros",
                "the cost cannot be negative",
            ));
        }
        let parameters = vec![
            value_text(&lease.org_id.to_string()),
            value_text(&lease.attachment_id.to_string()),
            value_text(&outcome.status),
            value_option(outcome.text.as_deref()),
            value_option(outcome.language.as_deref()),
            value_option(outcome.model.as_deref()),
            outcome.cost_micros.map_or(
                rusqlite::types::Value::Null,
                rusqlite::types::Value::Integer,
            ),
            value_text(&lease.worker),
            rusqlite::types::Value::Integer(lease.until),
        ];
        self.finish_stage(
            lease,
            "UPDATE attachments
                SET transcription_status = ?3,
                    transcription_text = ?4,
                    transcription_language = ?5,
                    transcription_model = ?6,
                    transcription_cost_micros = ?7,
                    lease_kind = NULL,
                    lease_owner = NULL,
                    lease_until = NULL
              WHERE org_id = ?1 AND id = ?2
                AND lease_kind = 'transcription'
                AND lease_owner = ?8
                AND lease_until = ?9
                AND lease_until > ?10",
            parameters,
        )
    }

    pub fn complete_audio_transcription(
        &self,
        lease: &MediaLease,
        outcome: TranscriptionOutcome,
        measured_duration_ms: Option<i64>,
    ) -> TransitionOutcome<()> {
        require_kind(lease, MediaWorkKind::Transcription)?;
        if !TRANSCRIPTION_STATUSES.contains(&outcome.status.as_str()) {
            return Err(validation(
                "transcription_status",
                "value outside the allowed transcription statuses list",
            ));
        }
        if outcome.cost_micros.is_some_and(|cost| cost < 0) {
            return Err(validation(
                "transcription_cost_micros",
                "the cost cannot be negative",
            ));
        }
        if measured_duration_ms.is_some_and(|duration| duration < 0) {
            return Err(validation(
                "duration_ms",
                "the measured duration cannot be negative",
            ));
        }
        let parameters = vec![
            value_text(&lease.org_id.to_string()),
            value_text(&lease.attachment_id.to_string()),
            value_text(&outcome.status),
            value_option(outcome.text.as_deref()),
            value_option(outcome.language.as_deref()),
            value_option(outcome.model.as_deref()),
            outcome.cost_micros.map_or(
                rusqlite::types::Value::Null,
                rusqlite::types::Value::Integer,
            ),
            measured_duration_ms.map_or(
                rusqlite::types::Value::Null,
                rusqlite::types::Value::Integer,
            ),
            value_text(&lease.worker),
            rusqlite::types::Value::Integer(lease.until),
        ];
        self.finish_stage(
            lease,
            "UPDATE attachments
                SET transcription_status = ?3,
                    transcription_text = ?4,
                    transcription_language = ?5,
                    transcription_model = ?6,
                    transcription_cost_micros = ?7,
                    duration_ms = COALESCE(?8, duration_ms),
                    extraction_status = CASE
                        WHEN extraction_status = 'pending' THEN 'skipped'
                        ELSE extraction_status
                    END,
                    lease_kind = NULL,
                    lease_owner = NULL,
                    lease_until = NULL
              WHERE org_id = ?1 AND id = ?2
                AND kind = 'audio'
                AND media_state = 'ready'
                AND lease_kind = 'transcription'
                AND lease_owner = ?9
                AND lease_until = ?10
                AND lease_until > ?11",
            parameters,
        )
    }

    pub fn fail_transcription(&self, lease: &MediaLease, status: &str) -> TransitionOutcome<()> {
        if !TRANSCRIPTION_FAILURES.contains(&status) {
            return Err(validation(
                "transcription_status",
                "value outside the allowed terminal transcription failures",
            ));
        }
        self.complete_transcription(
            lease,
            TranscriptionOutcome {
                status: status.to_owned(),
                text: None,
                language: None,
                model: None,
                cost_micros: None,
            },
        )
    }

    fn finish_stage(
        &self,
        lease: &MediaLease,
        sql: &'static str,
        parameters: Vec<rusqlite::types::Value>,
    ) -> TransitionOutcome<()> {
        let text_org = lease.org_id.to_string();
        let text_id = lease.attachment_id.to_string();
        let clock = std::sync::Arc::clone(&self.0.clock);
        self.0.write(move |conn| {
            let now = clock();
            let mut parameters = parameters;
            parameters.push(rusqlite::types::Value::Integer(now));
            let changed = conn
                .execute(sql, rusqlite::params_from_iter(parameters.iter()))
                .map_err(StoreError::from)?;
            if changed != 1 {
                return Err(lease_lost(conn, &text_org, &text_id));
            }
            publish_update(conn, &text_org, &text_id, now)
        })
    }
}

fn value_text(text: &str) -> rusqlite::types::Value {
    rusqlite::types::Value::Text(text.to_owned())
}

fn value_option(text: Option<&str>) -> rusqlite::types::Value {
    text.map_or(rusqlite::types::Value::Null, |value| {
        rusqlite::types::Value::Text(value.to_owned())
    })
}

fn pending_ids(
    store: &Store,
    org: OrgId,
    limit: u32,
    now: i64,
    condition: &'static str,
) -> TransitionOutcome<Vec<AttachmentId>> {
    let text_org = org.to_string();
    let limit = i64::from(limit.min(1000));
    let sql = format!(
        "SELECT id
           FROM attachments
          WHERE org_id = ?1
            AND {condition}
            AND (lease_kind IS NULL OR lease_until IS NULL OR lease_until <= ?2)
          ORDER BY created_at, id
          LIMIT ?3"
    );
    store.read(move |conn| {
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(params![&text_org, now, limit], |row| {
            crate::repos::column_id(row, 0)
        })?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(row?);
        }
        Ok(ids)
    })
}

fn require_kind(lease: &MediaLease, expected: MediaWorkKind) -> TransitionOutcome<()> {
    if lease.kind == expected {
        Ok(())
    } else {
        Err(validation(
            "lease_kind",
            "the lease belongs to another work stage",
        ))
    }
}

fn validation(field: &'static str, reason: &str) -> StoreError {
    StoreError::Domain(DomainError::Validation {
        field,
        reason: reason.to_owned(),
    })
}

fn missing_attachment(id: &str) -> StoreError {
    StoreError::Domain(DomainError::NotFound {
        entity: "attachment",
        id: id.to_owned(),
    })
}

fn lease_lost(conn: &Connection, org: &str, id: &str) -> StoreError {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM attachments WHERE org_id = ?1 AND id = ?2",
            params![org, id],
            |row| row.get(0),
        )
        .optional()
        .unwrap_or(None);
    if exists.is_none() {
        missing_attachment(id)
    } else {
        StoreError::Domain(DomainError::Conflict {
            entity: "attachment",
            id: id.to_owned(),
            reason: "the work lease is no longer held".to_owned(),
        })
    }
}

fn attachment_by_id_in(
    conn: &Connection,
    org: &str,
    id: &str,
) -> TransitionOutcome<Option<AttachmentRecord>> {
    conn.query_row(
        &format!("SELECT {ATTACHMENT_COLUMNS} FROM attachments WHERE org_id = ?1 AND id = ?2"),
        params![org, id],
        attachment_row,
    )
    .optional()
    .map_err(StoreError::from)
}

fn publish_update(
    conn: &Connection,
    org: &str,
    attachment_id: &str,
    now: i64,
) -> TransitionOutcome<()> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT m.id, m.conversation_id
               FROM attachments a
               JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
              WHERE a.org_id = ?1 AND a.id = ?2",
            params![org, attachment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StoreError::from)?;
    let Some((message, conversation)) = found else {
        return Ok(());
    };
    if publishes_org_events(conn, org, &conversation)? {
        publish_message_updated(conn, org, &conversation, &message, now)?;
    }
    Ok(())
}
