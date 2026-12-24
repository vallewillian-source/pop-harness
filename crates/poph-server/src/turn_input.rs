use std::collections::{HashMap, HashSet};
use std::time::Duration;

use poph_agent::entry_output::{Flow, InputEvent};
use poph_agent::turn::TransportConsole;
use poph_store::{AttachmentRecord, ConversationStatus, InboxItem, Store};
use poph_types::{ConversationId, InboxId, OrgId};
use tokio::task::JoinHandle;

use crate::state::ServerState;

pub const INTERRUPTED_REASON: &str =
    "interrupted: the process crashed in the middle of the interaction; the message was kept";

const INBOUND_QUIET_REASON: &str = "waiting for the inbound quiet window";

const MEDIA_WAIT_REASON: &str = "waiting for the received media to be processed";

pub const MEDIA_WAIT_MS: i64 = 90_000;

const QUIET_SCAN_LIMIT: u32 = 1000;

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    let flow = state.turn.clone()?;
    let interval: Duration = state.turn_interval;
    let state = state.clone();
    tracing::info!(
        target: "poph_server::turno",
        interval_ms = u64::try_from(interval.as_millis()).unwrap_or(u64::MAX),
        "turn enabled: the received messages are read and answered"
    );
    Some(tokio::spawn(async move {
        acknowledge_console_output(&flow).await;
        loop {
            dispatch_once(&state);
            tokio::time::sleep(interval).await;
        }
    }))
}

pub fn recover_interrupted_turns(state: &ServerState) -> u64 {
    let before = state
        .started_at
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(i64::MAX);
    let mut closed = 0u64;
    let mut orgs = 0u64;
    for org in known_orgs(state) {
        orgs += 1;
        match state
            .store
            .turns()
            .fail_orphans(org, INTERRUPTED_REASON, before)
        {
            Ok(count) => closed += count,
            Err(error) => tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not close the interrupted turns of this org; it tries on the next start"
            ),
        }
    }
    if closed > 0 {
        tracing::warn!(
            target: "poph_server::turno",
            closed_turns = closed,
            "turns interrupted by a previous crash closed as failure"
        );
    } else {
        tracing::debug!(
            target: "poph_server::turno",
            orgs,
            "no turn interrupted by a previous crash"
        );
    }
    closed
}

async fn acknowledge_console_output(flow: &Flow) {
    let orgs = match flow.orgs() {
        Ok(orgs) => orgs,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::turno",
                reason = %error,
                "could not list the orgs to confirm the console exit; the loop goes on"
            );
            return;
        }
    };
    let transport = TransportConsole::silencioso();
    for org in orgs {
        match flow.send_pending_console(org, &transport).await {
            Ok(report) if report.sent > 0 => tracing::info!(
                target: "poph_server::turno",
                org = %org,
                items = report.sent,
                "console exit confirmed at start"
            ),
            Ok(_) => {}
            Err(error) => tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not confirm the console exit at start; it tries on the next turn"
            ),
        }
    }
}

fn known_orgs(state: &ServerState) -> Vec<poph_types::OrgId> {
    let mut orgs = Vec::new();
    let mut after = None;
    loop {
        match state
            .store
            .orgs()
            .list(poph_store::Page { after, limit: 200 })
        {
            Ok(page) => {
                let last = page.len() < 200;
                after = page.last().map(|org| org.id.as_uuid());
                orgs.extend(page.into_iter().map(|org| org.id));
                if last {
                    break;
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::turno",
                    reason = %error,
                    "could not list the orgs for the turn recovery"
                );
                break;
            }
        }
    }
    orgs
}

struct ConversationWait {
    newest_received: i64,
    latest_media_created: Option<i64>,
    items: Vec<InboxItem>,
}

fn attachment_awaits_completion(attachment: &AttachmentRecord) -> bool {
    if attachment.media_state == "pending" {
        return true;
    }
    if attachment.media_state != "ready" {
        return false;
    }
    match attachment.kind.as_str() {
        "document" => attachment.extraction_status == "pending",
        "audio" => attachment.transcription_status == "pending",
        _ => false,
    }
}

fn is_wait_reason(reason: Option<&str>) -> bool {
    matches!(reason, Some(INBOUND_QUIET_REASON) | Some(MEDIA_WAIT_REASON))
}

pub fn defer_inbound_quiet(
    store: &Store,
    org: OrgId,
    quiet: Duration,
) -> poph_store::TransitionOutcome<u32> {
    let quiet_ms = i64::try_from(quiet.as_millis()).unwrap_or(i64::MAX);
    let now = store.now();
    let opens = store.inbox().list_opens(org, QUIET_SCAN_LIMIT)?;
    if opens.is_empty() {
        return Ok(0);
    }
    let due: HashSet<InboxId> = store
        .inbox()
        .list_pending(org, QUIET_SCAN_LIMIT)?
        .iter()
        .map(|item| item.id)
        .collect();
    let mut waits: HashMap<ConversationId, ConversationWait> = HashMap::new();
    for item in opens {
        let Ok(event) = InputEvent::of_json(&item.event_json) else {
            continue;
        };
        let wait = waits
            .entry(event.conversation)
            .or_insert_with(|| ConversationWait {
                newest_received: item.received_at,
                latest_media_created: None,
                items: Vec::new(),
            });
        wait.newest_received = wait.newest_received.max(item.received_at);
        if let Ok(attachments) = store.messages().attachments(org, event.message) {
            for attachment in attachments {
                if attachment_awaits_completion(&attachment) {
                    wait.latest_media_created = Some(
                        wait.latest_media_created
                            .map_or(attachment.created_at, |current| {
                                current.max(attachment.created_at)
                            }),
                    );
                }
            }
        }
        wait.items.push(item);
    }
    let mut deferred = 0u32;
    for (conversation, wait) in waits {
        let quiet_until = if quiet_ms > 0 && now.saturating_sub(wait.newest_received) < quiet_ms {
            wait.newest_received.saturating_add(quiet_ms)
        } else {
            0
        };
        let media_until = wait
            .latest_media_created
            .filter(|created| now.saturating_sub(*created) < MEDIA_WAIT_MS)
            .map(|created| created.saturating_add(MEDIA_WAIT_MS))
            .unwrap_or(0);
        let until = quiet_until.max(media_until);
        if until <= now {
            let release: Vec<InboxId> = wait
                .items
                .iter()
                .filter(|item| {
                    is_wait_reason(item.last_error.as_deref()) && !due.contains(&item.id)
                })
                .map(|item| item.id)
                .collect();
            if release.is_empty() {
                continue;
            }
            match store.conversations().get(org, conversation) {
                Ok(current) if current.status == ConversationStatus::Open => {}
                _ => continue,
            }
            store
                .inbox()
                .postpone(org, &release, now, INBOUND_QUIET_REASON)?;
            continue;
        }
        let reason = if media_until >= quiet_until && media_until > now {
            MEDIA_WAIT_REASON
        } else {
            INBOUND_QUIET_REASON
        };
        let to_wait: Vec<InboxItem> = wait
            .items
            .into_iter()
            .filter(|item| due.contains(&item.id) || is_wait_reason(item.last_error.as_deref()))
            .collect();
        if to_wait.is_empty() {
            continue;
        }
        match store.conversations().get(org, conversation) {
            Ok(current) if current.status == ConversationStatus::Open => {}
            _ => continue,
        }
        let count_due = to_wait.iter().filter(|item| due.contains(&item.id)).count();
        let ids: Vec<InboxId> = to_wait.into_iter().map(|item| item.id).collect();
        store.inbox().postpone(org, &ids, until, reason)?;
        deferred = deferred.saturating_add(u32::try_from(count_due).unwrap_or(u32::MAX));
    }
    Ok(deferred)
}

pub fn dispatch_once(state: &ServerState) {
    let Some(flow) = &state.turn else {
        return;
    };
    let orgs = match flow.orgs() {
        Ok(orgs) => orgs,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::turno",
                reason = %error,
                "could not list the orgs to read the queue; it tries on the next cycle"
            );
            return;
        }
    };
    for org in orgs {
        match defer_inbound_quiet(&state.store, org, state.turn_inbound_quiet) {
            Ok(0) => {}
            Ok(deferred) => tracing::debug!(
                target: "poph_server::turno",
                org = %org,
                deferred,
                quiet_ms = u64::try_from(state.turn_inbound_quiet.as_millis())
                    .unwrap_or(u64::MAX),
                "inbound entries deferred by the quiet or media window"
            ),
            Err(error) => tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not defer the incoming messages by the quiet or media window; \
                 they dispatch on this cycle"
            ),
        }
        if let Err(error) = flow.dispatch(org) {
            tracing::warn!(
                target: "poph_server::turno",
                org = %org,
                reason = %error,
                "could not read the incoming message queue; it tries on the next cycle"
            );
        }
    }
    if let Err(error) = flow.update_medidores() {
        tracing::warn!(
            target: "poph_server::turno",
            reason = %error,
            "could not update the queue measurements"
        );
    }
}
