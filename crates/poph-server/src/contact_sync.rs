use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use poph_evolution::EvolutionError;
use poph_evolution::contacts::CONTACTS_UPSERT_EVENT;
use poph_store::{
    AddressBookName as StoreAddressBookName, ContactObservation as StoreObservation,
    ContactSyncState, ObservationSource as StoreObservationSource, StoreError, SyncCompletion,
};
use poph_types::{
    AddressBookName, ContactObservation, DomainError, IntegrationId, ObservationSource, OrgId,
};
use serde_json::Value;
use tokio::sync::{Notify, oneshot, watch};
use tokio::task::JoinHandle;

use crate::evolution::EvolutionChannel;
use crate::state::ServerState;

pub const CONTACT_SYNC_BLOCK_SIZE: usize = 200;
pub const CONTACT_SYNC_BLOCK_PAUSE: std::time::Duration = std::time::Duration::from_millis(5);
pub const CONTACT_EVENT_BODY_CAP: usize = 8 * 1024 * 1024;
pub const CONTACT_EVENT_WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
pub const CONTACT_EVENT_COALESCE: std::time::Duration = std::time::Duration::from_millis(50);
pub const CONTACT_EVENT_MAX_PENDING: usize = 200_000;
pub const CONTACT_SYNC_LEASE_MS: i64 = 120_000;
pub const CONTACT_SYNC_TICK: std::time::Duration = std::time::Duration::from_millis(250);
pub const CONTACT_SYNC_DAY_MS: i64 = 86_400_000;
pub const CONTACT_SYNC_RETRY_BASE_MS: i64 = 1_000;
pub const CONTACT_SYNC_RETRY_MAX_MS: i64 = 300_000;

type ChannelKey = (OrgId, IntegrationId);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventSubmitError {
    Capacity,
    Timeout,
    Write,
}

impl EventSubmitError {
    pub fn code(self) -> &'static str {
        match self {
            EventSubmitError::Capacity => "contact_event_capacity",
            EventSubmitError::Timeout => "contact_event_timeout",
            EventSubmitError::Write => "contact_event_write",
        }
    }
}

#[derive(Default)]
struct Pending {
    observations: BTreeMap<String, StoreObservation>,
    waiters: Vec<oneshot::Sender<Result<(), ()>>>,
}

#[derive(Debug, Clone, Default)]
struct Runtime {
    connected: bool,
    due_trigger: bool,
    failures: u32,
    next_attempt_at: Option<i64>,
}

struct Inner {
    pending: Mutex<HashMap<ChannelKey, Pending>>,
    runtime: Mutex<HashMap<ChannelKey, Runtime>>,
    events_wake: Notify,
    sync_wake: Notify,
}

#[derive(Clone)]
pub struct ContactSync {
    inner: Arc<Inner>,
}

struct ChannelDetails {
    phone: Option<String>,
}

impl Default for ContactSync {
    fn default() -> Self {
        Self::new()
    }
}

impl ContactSync {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                pending: Mutex::new(HashMap::new()),
                runtime: Mutex::new(HashMap::new()),
                events_wake: Notify::new(),
                sync_wake: Notify::new(),
            }),
        }
    }

    pub fn wake(&self) {
        self.inner.sync_wake.notify_one();
    }

    pub fn on_connected(&self, org: OrgId, integration: IntegrationId) {
        let mut guard = lock(&self.inner.runtime);
        let entry = guard.entry((org, integration)).or_default();
        if !entry.connected {
            entry.connected = true;
            entry.due_trigger = true;
            drop(guard);
            self.inner.sync_wake.notify_one();
        }
    }

    pub fn on_disconnected(&self, org: OrgId, integration: IntegrationId) {
        let mut guard = lock(&self.inner.runtime);
        if let Some(entry) = guard.get_mut(&(org, integration)) {
            entry.connected = false;
        }
    }

    pub fn submit_events(
        &self,
        org: OrgId,
        integration: IntegrationId,
        observations: Vec<ContactObservation>,
    ) -> Result<(), EventSubmitError> {
        self.enqueue(org, integration, observations, None, false)
    }

    pub async fn submit_webhook(
        &self,
        org: OrgId,
        integration: IntegrationId,
        observations: Vec<ContactObservation>,
    ) -> Result<(), EventSubmitError> {
        let (sender, receiver) = oneshot::channel();
        self.enqueue(org, integration, observations, Some(sender), true)?;
        match tokio::time::timeout(CONTACT_EVENT_WRITE_TIMEOUT, receiver).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(()))) | Ok(Err(_)) => Err(EventSubmitError::Write),
            Err(_) => Err(EventSubmitError::Timeout),
        }
    }

    fn enqueue(
        &self,
        org: OrgId,
        integration: IntegrationId,
        observations: Vec<ContactObservation>,
        waiter: Option<oneshot::Sender<Result<(), ()>>>,
        enforce_capacity: bool,
    ) -> Result<(), EventSubmitError> {
        if observations.is_empty() {
            if let Some(sender) = waiter {
                let _ = sender.send(Ok(()));
            }
            return Ok(());
        }
        let converted: Vec<(String, StoreObservation)> = observations
            .into_iter()
            .map(|observation| (observation_key(&observation), to_store(observation)))
            .collect();
        let mut guard = lock(&self.inner.pending);
        let entry = guard.entry((org, integration)).or_default();
        let new_keys = converted
            .iter()
            .filter(|(key, _)| !entry.observations.contains_key(key))
            .count();
        if enforce_capacity
            && entry.observations.len().saturating_add(new_keys) > CONTACT_EVENT_MAX_PENDING
        {
            return Err(EventSubmitError::Capacity);
        }
        for (key, observation) in converted {
            match entry.observations.remove(&key) {
                Some(existing) => {
                    entry
                        .observations
                        .insert(key, merge_observations(existing, observation));
                }
                None => {
                    entry.observations.insert(key, observation);
                }
            }
        }
        if let Some(sender) = waiter {
            entry.waiters.push(sender);
        }
        drop(guard);
        self.inner.events_wake.notify_one();
        Ok(())
    }

    fn take_pending(&self) -> Vec<(ChannelKey, Pending)> {
        let mut guard = lock(&self.inner.pending);
        let mut keys: Vec<ChannelKey> = guard.keys().copied().collect();
        keys.sort_by_key(|key| (key.0.to_string(), key.1.to_string()));
        let mut drained = Vec::new();
        for key in keys {
            if let Some(pending) = guard.remove(&key) {
                drained.push((key, pending));
            }
        }
        drained
    }

    #[doc(hidden)]
    pub fn pending_len(&self) -> usize {
        lock(&self.inner.pending)
            .values()
            .map(|pending| pending.observations.len())
            .sum()
    }

    fn runtime(&self, key: ChannelKey) -> Runtime {
        lock(&self.inner.runtime)
            .get(&key)
            .cloned()
            .unwrap_or_default()
    }

    fn clear_trigger(&self, key: ChannelKey) {
        let mut guard = lock(&self.inner.runtime);
        if let Some(entry) = guard.get_mut(&key) {
            entry.due_trigger = false;
        }
    }

    fn note_success(&self, key: ChannelKey) {
        let mut guard = lock(&self.inner.runtime);
        if let Some(entry) = guard.get_mut(&key) {
            entry.failures = 0;
            entry.next_attempt_at = None;
        }
    }

    fn note_failure(&self, key: ChannelKey, now: i64) {
        let mut guard = lock(&self.inner.runtime);
        let entry = guard.entry(key).or_default();
        entry.failures = entry.failures.saturating_add(1);
        entry.next_attempt_at = Some(now.saturating_add(backoff_ms(entry.failures)));
    }
}

pub struct ContactSyncTask {
    stop: watch::Sender<bool>,
    events: JoinHandle<()>,
    sync: JoinHandle<()>,
}

impl ContactSyncTask {
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.events.await;
        let _ = self.sync.await;
    }
}

pub fn start(state: &ServerState) -> ContactSyncTask {
    let (stop, _) = watch::channel(false);
    let events = tokio::spawn(event_loop(state.clone(), stop.subscribe()));
    let sync = tokio::spawn(sync_loop(state.clone(), stop.subscribe()));
    ContactSyncTask { stop, events, sync }
}

pub fn is_contacts_upsert(value: &Value) -> bool {
    value
        .get("event")
        .and_then(Value::as_str)
        .map(str::trim)
        .is_some_and(|event| event.eq_ignore_ascii_case(CONTACTS_UPSERT_EVENT))
}

pub fn channel_phone(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
) -> Option<String> {
    load_channel_details(state, org, integration).and_then(|details| details.phone)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn digits(value: &str) -> Option<String> {
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    (!digits.is_empty()).then_some(digits)
}

fn load_channel_details(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
) -> Option<ChannelDetails> {
    let channel = state.store.channel_integration(org, integration).ok()??;
    if channel.kind != "whatsapp" || channel.status == "archived" {
        return None;
    }
    let admin = state
        .store
        .get_integration(org, channel.agent_id, integration)
        .ok()?;
    let phone = admin
        .configuration
        .get("phone")
        .and_then(Value::as_str)
        .and_then(digits);
    Some(ChannelDetails { phone })
}

fn observation_key(observation: &ContactObservation) -> String {
    if let Some(phone) = observation.phone.as_deref().and_then(digits) {
        return format!("phone:{phone}");
    }
    format!("key:{}", observation.external_key)
}

fn merge_observations(old: StoreObservation, new: StoreObservation) -> StoreObservation {
    let (older, newer) = if new.observed_at >= old.observed_at {
        (old, new)
    } else {
        (new, old)
    };
    StoreObservation {
        external_key: newer.external_key,
        phone: newer.phone.or(older.phone),
        alias: newer.alias.or(older.alias),
        address_book_name: match newer.address_book_name {
            StoreAddressBookName::Keep => older.address_book_name,
            other => other,
        },
        business_name: newer.business_name.or(older.business_name),
        profile_name: newer.profile_name.or(older.profile_name),
        details: newer.details.or(older.details),
        source: newer.source,
        line_phone: newer.line_phone.or(older.line_phone),
        observed_at: newer.observed_at,
    }
}

fn to_store(observation: ContactObservation) -> StoreObservation {
    StoreObservation {
        external_key: observation.external_key,
        phone: observation.phone,
        alias: observation.alias,
        address_book_name: match observation.address_book_name {
            AddressBookName::Keep => StoreAddressBookName::Keep,
            AddressBookName::Clear => StoreAddressBookName::Clear,
            AddressBookName::Set(name) => StoreAddressBookName::Set(name),
        },
        business_name: observation.business_name,
        profile_name: observation.profile_name,
        details: observation.details,
        source: match observation.source {
            ObservationSource::AddressBookEvent => StoreObservationSource::AddressBookEvent,
            ObservationSource::Snapshot => StoreObservationSource::Snapshot,
            ObservationSource::Message => StoreObservationSource::Message,
            ObservationSource::Profile => StoreObservationSource::Profile,
        },
        line_phone: observation.line_phone,
        observed_at: observation.observed_at,
    }
}

fn store_code(error: &StoreError) -> &'static str {
    match error {
        StoreError::Domain(DomainError::NotFound { .. }) => "not_found",
        StoreError::Domain(DomainError::Conflict { .. }) => "conflict",
        StoreError::Domain(DomainError::Validation { .. }) => "validation",
        StoreError::Domain(DomainError::InvalidId { .. }) => "invalid_id",
        StoreError::Domain(_) => "domain",
        StoreError::Sqlite(_) => "database",
        StoreError::WriterClosed => "writer_closed",
        StoreError::OpenFailed { .. } => "open_failed",
        StoreError::Internal(_) => "internal",
        StoreError::PublicationKeyReused { .. } => "publication_key_reused",
        StoreError::FlowLimitPerOrg { .. } => "flow_limit",
        _ => "store",
    }
}

fn evolution_code(error: &EvolutionError) -> &'static str {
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

fn is_missing_or_conflict(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::Domain(DomainError::NotFound { .. } | DomainError::Conflict { .. })
    )
}

fn backoff_ms(failures: u32) -> i64 {
    let exponent = failures.saturating_sub(1).min(16);
    let factor = 1i64 << exponent;
    CONTACT_SYNC_RETRY_BASE_MS
        .saturating_mul(factor)
        .min(CONTACT_SYNC_RETRY_MAX_MS)
}

fn spread_for(integration: IntegrationId) -> i64 {
    let text = integration.to_string();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    i64::try_from(hash % (CONTACT_SYNC_DAY_MS as u64)).unwrap_or(0)
}

fn observation_allowed(
    connected: Option<&str>,
    cut: Option<i64>,
    line_changed: bool,
    observation: &StoreObservation,
) -> bool {
    if let (Some(connected), Some(line)) = (connected, observation.line_phone.as_deref())
        && line != connected
    {
        return false;
    }
    if line_changed
        && matches!(
            (connected, observation.line_phone.as_deref()),
            (Some(_), Some(_))
        )
    {
        return true;
    }
    cut.is_none_or(|cut| observation.observed_at >= cut)
}

async fn wait_stop(stop: &mut watch::Receiver<bool>) {
    if *stop.borrow() {
        return;
    }
    let _ = stop.changed().await;
}

fn stop_requested(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow() || stop.has_changed().is_err()
}

async fn event_loop(state: ServerState, mut stop: watch::Receiver<bool>) {
    let sync = state.contact_sync().clone();
    loop {
        for (key, pending) in sync.take_pending() {
            flush_pending(&state, key, pending).await;
        }
        if stop_requested(&stop) {
            if sync.pending_len() == 0 {
                break;
            }
            continue;
        }
        tokio::select! {
            biased;
            _ = stop.changed() => {}
            _ = sync.inner.events_wake.notified() => {}
            _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {}
        }
        tokio::select! {
            biased;
            _ = stop.changed() => {}
            _ = tokio::time::sleep(CONTACT_EVENT_COALESCE) => {}
        }
    }
}

async fn flush_pending(state: &ServerState, key: ChannelKey, pending: Pending) {
    let (org, integration) = key;
    let count = pending.observations.len();
    let outcome = write_pending(state, org, integration, &pending.observations).await;
    match outcome {
        Ok(()) => {
            tracing::debug!(
                target: "poph_server::contact_sync",
                org = %org,
                integration = %integration,
                count,
                "contact events stored"
            );
        }
        Err(code) => {
            tracing::warn!(
                target: "poph_server::contact_sync",
                org = %org,
                integration = %integration,
                count,
                code,
                "contact event write failed"
            );
        }
    }
    let ok = outcome.is_ok();
    for waiter in pending.waiters {
        let _ = waiter.send(if ok { Ok(()) } else { Err(()) });
    }
}

async fn write_pending(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
    observations: &BTreeMap<String, StoreObservation>,
) -> Result<(), &'static str> {
    let Some(details) = load_channel_details(state, org, integration) else {
        return Ok(());
    };
    let now = state.store.now();
    let sync_state = state
        .store
        .contacts()
        .sync_state(org, integration)
        .map_err(|error| store_code(&error))?;
    if sync_state.paused {
        return Ok(());
    }
    let report = match state.store.contacts().apply_connected_line(
        org,
        integration,
        details.phone.as_deref(),
        now,
    ) {
        Ok(report) => report,
        Err(error) if is_missing_or_conflict(&error) => return Ok(()),
        Err(error) => return Err(store_code(&error)),
    };
    let cut = report.ignore_before.or(sync_state.ignore_before);
    let line_changed = report.deleted > 0;
    let filtered: Vec<StoreObservation> = observations
        .values()
        .filter(|observation| {
            observation_allowed(details.phone.as_deref(), cut, line_changed, observation)
        })
        .cloned()
        .collect();
    if filtered.is_empty() {
        return Ok(());
    }
    for chunk in filtered.chunks(CONTACT_SYNC_BLOCK_SIZE) {
        match state
            .store
            .contacts()
            .apply_observations(org, integration, chunk)
        {
            Ok(_) => {}
            Err(error) if is_missing_or_conflict(&error) => return Ok(()),
            Err(error) => return Err(store_code(&error)),
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

async fn sync_loop(state: ServerState, mut stop: watch::Receiver<bool>) {
    let sync = state.contact_sync().clone();
    let mut in_flight: HashMap<ChannelKey, JoinHandle<()>> = HashMap::new();
    let mut ticker = tokio::time::interval(CONTACT_SYNC_TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    loop {
        in_flight.retain(|_, handle| !handle.is_finished());
        if stop_requested(&stop) {
            break;
        }
        let now = state.store.now();
        for channel in state.whatsapp_resolver().all() {
            let key = (channel.org, channel.integration);
            if in_flight.contains_key(&key) {
                continue;
            }
            if !state.cluster().owns_org(&channel.org.to_string()) {
                continue;
            }
            let Some(details) = load_channel_details(&state, channel.org, channel.integration)
            else {
                continue;
            };
            let Ok(sync_state) = state
                .store
                .contacts()
                .sync_state(channel.org, channel.integration)
            else {
                continue;
            };
            let manual = sync_state.requested_at.is_some();
            if sync_state.paused && !manual {
                sync.clear_trigger(key);
                continue;
            }
            let runtime = sync.runtime(key);
            let due = manual
                || sync_state.paused
                || runtime.due_trigger
                || due_by_state(&sync_state, &runtime, key, now);
            if !due {
                continue;
            }
            sync.clear_trigger(key);
            let handle = tokio::spawn(run_sync(state.clone(), channel, details, stop.clone()));
            in_flight.insert(key, handle);
        }
        tokio::select! {
            biased;
            _ = stop.changed() => {}
            _ = sync.inner.sync_wake.notified() => {}
            _ = ticker.tick() => {}
        }
    }
    for (_, handle) in in_flight {
        let _ = handle.await;
    }
}

fn due_by_state(
    sync_state: &ContactSyncState,
    runtime: &Runtime,
    key: ChannelKey,
    now: i64,
) -> bool {
    match sync_state.state.as_str() {
        "never" => true,
        "error" => runtime.next_attempt_at.is_none_or(|at| now >= at),
        "syncing" => sync_state.lease_until.is_none_or(|until| until <= now),
        "ok" => match sync_state.last_completed_at {
            Some(last) => {
                let due = last
                    .saturating_add(CONTACT_SYNC_DAY_MS)
                    .saturating_add(spread_for(key.1));
                now >= due
            }
            None => true,
        },
        _ => false,
    }
}

enum SyncResult {
    Done {
        total: u32,
        hidden: u32,
        blocks: u32,
    },
    Stopped,
    Failed {
        code: &'static str,
        total: u32,
        hidden: u32,
    },
    Lost,
}

async fn run_sync(
    state: ServerState,
    channel: EvolutionChannel,
    details: ChannelDetails,
    mut stop: watch::Receiver<bool>,
) {
    let org = channel.org;
    let integration = channel.integration;
    let key = (org, integration);
    let sync = state.contact_sync().clone();
    let now = state.store.now();
    let reservation =
        match state
            .store
            .contacts()
            .reserve_sync(org, integration, now, CONTACT_SYNC_LEASE_MS)
        {
            Ok(Some(reservation)) => reservation,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::contact_sync",
                    org = %org,
                    integration = %integration,
                    code = store_code(&error),
                    "contact sync reservation failed"
                );
                return;
            }
        };
    match execute_sync(&state, &channel, details, &reservation, &mut stop).await {
        SyncResult::Done {
            total,
            hidden,
            blocks,
        } => {
            let finished_at = state.store.now();
            let completion = SyncCompletion {
                ok: true,
                total,
                hidden,
                error_code: None,
            };
            match state.store.contacts().finish_sync(
                org,
                integration,
                &reservation,
                completion,
                finished_at,
            ) {
                Ok(()) => {
                    sync.note_success(key);
                    tracing::info!(
                        target: "poph_server::contact_sync",
                        org = %org,
                        integration = %integration,
                        total,
                        hidden,
                        blocks,
                        "contact sync finished"
                    );
                }
                Err(error) => {
                    tracing::warn!(
                        target: "poph_server::contact_sync",
                        org = %org,
                        integration = %integration,
                        code = store_code(&error),
                        total,
                        hidden,
                        "contact sync completion failed"
                    );
                }
            }
        }
        SyncResult::Stopped => {
            let finished_at = state.store.now();
            let completion = SyncCompletion {
                ok: false,
                total: 0,
                hidden: 0,
                error_code: Some("stopped"),
            };
            let _ = state.store.contacts().finish_sync(
                org,
                integration,
                &reservation,
                completion,
                finished_at,
            );
            tracing::info!(
                target: "poph_server::contact_sync",
                org = %org,
                integration = %integration,
                "contact sync interrupted at shutdown"
            );
        }
        SyncResult::Failed {
            code,
            total,
            hidden,
        } => {
            let finished_at = state.store.now();
            let completion = SyncCompletion {
                ok: false,
                total,
                hidden,
                error_code: Some(code),
            };
            let _ = state.store.contacts().finish_sync(
                org,
                integration,
                &reservation,
                completion,
                finished_at,
            );
            sync.note_failure(key, finished_at);
            tracing::warn!(
                target: "poph_server::contact_sync",
                org = %org,
                integration = %integration,
                code,
                total,
                hidden,
                "contact sync failed"
            );
        }
        SyncResult::Lost => {
            tracing::debug!(
                target: "poph_server::contact_sync",
                org = %org,
                integration = %integration,
                "contact sync reservation lost"
            );
        }
    }
}

async fn execute_sync(
    state: &ServerState,
    channel: &EvolutionChannel,
    details: ChannelDetails,
    reservation: &poph_store::SyncReservation,
    stop: &mut watch::Receiver<bool>,
) -> SyncResult {
    let org = channel.org;
    let integration = channel.integration;
    let Some(client) = channel.client.clone() else {
        return SyncResult::Failed {
            code: "no_client",
            total: 0,
            hidden: 0,
        };
    };
    if stop_requested(stop) {
        return SyncResult::Stopped;
    }
    let now = state.store.now();
    let line = match state
        .store
        .contacts()
        .apply_connected_line_with_reservation(
            org,
            integration,
            reservation,
            details.phone.as_deref(),
            now,
        ) {
        Ok(report) => report,
        Err(error) if is_missing_or_conflict(&error) => return SyncResult::Lost,
        Err(error) => {
            return SyncResult::Failed {
                code: store_code(&error),
                total: 0,
                hidden: 0,
            };
        }
    };
    let cut = line.ignore_before;
    let line_changed = line.deleted > 0;
    let observed_at = state.store.now();
    let fetched = tokio::select! {
        biased;
        _ = wait_stop(stop) => return SyncResult::Stopped,
        result = client.find_contacts(details.phone.as_deref(), observed_at) => result,
    };
    let observations = match fetched {
        Ok(observations) => observations,
        Err(error) => {
            return SyncResult::Failed {
                code: evolution_code(&error),
                total: 0,
                hidden: 0,
            };
        }
    };
    let filtered: Vec<StoreObservation> = observations
        .into_iter()
        .map(to_store)
        .filter(|observation| {
            observation_allowed(details.phone.as_deref(), cut, line_changed, observation)
        })
        .collect();
    let total = u32::try_from(filtered.len()).unwrap_or(u32::MAX);
    let hidden = u32::try_from(filtered.iter().filter(|item| item.phone.is_none()).count())
        .unwrap_or(u32::MAX);
    let blocks = filtered.len().div_ceil(CONTACT_SYNC_BLOCK_SIZE);
    let mut processed = 0u32;
    for (index, chunk) in filtered.chunks(CONTACT_SYNC_BLOCK_SIZE).enumerate() {
        if stop_requested(stop) {
            return SyncResult::Stopped;
        }
        match state
            .store
            .contacts()
            .apply_sync_batch(org, integration, reservation, chunk)
        {
            Ok(_) => {
                processed =
                    processed.saturating_add(u32::try_from(chunk.len()).unwrap_or(u32::MAX));
            }
            Err(error) if is_missing_or_conflict(&error) => return SyncResult::Lost,
            Err(error) => {
                return SyncResult::Failed {
                    code: store_code(&error),
                    total: processed,
                    hidden: 0,
                };
            }
        }
        if index + 1 < blocks {
            tokio::select! {
                biased;
                _ = wait_stop(stop) => return SyncResult::Stopped,
                _ = tokio::time::sleep(CONTACT_SYNC_BLOCK_PAUSE) => {}
            }
        }
    }
    if stop_requested(stop) {
        return SyncResult::Stopped;
    }
    SyncResult::Done {
        total,
        hidden,
        blocks: u32::try_from(blocks).unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_observation(key: &str, name: StoreAddressBookName, at: i64) -> StoreObservation {
        StoreObservation {
            external_key: key.to_owned(),
            phone: Some(key.to_owned()),
            alias: None,
            address_book_name: name,
            business_name: None,
            profile_name: None,
            details: None,
            source: StoreObservationSource::AddressBookEvent,
            line_phone: None,
            observed_at: at,
        }
    }

    #[test]
    fn merge_keeps_newest_name_and_fills_missing_fields() {
        let mut older = store_observation(
            "5511990000001",
            StoreAddressBookName::Set("Older Name".to_owned()),
            100,
        );
        older.profile_name = Some("Profile Older".to_owned());
        older.line_phone = Some("5511000000001".to_owned());
        let newer = StoreObservation {
            external_key: "5511990000001".to_owned(),
            phone: Some("5511990000001".to_owned()),
            alias: Some("100000000000001@lid".to_owned()),
            address_book_name: StoreAddressBookName::Keep,
            business_name: Some("Fictional Business".to_owned()),
            profile_name: None,
            details: None,
            source: StoreObservationSource::AddressBookEvent,
            line_phone: Some("5511000000001".to_owned()),
            observed_at: 200,
        };
        let merged = merge_observations(older, newer);
        assert_eq!(
            merged.address_book_name,
            StoreAddressBookName::Set("Older Name".to_owned())
        );
        assert_eq!(merged.profile_name.as_deref(), Some("Profile Older"));
        assert_eq!(merged.business_name.as_deref(), Some("Fictional Business"));
        assert_eq!(merged.alias.as_deref(), Some("100000000000001@lid"));
        assert_eq!(merged.observed_at, 200);
        let replaced = merge_observations(
            merged.clone(),
            store_observation(
                "5511990000001",
                StoreAddressBookName::Set("Newer Name".to_owned()),
                300,
            ),
        );
        assert_eq!(
            replaced.address_book_name,
            StoreAddressBookName::Set("Newer Name".to_owned())
        );
        let replayed = merge_observations(replaced.clone(), replaced.clone());
        assert_eq!(replayed, replaced);
        let late = merge_observations(
            replaced.clone(),
            store_observation(
                "5511990000001",
                StoreAddressBookName::Set("Late Old Name".to_owned()),
                250,
            ),
        );
        assert_eq!(late.address_book_name, replaced.address_book_name);
    }

    #[test]
    fn observation_key_prefers_digits_phone_then_external_key() {
        let with_phone = ContactObservation {
            external_key: "100000000000001@lid".to_owned(),
            phone: Some("+55 11 99000-0001".to_owned()),
            alias: Some("100000000000001@lid".to_owned()),
            address_book_name: AddressBookName::Keep,
            business_name: None,
            profile_name: None,
            details: None,
            source: ObservationSource::AddressBookEvent,
            line_phone: None,
            observed_at: 1,
        };
        assert_eq!(observation_key(&with_phone), "phone:5511990000001");
        let lid_only = ContactObservation {
            external_key: "100000000000002@lid".to_owned(),
            phone: None,
            alias: Some("100000000000002@lid".to_owned()),
            address_book_name: AddressBookName::Keep,
            business_name: None,
            profile_name: None,
            details: None,
            source: ObservationSource::AddressBookEvent,
            line_phone: None,
            observed_at: 1,
        };
        assert_eq!(observation_key(&lid_only), "key:100000000000002@lid");
    }

    #[test]
    fn retry_backoff_grows_and_caps() {
        assert_eq!(backoff_ms(1), CONTACT_SYNC_RETRY_BASE_MS);
        assert_eq!(backoff_ms(2), CONTACT_SYNC_RETRY_BASE_MS * 2);
        assert_eq!(backoff_ms(3), CONTACT_SYNC_RETRY_BASE_MS * 4);
        assert!(backoff_ms(4) > backoff_ms(3));
        assert_eq!(backoff_ms(100), CONTACT_SYNC_RETRY_MAX_MS);
    }

    #[test]
    fn observation_allowed_ignores_old_line_and_records_before_cut() {
        let mut observation = store_observation("5511990000001", StoreAddressBookName::Keep, 1_000);
        observation.line_phone = Some("5511000000001".to_owned());
        assert!(observation_allowed(
            Some("5511000000001"),
            Some(500),
            false,
            &observation
        ));
        assert!(!observation_allowed(
            Some("5511000000002"),
            None,
            false,
            &observation
        ));
        assert!(!observation_allowed(
            Some("5511000000001"),
            Some(2_000),
            false,
            &observation
        ));
        observation.line_phone = None;
        assert!(!observation_allowed(
            Some("5511000000001"),
            Some(2_000),
            false,
            &observation
        ));
        let mut new_line = observation.clone();
        new_line.line_phone = Some("5511000000002".to_owned());
        assert!(observation_allowed(
            Some("5511000000002"),
            Some(2_000),
            true,
            &new_line
        ));
    }

    #[test]
    fn daily_schedule_waits_for_a_day_and_spreads_channels() {
        let state = ContactSyncState {
            state: "ok".to_owned(),
            paused: false,
            ignore_before: None,
            last_completed_at: Some(1_000_000_000_000),
            total: 1,
            hidden: 0,
            error_code: None,
            requested_at: None,
            lease_until: None,
        };
        let runtime = Runtime::default();
        let integration = IntegrationId::generate();
        let spread = spread_for(integration);
        let due_at = 1_000_000_000_000 + CONTACT_SYNC_DAY_MS + spread;
        assert!(!due_by_state(
            &state,
            &runtime,
            (OrgId::generate(), integration),
            due_at - 1
        ));
        assert!(due_by_state(
            &state,
            &runtime,
            (OrgId::generate(), integration),
            due_at
        ));
    }
}
