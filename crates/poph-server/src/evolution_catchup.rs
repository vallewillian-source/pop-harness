use poph_evolution::{EvolutionError, MessagePage};
use serde_json::{Value, json};

use crate::evolution::{EventSource, EvolutionChannel, InstanceOwner, process_event};
use crate::state::ServerState;

pub const MAX_PAGES_PER_PASS: u32 = 100;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatchupSummary {
    pub since_ms: i64,
    pub until_ms: i64,
    pub scanned: u64,
    pub new: u64,
    pub duplicate: u64,
    pub ignored: u64,
    pub failed: u64,
    pub pages: u32,
    pub truncated: bool,
    pub fetch_failed: bool,
    pub skipped: bool,
}

pub(crate) fn trigger(state: &ServerState, channel: EvolutionChannel) {
    let handle = state.evolution_socket_handle();
    if !handle.is_active() {
        return;
    }
    let state = state.clone();
    let join = tokio::spawn(async move {
        let last_seen = state.last_websocket_event_at(&channel.instance);
        let _ = run_catchup(&state, &channel, last_seen).await;
    });
    handle.track_catchup_task(join);
}

pub async fn run_catchup(
    state: &ServerState,
    channel: &EvolutionChannel,
    last_seen_ms: Option<i64>,
) -> CatchupSummary {
    let handle = state.evolution_socket_handle();
    if !handle.begin_catchup(&channel.instance) {
        return CatchupSummary {
            skipped: true,
            ..CatchupSummary::default()
        };
    }
    let mut summary = CatchupSummary::default();
    for attempt in 0.. {
        let seen = if attempt == 0 {
            last_seen_ms
        } else {
            state
                .last_websocket_event_at(&channel.instance)
                .or(last_seen_ms)
        };
        summary = catchup_pass(state, channel, seen).await;
        if !handle.finish_catchup(&channel.instance) {
            break;
        }
    }
    summary
}

async fn catchup_pass(
    state: &ServerState,
    channel: &EvolutionChannel,
    last_seen_ms: Option<i64>,
) -> CatchupSummary {
    let handle = state.evolution_socket_handle();
    let websocket = state.evolution_websocket();
    let now = state.store.now();
    let overlap_ms = seconds_to_ms(websocket.catchup_overlap_secs);
    let lookback_ms = seconds_to_ms(websocket.catchup_max_lookback_secs);
    let lower_bound = now.saturating_sub(lookback_ms);
    let stored = match state
        .store
        .inbox()
        .last_channel_received_at(channel.integration)
    {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::evolution",
                instance = %channel.instance,
                reason = %error,
                "catch-up could not read the last received time from the store"
            );
            None
        }
    };
    let gap_floor = handle.gap_boundary(&channel.instance);
    let anchor = match (max_option(last_seen_ms, stored), gap_floor) {
        (Some(value), Some(floor)) => Some(value.min(floor)),
        (Some(value), None) => Some(value),
        (None, Some(floor)) => Some(floor),
        (None, None) => None,
    };
    let raw_since = anchor
        .map(|value| value.saturating_sub(overlap_ms))
        .unwrap_or(lower_bound);
    let since = raw_since.max(lower_bound).min(now);
    let until = now;
    let mut summary = CatchupSummary {
        since_ms: since,
        until_ms: until,
        ..CatchupSummary::default()
    };
    let mut scoped = channel.clone();
    scoped.attachment_limit = state.media_limit();
    let client = scoped.client.clone().or_else(|| {
        state
            .evolution_runtime()
            .and_then(|runtime| runtime.client(&scoped.instance).ok())
    });
    let Some(client) = client else {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %scoped.instance,
            outcome = "no_client",
            "catch-up skipped: Evolution client unavailable"
        );
        return summary;
    };
    let mut page_number = 1u32;
    loop {
        if !channel_still_owned(state, channel) {
            break;
        }
        let page = match client.find_messages_window(since, until, page_number).await {
            Ok(page) => page,
            Err(error) => {
                summary.fetch_failed = true;
                tracing::warn!(
                    target: "poph_server::evolution",
                    instance = %scoped.instance,
                    page = page_number,
                    status = evolution_status(&error),
                    reason = evolution_category(&error),
                    outcome = "find_messages_failed",
                    "catch-up findMessages failed"
                );
                break;
            }
        };
        if page_number == 1 {
            warn_missing_history(state, &scoped, &page, last_seen_ms, since, until);
        }
        for record in &page.records {
            summary.scanned += 1;
            if is_reaction_record(record) {
                summary.ignored += 1;
                continue;
            }
            let payload = json!({
                "event": "messages.upsert",
                "instance": scoped.instance,
                "data": record,
            });
            match process_event(state, scoped.clone(), &payload, EventSource::Catchup).await {
                Ok(value) => match value.get("situation").and_then(Value::as_str) {
                    Some("new") => summary.new += 1,
                    Some("duplicate") => summary.duplicate += 1,
                    _ => summary.ignored += 1,
                },
                Err(error) => {
                    summary.failed += 1;
                    tracing::warn!(
                        target: "poph_server::evolution",
                        instance = %scoped.instance,
                        source = EventSource::Catchup.as_str(),
                        code = error.code(),
                        status = error.status().as_u16(),
                        outcome = "processing_failed",
                        "catch-up record failed"
                    );
                }
            }
        }
        summary.pages = page_number;
        if !page.has_more {
            break;
        }
        if page_number >= MAX_PAGES_PER_PASS {
            summary.truncated = true;
            tracing::warn!(
                target: "poph_server::evolution",
                instance = %scoped.instance,
                pages = page_number,
                outcome = "page_cap",
                "catch-up stopped at the page cap"
            );
            break;
        }
        page_number += 1;
    }
    if !summary.fetch_failed
        && let Some(floor) = gap_floor
    {
        handle.clear_gap_boundary(&scoped.instance, floor);
    }
    tracing::info!(
        target: "poph_server::evolution",
        instance = %scoped.instance,
        since_ms = since,
        until_ms = until,
        scanned = summary.scanned,
        new = summary.new,
        duplicate = summary.duplicate,
        ignored = summary.ignored,
        failed = summary.failed,
        pages = summary.pages,
        fetch_failed = summary.fetch_failed,
        "catch-up finished"
    );
    summary
}

fn channel_still_owned(state: &ServerState, channel: &EvolutionChannel) -> bool {
    if !state.cluster().owns_org(&channel.org.to_string()) {
        return false;
    }
    let current = state
        .whatsapp_resolver()
        .current_owner(&channel.instance)
        .ok()
        .flatten();
    current
        == Some(InstanceOwner {
            org: channel.org,
            integration: channel.integration,
        })
}

fn warn_missing_history(
    state: &ServerState,
    channel: &EvolutionChannel,
    page: &MessagePage,
    last_seen_ms: Option<i64>,
    since: i64,
    until: i64,
) {
    let total = page
        .raw
        .get("messages")
        .and_then(|messages| messages.get("total"))
        .and_then(value_as_i64);
    if total != Some(0) {
        return;
    }
    let memory_last = last_seen_ms.or_else(|| state.last_websocket_event_at(&channel.instance));
    if memory_last.is_some_and(|at| at >= since && at <= until) {
        tracing::warn!(
            target: "poph_server::evolution",
            instance = %channel.instance,
            since_ms = since,
            until_ms = until,
            outcome = "history_missing",
            "catch-up found no stored messages although live events were seen inside the window; DATABASE_SAVE_DATA_NEW_MESSAGE may be off"
        );
    }
}

fn value_as_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn is_reaction_record(record: &Value) -> bool {
    if record
        .get("messageType")
        .and_then(Value::as_str)
        .is_some_and(|kind| kind.eq_ignore_ascii_case("reactionMessage"))
    {
        return true;
    }
    record.get("message").is_some_and(contains_reaction_message)
}

fn contains_reaction_message(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.contains_key("reactionMessage") || map.values().any(contains_reaction_message)
        }
        _ => false,
    }
}

fn max_option(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn seconds_to_ms(seconds: u64) -> i64 {
    i64::try_from(seconds)
        .unwrap_or(i64::MAX)
        .saturating_mul(1000)
}

fn evolution_category(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::InvalidConfiguration(_) => "configuration",
        EvolutionError::Response { .. } => "evolution_response",
        EvolutionError::Network(_) => "network",
        EvolutionError::AttachmentTooLarge { .. } => "attachment_too_large",
        EvolutionError::AttachmentExpired(_) => "attachment_expired",
        EvolutionError::InvalidResponse(_) => "invalid_response",
        EvolutionError::ResponseTooLarge { .. } => "response_too_large",
        EvolutionError::BlobUnreadable { .. } => "blob_unreadable",
    }
}

fn evolution_status(error: &EvolutionError) -> u16 {
    match error {
        EvolutionError::Response { status, .. } => *status,
        _ => 0,
    }
}
