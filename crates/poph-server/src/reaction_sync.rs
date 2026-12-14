use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use poph_evolution::webhook::{
    ReactionEvent, ReactionRecord, ReactorKind as EvolutionReactorKind,
    TimestampPrecision as EvolutionTimestampPrecision,
};
use poph_evolution::{EvolutionClient, EvolutionError, REACTION_PAGE_SIZE};
use poph_store::{
    NewReaction, REACTION_PERIODIC_WINDOW_MS, REACTION_STARTUP_WINDOW_MS, REACTOR_KEY_ACCOUNT,
    REACTOR_KEY_CONTACT, ReactionChat, ReactionChatScope, ReactionSource, ReactorKind,
    TimestampPrecision,
};
use poph_types::IntegrationId;
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::ServerState;
use crate::evolution::EvolutionChannel;

pub const RECONCILIATION_INTERVAL: Duration = Duration::from_secs(60);
pub const MAX_PAGES_PER_CHAT: u32 = 5;

type WakeEntry = (u64, mpsc::Sender<()>);
type WakeRegistry = Mutex<HashMap<usize, WakeEntry>>;
static WAKES: OnceLock<WakeRegistry> = OnceLock::new();
static NEXT_WORKER: AtomicU64 = AtomicU64::new(1);

pub(crate) struct ReactionInput<'a> {
    pub integration_id: IntegrationId,
    pub chat_alias: Option<&'a str>,
    pub envelope_id: &'a str,
    pub target_id: &'a str,
    pub emoji: &'a str,
    pub reactor_kind: EvolutionReactorKind,
    pub reactor_phone: Option<&'a str>,
    pub reactor_lid: Option<&'a str>,
    pub participant: Option<&'a str>,
    pub push_name: Option<&'a str>,
    pub ts_ms: i64,
    pub precision: EvolutionTimestampPrecision,
    pub source: ReactionSource,
}

pub(crate) struct PreparedReaction {
    integration_id: IntegrationId,
    chat_alias: Option<String>,
    target_external_id: String,
    reactor_key: String,
    reactor_kind: ReactorKind,
    reactor_alias: Option<String>,
    reactor_name: Option<String>,
    emoji: String,
    source_ts_ms: i64,
    source_ts_precision: TimestampPrecision,
    source_event_id: String,
    source: ReactionSource,
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

impl ReactionInput<'_> {
    pub(crate) fn prepare(&self) -> PreparedReaction {
        let (reactor_key, reactor_alias, reactor_name) = match self.reactor_kind {
            EvolutionReactorKind::Account => (REACTOR_KEY_ACCOUNT.to_owned(), None, None),
            EvolutionReactorKind::Contact => (
                REACTOR_KEY_CONTACT.to_owned(),
                non_empty(self.reactor_lid),
                non_empty(self.push_name),
            ),
            EvolutionReactorKind::Participant => {
                let phone = non_empty(self.reactor_phone);
                let lid = non_empty(self.reactor_lid);
                let (form, alias) = match (phone, lid) {
                    (Some(phone), lid) => (phone, lid),
                    (None, Some(lid)) => (lid, None),
                    (None, None) => (non_empty(self.participant).unwrap_or_default(), None),
                };
                (
                    format!("participant:{form}"),
                    alias,
                    non_empty(self.push_name),
                )
            }
        };
        let reactor_kind = match self.reactor_kind {
            EvolutionReactorKind::Account => ReactorKind::Account,
            EvolutionReactorKind::Contact => ReactorKind::Contact,
            EvolutionReactorKind::Participant => ReactorKind::Participant,
        };
        let source_ts_precision = match self.precision {
            EvolutionTimestampPrecision::Milliseconds => TimestampPrecision::Millisecond,
            EvolutionTimestampPrecision::Seconds => TimestampPrecision::Second,
        };
        PreparedReaction {
            integration_id: self.integration_id,
            chat_alias: non_empty(self.chat_alias),
            target_external_id: self.target_id.trim().to_owned(),
            reactor_key,
            reactor_kind,
            reactor_alias,
            reactor_name,
            emoji: self.emoji.to_owned(),
            source_ts_ms: self.ts_ms,
            source_ts_precision,
            source_event_id: self.envelope_id.trim().to_owned(),
            source: self.source,
        }
    }
}

impl PreparedReaction {
    pub(crate) fn fresh<'a>(&'a self, chat_key: &'a str) -> NewReaction<'a> {
        NewReaction {
            integration_id: self.integration_id,
            chat_key,
            chat_alias: self.chat_alias.as_deref(),
            target_external_id: &self.target_external_id,
            reactor_key: &self.reactor_key,
            reactor_kind: self.reactor_kind,
            reactor_alias: self.reactor_alias.as_deref(),
            reactor_name: self.reactor_name.as_deref(),
            emoji: &self.emoji,
            source_ts_ms: self.source_ts_ms,
            source_ts_precision: self.source_ts_precision,
            source_event_id: &self.source_event_id,
            operator_actor_id: None,
            operator_name: None,
            source: self.source,
            requested_at_ms: None,
        }
    }
}

pub(crate) fn webhook_input(event: &ReactionEvent) -> ReactionInput<'_> {
    ReactionInput {
        integration_id: event.integration,
        chat_alias: event.chat_alias.as_deref(),
        envelope_id: &event.envelope_id,
        target_id: &event.target_id,
        emoji: &event.emoji,
        reactor_kind: event.reactor_kind,
        reactor_phone: event.reactor_phone.as_deref(),
        reactor_lid: event.reactor_lid.as_deref(),
        participant: event.participant.as_deref(),
        push_name: event.push_name.as_deref(),
        ts_ms: event.ts_ms,
        precision: event.precision,
        source: ReactionSource::Webhook,
    }
}

fn wakes() -> &'static WakeRegistry {
    WAKES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn store_key(state: &ServerState) -> usize {
    Arc::as_ptr(&state.store) as usize
}

struct WakeGuard {
    key: usize,
    id: u64,
}

impl Drop for WakeGuard {
    fn drop(&mut self) {
        let mut guard = wakes().lock().unwrap_or_else(|poison| poison.into_inner());
        if guard.get(&self.key).is_some_and(|(id, _)| *id == self.id) {
            guard.remove(&self.key);
        }
    }
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    start_with_interval(state, RECONCILIATION_INTERVAL)
}

pub fn start_with_interval(state: &ServerState, interval: Duration) -> Option<JoinHandle<()>> {
    if state.evolution_runtime().is_none() && state.evolution_channels.is_empty() {
        return None;
    }
    let state = state.clone();
    let key = store_key(&state);
    let id = NEXT_WORKER.fetch_add(1, Ordering::Relaxed);
    let (sender, mut receiver) = mpsc::channel::<()>(1);
    wakes()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(key, (id, sender));
    let guard = WakeGuard { key, id };
    Some(tokio::spawn(async move {
        let _guard = guard;
        run_pass(&state, ReactionChatScope::Startup).await;
        let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                biased;
                wake = receiver.recv() => {
                    if wake.is_none() {
                        break;
                    }
                    run_pass(&state, ReactionChatScope::Startup).await;
                }
                _ = ticker.tick() => {
                    run_pass(&state, ReactionChatScope::Periodic).await;
                }
            }
        }
    }))
}

pub(crate) fn on_connected(state: &ServerState) {
    let key = store_key(state);
    let guard = wakes().lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some((_, sender)) = guard.get(&key) {
        let _ = sender.try_send(());
    }
}

pub async fn run_pass(state: &ServerState, scope: ReactionChatScope) {
    let resolver = state.whatsapp_resolver();
    for channel in resolver.all() {
        run_channel(state, &channel, scope).await;
    }
}

pub async fn run_channel(
    state: &ServerState,
    channel: &EvolutionChannel,
    scope: ReactionChatScope,
) {
    let Some(client) = channel.client.as_ref() else {
        log_failure(channel, "client_unavailable");
        return;
    };
    let chats =
        match state
            .store
            .reactions()
            .reconciliation_chats(channel.org, channel.integration, scope)
        {
            Ok(chats) => chats,
            Err(_) => {
                log_failure(channel, "store_selection");
                return;
            }
        };
    if chats.is_empty() {
        return;
    }
    let now = state.store.now();
    let window = match scope {
        ReactionChatScope::Startup => REACTION_STARTUP_WINDOW_MS,
        ReactionChatScope::Periodic => REACTION_PERIODIC_WINDOW_MS,
    };
    let since = now.saturating_sub(window).max(1);
    let until = now.max(since);
    for chat in chats {
        match sync_chat(state, channel, client, &chat, since, until).await {
            Ok(true) => mark_chat_dirty(state, channel, &chat),
            Ok(false) => {}
            Err(category) => {
                log_failure(channel, category);
                mark_chat_dirty(state, channel, &chat);
            }
        }
    }
}

fn mark_chat_dirty(state: &ServerState, channel: &EvolutionChannel, chat: &ReactionChat) {
    if state
        .store
        .reactions()
        .mark_dirty(channel.org, channel.integration, &chat.chat_key)
        .is_err()
    {
        log_failure(channel, "store_dirty");
    }
}

fn log_failure(channel: &EvolutionChannel, reason: &'static str) {
    tracing::warn!(
        target: "poph_server::reaction_sync",
        org = %channel.org,
        instance = %channel.instance,
        reason = reason,
        "reaction reconciliation failed"
    );
}

async fn sync_chat(
    state: &ServerState,
    channel: &EvolutionChannel,
    client: &EvolutionClient,
    chat: &ReactionChat,
    since: i64,
    until: i64,
) -> Result<bool, &'static str> {
    state
        .store
        .reactions()
        .clear_dirty(channel.org, channel.integration, &chat.chat_key)
        .map_err(|_| "store_dirty")?;
    let page_size = usize::try_from(REACTION_PAGE_SIZE).unwrap_or(usize::MAX);
    let mut truncated = false;
    for page in 1..=MAX_PAGES_PER_CHAT {
        let fetched = client
            .find_reactions(&chat.remote_jid, since, until, page)
            .await
            .map_err(|error| evolution_category(&error))?;
        let raw_records = fetched
            .raw
            .get("messages")
            .and_then(|messages| messages.get("records"))
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        for record in &fetched.records {
            if !record_belongs_to_chat(chat, record) {
                continue;
            }
            let input = record_input(channel.integration, chat, record);
            let prepared = input.prepare();
            state
                .store
                .reactions()
                .apply(channel.org, prepared.fresh(&chat.chat_key))
                .map_err(|_| "store_apply")?;
        }
        if raw_records < page_size {
            truncated = false;
            break;
        }
        if page == MAX_PAGES_PER_CHAT {
            truncated = has_more_pages(&fetched.raw, page, raw_records, page_size);
        }
    }
    Ok(truncated)
}

fn has_more_pages(raw: &Value, page: u32, raw_records: usize, page_size: usize) -> bool {
    if raw_records < page_size {
        return false;
    }
    match raw
        .get("messages")
        .and_then(|messages| messages.get("pages"))
        .and_then(Value::as_u64)
    {
        Some(pages) => u64::from(page) < pages,
        None => true,
    }
}

fn record_input<'a>(
    integration_id: IntegrationId,
    chat: &'a ReactionChat,
    record: &'a ReactionRecord,
) -> ReactionInput<'a> {
    ReactionInput {
        integration_id,
        chat_alias: record.chat_alias.as_deref().or(chat.chat_alias.as_deref()),
        envelope_id: &record.envelope_id,
        target_id: &record.target_id,
        emoji: &record.emoji,
        reactor_kind: record.reactor_kind,
        reactor_phone: record.reactor_phone.as_deref(),
        reactor_lid: record.reactor_lid.as_deref(),
        participant: record.participant.as_deref(),
        push_name: record.push_name.as_deref(),
        ts_ms: record.ts_ms,
        precision: record.precision,
        source: ReactionSource::Reconciliation,
    }
}

fn record_belongs_to_chat(chat: &ReactionChat, record: &ReactionRecord) -> bool {
    let matches = |value: &str| value == chat.chat_key || Some(value) == chat.chat_alias.as_deref();
    matches(record.chat.as_str()) || record.chat_alias.as_deref().is_some_and(matches)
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
