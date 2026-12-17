use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_store::{Page, Store, StoreError};
use poph_types::AutoCloseConfig;
use poph_types::metrics::AutoCloseMetrics;
use tokio::task::JoinHandle;

use crate::ServerState;

const ORG_PAGE_LIMIT: u32 = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AutoCloseReport {
    pub closed: usize,
    pub candidates: usize,
    pub orgs: usize,
    pub failures: usize,
    pub capped: bool,
    pub duration_ms: u64,
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    let config = &state.config.auto_close;
    if !config.enabled {
        tracing::info!(target: "poph_server::auto_close", "auto close disabled");
        return None;
    }
    tracing::info!(
        target: "poph_server::auto_close",
        enabled = true,
        interval_minutes = config.interval_minutes,
        inactivity_minutes = config.inactivity_minutes,
        channels = %config.channels.join(","),
        "auto close enabled"
    );
    let state = state.clone();
    Some(tokio::spawn(async move {
        let interval =
            Duration::from_secs(u64::from(state.config.auto_close.interval_minutes) * 60);
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let store = Arc::clone(&state.store);
            let config = state.config.auto_close.clone();
            let metrics = state.metrics.auto_close.clone();
            let cycle_metrics = metrics.clone();
            match tokio::task::spawn_blocking(move || run_cycle(&store, &config, &cycle_metrics))
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    metrics.cycles_total.increment(1);
                    metrics.cycle_failures_total.increment(1);
                    tracing::error!(
                        target: "poph_server::auto_close",
                        reason = %error,
                        "auto close cycle failed; the loop continues"
                    );
                }
            }
        }
    }))
}

pub fn run_cycle(
    store: &Store,
    config: &AutoCloseConfig,
    metrics: &AutoCloseMetrics,
) -> AutoCloseReport {
    let started = Instant::now();
    let now = store.now();
    let cutoff = now.saturating_sub(i64::from(config.inactivity_minutes) * 60_000);
    let max_per_cycle = usize::try_from(config.max_per_cycle).unwrap_or(usize::MAX);
    let mut report = AutoCloseReport::default();
    let mut after = None;
    'orgs: loop {
        let page = match store.orgs().list(Page {
            after,
            limit: ORG_PAGE_LIMIT,
        }) {
            Ok(page) => page,
            Err(error) => {
                report.failures += 1;
                tracing::warn!(
                    target: "poph_server::auto_close",
                    error_code = error_code(&error),
                    "could not list organizations for the auto close cycle"
                );
                break;
            }
        };
        if page.is_empty() {
            break;
        }
        let page_len = page.len();
        after = page.last().map(|org| org.id.as_uuid());
        for org in page {
            if report.closed >= max_per_cycle {
                report.capped = true;
                break 'orgs;
            }
            report.orgs += 1;
            let remaining = config
                .max_per_cycle
                .saturating_sub(u32::try_from(report.closed).unwrap_or(u32::MAX));
            let limit = remaining.saturating_add(1);
            let candidates =
                match store
                    .auto_close()
                    .candidates(org.id, cutoff, &config.channels, limit)
                {
                    Ok(candidates) => candidates,
                    Err(error) => {
                        report.failures += 1;
                        tracing::warn!(
                            target: "poph_server::auto_close",
                            org = %org.id,
                            error_code = error_code(&error),
                            "could not list auto close candidates for the organization"
                        );
                        continue;
                    }
                };
            report.candidates += candidates.len();
            for candidate in candidates {
                if report.closed >= max_per_cycle {
                    report.capped = true;
                    break 'orgs;
                }
                match store.auto_close().close_inactive(
                    org.id,
                    candidate.id,
                    cutoff,
                    &config.channels,
                    config.inactivity_minutes,
                    now,
                ) {
                    Ok(true) => report.closed += 1,
                    Ok(false) => {}
                    Err(error) => {
                        report.failures += 1;
                        tracing::warn!(
                            target: "poph_server::auto_close",
                            org = %org.id,
                            error_code = error_code(&error),
                            "could not close an inactive conversation"
                        );
                    }
                }
            }
        }
        if page_len < ORG_PAGE_LIMIT as usize {
            break;
        }
    }
    report.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    metrics.cycles_total.increment(1);
    if report.closed > 0 {
        metrics
            .conversations_total
            .increment(u64::try_from(report.closed).unwrap_or(u64::MAX));
    }
    if report.failures > 0 {
        metrics.cycle_failures_total.increment(1);
    }
    metrics
        .last_cycle_duration_seconds
        .set(i64::try_from(started.elapsed().as_secs()).unwrap_or(i64::MAX));
    if report.closed > 0 || report.failures > 0 {
        tracing::info!(
            target: "poph_server::auto_close",
            closed = report.closed,
            candidates = report.candidates,
            orgs = report.orgs,
            duration_ms = report.duration_ms,
            capped = report.capped,
            "auto close cycle finished"
        );
    } else {
        tracing::debug!(
            target: "poph_server::auto_close",
            closed = report.closed,
            candidates = report.candidates,
            orgs = report.orgs,
            duration_ms = report.duration_ms,
            capped = report.capped,
            "auto close cycle finished"
        );
    }
    report
}

fn error_code(error: &StoreError) -> &'static str {
    match error {
        StoreError::Domain(_) => "domain",
        StoreError::Sqlite(_) => "sqlite",
        StoreError::WriterClosed => "writer_closed",
        StoreError::OpenFailed { .. } => "open_failed",
        StoreError::Internal(_) => "internal",
        StoreError::PublicationKeyReused { .. } => "publication_key_reused",
        StoreError::FlowLimitPerOrg { .. } => "flow_limit_per_org",
        _ => "store",
    }
}
