use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use poph_evolution::avatar::download_with_base;
use poph_evolution::{
    AvatarError, CdnPolicy, EvolutionClient, EvolutionError, ValidatedImage, download, oe_expired,
};
use poph_files::avatar;
use poph_retention::RetentionError;
use poph_retention::avatars::{AvatarSweepReport, sweep};
pub use poph_store::AvatarKind;
use poph_store::{
    AvatarAges, AvatarChange, AvatarImage, AvatarKey, AvatarLimits, AvatarSource, Conversation,
    FilterConversations, Page, Store,
};
use poph_types::{AgentId, AvatarMetrics, IntegrationId, OrgId};
use serde_json::Value;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::{JoinHandle, JoinSet};

use crate::ServerState;

pub const AVATAR_QUEUE_CAPACITY: usize = 512;
pub const AVATAR_RECENT_WINDOW_MS: i64 = 10 * 60 * 1000;
pub const AVATAR_SWEEP_INTERVAL: Duration = Duration::from_secs(3600);
pub const AVATAR_REQUEST_BATCH_LIMIT: usize = 50;
pub const AVATAR_LIST_REQUEST_BATCH_LIMIT: usize = 200;

const MAX_CANDIDATES: usize = 2;
const CONVERSATION_PAGE_LIMIT: u32 = 200;
const MAX_CHAT_ALIAS_MESSAGES: u32 = 1000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarRequest {
    pub org: OrgId,
    pub integration: IntegrationId,
    pub kind: AvatarKind,
    pub key: String,
}

impl AvatarRequest {
    pub fn new(
        org: OrgId,
        integration: IntegrationId,
        kind: AvatarKind,
        key: impl Into<String>,
    ) -> Self {
        Self {
            org,
            integration,
            kind,
            key: key.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Ready,
    Same,
    Absent,
    Failed(&'static str),
    Skipped(&'static str),
}

impl Outcome {
    fn code(self) -> &'static str {
        match self {
            Outcome::Ready => "ready",
            Outcome::Same => "same",
            Outcome::Absent => "absent",
            Outcome::Failed(code) => code,
            Outcome::Skipped(code) => code,
        }
    }

    fn count(self, metrics: &AvatarMetrics) {
        match self {
            Outcome::Ready => metrics.refresh_ready.increment(1),
            Outcome::Same => metrics.refresh_same.increment(1),
            Outcome::Absent => metrics.refresh_absent.increment(1),
            Outcome::Failed(_) => metrics.refresh_failed.increment(1),
            Outcome::Skipped(_) => metrics.refresh_skipped.increment(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RecentKey {
    org: OrgId,
    integration: IntegrationId,
    kind: &'static str,
    key: String,
}

struct IntegrationTokens {
    minute: f64,
    minute_at: i64,
    day: f64,
    day_at: i64,
}

impl IntegrationTokens {
    fn new(now: i64, per_minute: u32, per_day: u32) -> Self {
        Self {
            minute: f64::from(per_minute),
            minute_at: now,
            day: f64::from(per_day),
            day_at: now,
        }
    }

    fn refill(&mut self, now: i64, per_minute: u32, per_day: u32) {
        if now > self.minute_at {
            let elapsed = (now - self.minute_at) as f64;
            self.minute = (self.minute + elapsed * f64::from(per_minute) / 60_000.0)
                .min(f64::from(per_minute));
            self.minute_at = now;
        }
        if now > self.day_at {
            let elapsed = (now - self.day_at) as f64;
            self.day =
                (self.day + elapsed * f64::from(per_day) / 86_400_000.0).min(f64::from(per_day));
            self.day_at = now;
        }
    }
}

type IntegrationKey = (OrgId, IntegrationId);
type IntegrationLocks = Mutex<HashMap<IntegrationKey, Weak<tokio::sync::Mutex<()>>>>;
type IntegrationRateLimits = Mutex<HashMap<IntegrationKey, IntegrationTokens>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueClass {
    Conversation,
    List,
}

pub struct AvatarSync {
    sender: mpsc::Sender<AvatarRequest>,
    list_sender: mpsc::Sender<AvatarRequest>,
    receiver: Mutex<Option<mpsc::Receiver<AvatarRequest>>>,
    list_receiver: Mutex<Option<mpsc::Receiver<AvatarRequest>>>,
    recent: Mutex<HashMap<RecentKey, i64>>,
    list_recent: Mutex<HashMap<RecentKey, i64>>,
    metrics: AvatarMetrics,
    enabled: bool,
    store: Arc<Store>,
    integration_locks: IntegrationLocks,
    rate_limits: IntegrationRateLimits,
}

impl AvatarSync {
    pub(crate) fn new(store: Arc<Store>, metrics: AvatarMetrics, enabled: bool) -> Self {
        let (sender, receiver) = mpsc::channel(AVATAR_QUEUE_CAPACITY);
        let (list_sender, list_receiver) = mpsc::channel(AVATAR_QUEUE_CAPACITY);
        Self {
            sender,
            list_sender,
            receiver: Mutex::new(Some(receiver)),
            list_receiver: Mutex::new(Some(list_receiver)),
            recent: Mutex::new(HashMap::new()),
            list_recent: Mutex::new(HashMap::new()),
            metrics,
            enabled,
            store,
            integration_locks: Mutex::new(HashMap::new()),
            rate_limits: Mutex::new(HashMap::new()),
        }
    }

    pub fn request(
        &self,
        org: OrgId,
        integration: IntegrationId,
        kind: AvatarKind,
        key: impl Into<String>,
    ) -> bool {
        self.enqueue(
            AvatarRequest::new(org, integration, kind, key),
            QueueClass::Conversation,
        )
    }

    pub fn request_list(
        &self,
        org: OrgId,
        integration: IntegrationId,
        kind: AvatarKind,
        key: impl Into<String>,
    ) -> bool {
        self.enqueue(
            AvatarRequest::new(org, integration, kind, key),
            QueueClass::List,
        )
    }

    pub fn request_batch(&self, requests: &[AvatarRequest]) -> usize {
        requests
            .iter()
            .take(AVATAR_REQUEST_BATCH_LIMIT)
            .filter(|request| self.enqueue((*request).clone(), QueueClass::Conversation))
            .count()
    }

    pub fn request_many(&self, requests: impl IntoIterator<Item = AvatarRequest>) -> usize {
        requests
            .into_iter()
            .take(AVATAR_REQUEST_BATCH_LIMIT)
            .filter(|request| self.enqueue(request.clone(), QueueClass::Conversation))
            .count()
    }

    pub fn request_list_many(&self, requests: impl IntoIterator<Item = AvatarRequest>) -> usize {
        requests
            .into_iter()
            .take(AVATAR_LIST_REQUEST_BATCH_LIMIT)
            .filter(|request| self.enqueue(request.clone(), QueueClass::List))
            .count()
    }

    fn retain_recent(map: &mut HashMap<RecentKey, i64>, now: i64) {
        map.retain(|_, seen| now.saturating_sub(*seen) < AVATAR_RECENT_WINDOW_MS);
    }

    fn enqueue(&self, request: AvatarRequest, class: QueueClass) -> bool {
        if !self.enabled {
            self.metrics.refresh_skipped.increment(1);
            return false;
        }
        let now = self.store.now();
        let recent_key = RecentKey {
            org: request.org,
            integration: request.integration,
            kind: request.kind.as_text(),
            key: request.key.clone(),
        };
        let mut recent = self
            .recent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        Self::retain_recent(&mut recent, now);
        if recent.contains_key(&recent_key) {
            drop(recent);
            self.metrics.refresh_skipped.increment(1);
            return false;
        }
        let mut list_recent = None;
        if class == QueueClass::List {
            let mut guard = self
                .list_recent
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            Self::retain_recent(&mut guard, now);
            if guard.contains_key(&recent_key) {
                drop(guard);
                drop(recent);
                self.metrics.refresh_skipped.increment(1);
                return false;
            }
            list_recent = Some(guard);
        }
        let sender = match class {
            QueueClass::Conversation => &self.sender,
            QueueClass::List => &self.list_sender,
        };
        match sender.try_send(request) {
            Ok(()) => {
                match class {
                    QueueClass::Conversation => {
                        recent.insert(recent_key, now);
                    }
                    QueueClass::List => {
                        if let Some(guard) = list_recent.as_mut() {
                            guard.insert(recent_key, now);
                        }
                    }
                }
                true
            }
            Err(mpsc::error::TrySendError::Full(_)) => {
                drop(list_recent);
                drop(recent);
                self.metrics.queue_drops.increment(1);
                false
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                drop(list_recent);
                drop(recent);
                self.metrics.refresh_skipped.increment(1);
                false
            }
        }
    }

    fn take_receivers(
        &self,
    ) -> Option<(mpsc::Receiver<AvatarRequest>, mpsc::Receiver<AvatarRequest>)> {
        let receiver = self
            .receiver
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()?;
        let list_receiver = self
            .list_receiver
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()?;
        Some((receiver, list_receiver))
    }

    fn integration_lock(
        &self,
        org: OrgId,
        integration: IntegrationId,
    ) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .integration_locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        locks.retain(|_, held| held.upgrade().is_some());
        if let Some(held) = locks.get(&(org, integration)).and_then(Weak::upgrade) {
            return held;
        }
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        locks.insert((org, integration), Arc::downgrade(&lock));
        lock
    }

    fn rate_ready(
        &self,
        org: OrgId,
        integration: IntegrationId,
        now: i64,
        per_minute: u32,
        per_day: u32,
    ) -> bool {
        let mut limits = self
            .rate_limits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let tokens = limits
            .entry((org, integration))
            .or_insert_with(|| IntegrationTokens::new(now, per_minute, per_day));
        tokens.refill(now, per_minute, per_day);
        tokens.minute >= 1.0 && tokens.day >= 1.0
    }

    fn rate_take(
        &self,
        org: OrgId,
        integration: IntegrationId,
        now: i64,
        per_minute: u32,
        per_day: u32,
    ) {
        let mut limits = self
            .rate_limits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let tokens = limits
            .entry((org, integration))
            .or_insert_with(|| IntegrationTokens::new(now, per_minute, per_day));
        tokens.refill(now, per_minute, per_day);
        if tokens.minute >= 1.0 && tokens.day >= 1.0 {
            tokens.minute -= 1.0;
            tokens.day -= 1.0;
        }
    }
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
    start_with_interval(state, AVATAR_SWEEP_INTERVAL)
}

pub fn start_with_interval(
    state: &ServerState,
    sweep_interval: Duration,
) -> Option<JoinHandle<()>> {
    if !state.config.avatars.enabled {
        return None;
    }
    let (receiver, list_receiver) = state.avatar_sync.take_receivers()?;
    let state = state.clone();
    let concurrency = usize::try_from(state.config.avatars.concurrency)
        .unwrap_or(1)
        .max(1);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    Some(tokio::spawn(async move {
        let mut receiver = receiver;
        let mut list_receiver = list_receiver;
        let initial = state.clone();
        let initial_outcome = tokio::task::spawn_blocking(move || sweep_once(&initial)).await;
        log_sweep(initial_outcome);
        let mut ticker =
            tokio::time::interval_at(tokio::time::Instant::now() + sweep_interval, sweep_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut tasks = JoinSet::new();
        loop {
            while tasks.try_join_next().is_some() {}
            tokio::select! {
                biased;
                _ = ticker.tick() => {
                    let state = state.clone();
                    let outcome =
                        tokio::task::spawn_blocking(move || sweep_once(&state)).await;
                    log_sweep(outcome);
                }
                request = receiver.recv() => {
                    let Some(request) = request else {
                        break;
                    };
                    let Ok(permit) = Arc::clone(&semaphore).acquire_owned().await else {
                        break;
                    };
                    let state = state.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        process_request(&state, request).await;
                    });
                }
                request = list_receiver.recv() => {
                    let Some(request) = request else {
                        break;
                    };
                    let Ok(permit) = Arc::clone(&semaphore).acquire_owned().await else {
                        break;
                    };
                    let state = state.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        process_request(&state, request).await;
                    });
                }
            }
        }
        tasks.abort_all();
    }))
}

pub fn sweep_once(state: &ServerState) -> Result<AvatarSweepReport, RetentionError> {
    let folder = state.config.avatars_folder();
    let report = sweep(state.store.as_ref(), &folder, false)?;
    refresh_stored_bytes(state);
    Ok(report)
}

fn log_sweep(outcome: Result<Result<AvatarSweepReport, RetentionError>, tokio::task::JoinError>) {
    match outcome {
        Ok(Ok(_)) => {
            tracing::info!(
                target: "poph_server::avatar_sync",
                outcome = "sweep",
                "avatar sweep finished"
            );
        }
        _ => {
            tracing::warn!(
                target: "poph_server::avatar_sync",
                outcome = "sweep_failed",
                "avatar sweep failed"
            );
        }
    }
}

async fn process_request(state: &ServerState, request: AvatarRequest) {
    let started = Instant::now();
    let org = request.org;
    let integration = request.integration;
    let kind = request.kind;
    let outcome = run_refresh(state, &request).await;
    outcome.count(&state.metrics.avatars);
    let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    tracing::info!(
        target: "poph_server::avatar_sync",
        org = %org,
        integration = %integration,
        kind = kind.as_text(),
        outcome = outcome.code(),
        latency_ms = latency_ms,
        "avatar refresh finished"
    );
}

async fn run_refresh(state: &ServerState, request: &AvatarRequest) -> Outcome {
    let org = request.org;
    let integration = request.integration;
    let lock = state.avatar_sync.integration_lock(org, integration);
    let _guard = lock.lock().await;
    let now = state.store.now();
    match request.kind {
        AvatarKind::Contact => refresh_contact(state, request, now).await,
        AvatarKind::Account => refresh_account(state, request, now).await,
    }
}

struct IntegrationInfo {
    agent_id: AgentId,
    connection_state: String,
    phone: Option<String>,
}

enum IntegrationCheck {
    Ready(IntegrationInfo),
    Skipped(Outcome),
}

fn load_integration(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
) -> IntegrationCheck {
    let channel = match state.store.channel_integration(org, integration) {
        Ok(Some(channel)) => channel,
        Ok(None) => {
            return IntegrationCheck::Skipped(Outcome::Skipped("skipped_missing_integration"));
        }
        Err(_) => return IntegrationCheck::Skipped(Outcome::Skipped("skipped_store")),
    };
    if channel.kind != "whatsapp" {
        return IntegrationCheck::Skipped(Outcome::Skipped("skipped_not_whatsapp"));
    }
    if channel.status == "archived" {
        return IntegrationCheck::Skipped(Outcome::Skipped("skipped_archived_integration"));
    }
    match state
        .store
        .get_integration(org, channel.agent_id, integration)
    {
        Ok(admin) => {
            let phone = admin
                .configuration
                .get("phone")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned);
            IntegrationCheck::Ready(IntegrationInfo {
                agent_id: channel.agent_id,
                connection_state: admin.connection_state,
                phone,
            })
        }
        Err(_) => IntegrationCheck::Skipped(Outcome::Skipped("skipped_missing_integration")),
    }
}

fn connection_usable(connection_state: &str) -> bool {
    let state = connection_state.trim();
    !state.eq_ignore_ascii_case("disconnected") && !state.eq_ignore_ascii_case("awaiting_scan")
}

async fn refresh_contact(state: &ServerState, request: &AvatarRequest, now: i64) -> Outcome {
    let org = request.org;
    let integration = request.integration;
    let key = AvatarKey::contact(integration, request.key.clone());
    let due = match state.store.avatars().needs_refresh(org, &key, now) {
        Ok(due) => due,
        Err(_) => return Outcome::Skipped("skipped_store"),
    };
    if !due {
        return Outcome::Skipped("skipped_not_due");
    }
    let config = &state.config.avatars;
    let per_minute = config.per_integration_per_minute;
    let per_day = config.per_integration_per_day;
    if !state
        .avatar_sync
        .rate_ready(org, integration, now, per_minute, per_day)
    {
        return Outcome::Skipped("skipped_rate_limit");
    }
    match state.store.avatars().claim(org, &key, now) {
        Ok(true) => {}
        Ok(false) => return Outcome::Skipped("skipped_lease"),
        Err(_) => return Outcome::Skipped("skipped_store"),
    }
    let info = match load_integration(state, org, integration) {
        IntegrationCheck::Ready(info) => info,
        IntegrationCheck::Skipped(outcome) => return outcome,
    };
    if !connection_usable(&info.connection_state) {
        return Outcome::Skipped("skipped_connection_state");
    }
    let contact = state
        .store
        .avatars()
        .contact_for_refresh(org, integration, &request.key)
        .ok()
        .flatten();
    let conversation = find_contact_conversation(state, org, integration, &request.key);
    if conversation.is_none() && contact.is_none() {
        return Outcome::Skipped("skipped_no_conversation");
    }
    let mut candidates = Vec::with_capacity(MAX_CANDIDATES);
    if let Some(peer) = peer_jid(&request.key) {
        push_unique(&mut candidates, peer);
    }
    if let Some(contact) = &contact {
        if let Some(phone) = contact.phone.as_deref().and_then(peer_jid) {
            push_unique(&mut candidates, phone);
        }
        if let Some(key) = peer_jid(&contact.external_key) {
            push_unique(&mut candidates, key);
        }
        if let Some(alias) = contact.alias.as_deref().and_then(peer_jid) {
            push_unique(&mut candidates, alias);
        }
    }
    if candidates.is_empty() {
        return Outcome::Skipped("skipped_no_candidates");
    }
    if let Some(alias) = conversation
        .as_ref()
        .and_then(|conversation| conversation_alias(state, org, conversation))
        && let Some(jid) = peer_jid(&alias)
    {
        push_unique(&mut candidates, jid);
    }
    let Some(client) = state
        .whatsapp_resolver()
        .by_integration(org, integration)
        .and_then(|channel| channel.client)
    else {
        return Outcome::Skipped("skipped_client_unavailable");
    };
    state
        .avatar_sync
        .rate_take(org, integration, now, per_minute, per_day);
    refresh_with_client(state, request, &key, &client, &candidates, now).await
}

async fn refresh_account(state: &ServerState, request: &AvatarRequest, now: i64) -> Outcome {
    let org = request.org;
    let integration = request.integration;
    let info = match load_integration(state, org, integration) {
        IntegrationCheck::Ready(info) => info,
        IntegrationCheck::Skipped(outcome) => return outcome,
    };
    let Some(phone) = info.phone.clone() else {
        return Outcome::Skipped("skipped_no_candidates");
    };
    let Some(candidate) = peer_jid(&phone) else {
        return Outcome::Skipped("skipped_no_candidates");
    };
    let key = AvatarKey::account(integration, phone);
    let due = match state.store.avatars().needs_refresh(org, &key, now) {
        Ok(due) => due,
        Err(_) => return Outcome::Skipped("skipped_store"),
    };
    if !due {
        return Outcome::Skipped("skipped_not_due");
    }
    let config = &state.config.avatars;
    let per_minute = config.per_integration_per_minute;
    let per_day = config.per_integration_per_day;
    if !state
        .avatar_sync
        .rate_ready(org, integration, now, per_minute, per_day)
    {
        return Outcome::Skipped("skipped_rate_limit");
    }
    match state.store.avatars().claim(org, &key, now) {
        Ok(true) => {}
        Ok(false) => return Outcome::Skipped("skipped_lease"),
        Err(_) => return Outcome::Skipped("skipped_store"),
    }
    if !connection_usable(&info.connection_state) {
        return Outcome::Skipped("skipped_connection_state");
    }
    if find_account_conversation(state, org, integration, info.agent_id).is_none() {
        return Outcome::Skipped("skipped_no_conversation");
    }
    let Some(client) = state
        .whatsapp_resolver()
        .by_integration(org, integration)
        .and_then(|channel| channel.client)
    else {
        return Outcome::Skipped("skipped_client_unavailable");
    };
    state
        .avatar_sync
        .rate_take(org, integration, now, per_minute, per_day);
    let candidates = vec![candidate];
    refresh_with_client(state, request, &key, &client, &candidates, now).await
}

async fn refresh_with_client(
    state: &ServerState,
    request: &AvatarRequest,
    key: &AvatarKey,
    client: &EvolutionClient,
    candidates: &[String],
    now: i64,
) -> Outcome {
    let now_seconds = u64::try_from(now.max(0)).unwrap_or(0) / 1000;
    let mut stored_url: Option<String> = None;
    for candidate in candidates {
        match client.find_contact_picture(candidate).await {
            Ok(Some(url)) => {
                if !oe_expired(&url, now_seconds) {
                    stored_url = Some(url);
                    break;
                }
            }
            Ok(None) => {}
            Err(error) => {
                return fail(state, request.org, key, evolution_failure_code(&error), now).await;
            }
        }
    }
    if let Some(url) = stored_url {
        match download_candidate(state, &url).await {
            DownloadOutcome::Ready(image) => {
                return persist_image(state, request, key, image, AvatarSource::Stored, now).await;
            }
            DownloadOutcome::Expired => {
                return live_fallback(state, request, key, client, &candidates[0], now).await;
            }
            DownloadOutcome::Failed(code) => {
                return fail(state, request.org, key, code, now).await;
            }
        }
    }
    live_fallback(state, request, key, client, &candidates[0], now).await
}

async fn live_fallback(
    state: &ServerState,
    request: &AvatarRequest,
    key: &AvatarKey,
    client: &EvolutionClient,
    first_candidate: &str,
    now: i64,
) -> Outcome {
    let url = match client.profile_picture_url(first_candidate).await {
        Ok(Some(url)) => url,
        Ok(None) => return record_absent(state, request, key, now).await,
        Err(error) => {
            return fail(state, request.org, key, evolution_failure_code(&error), now).await;
        }
    };
    match download_candidate(state, &url).await {
        DownloadOutcome::Ready(image) => {
            persist_image(state, request, key, image, AvatarSource::Live, now).await
        }
        DownloadOutcome::Expired => fail(state, request.org, key, "failed_cdn_expired", now).await,
        DownloadOutcome::Failed(code) => fail(state, request.org, key, code, now).await,
    }
}

enum DownloadOutcome {
    Ready(ValidatedImage),
    Expired,
    Failed(&'static str),
}

async fn download_candidate(state: &ServerState, url: &str) -> DownloadOutcome {
    let policy = CdnPolicy {
        hosts: state.config.avatars.download_hosts.clone(),
        require_https: state.config.avatars.require_https,
    };
    state.metrics.avatars.cdn_downloads.increment(1);
    let result = match state.avatar_cdn_base() {
        Some(base) => download_with_base(url, &policy, base).await,
        None => download(url, &policy).await,
    };
    match result {
        Ok(image) => {
            if image.bytes.len() as u64 > state.config.avatars.max_bytes {
                DownloadOutcome::Failed("failed_cdn_size")
            } else {
                DownloadOutcome::Ready(image)
            }
        }
        Err(AvatarError::Expired) => DownloadOutcome::Expired,
        Err(error) => DownloadOutcome::Failed(cdn_failure_code(&error)),
    }
}

async fn persist_image(
    state: &ServerState,
    request: &AvatarRequest,
    key: &AvatarKey,
    image: ValidatedImage,
    source: AvatarSource,
    now: i64,
) -> Outcome {
    let org = request.org;
    let folder = state.config.avatars_folder();
    let bytes = image.bytes.clone();
    let written = tokio::task::spawn_blocking(move || avatar::write(&folder, org, &bytes)).await;
    let written = match written {
        Ok(Ok(written)) => written,
        _ => return fail(state, org, key, "failed_file_write", now).await,
    };
    let stored = AvatarImage {
        sha256: &written.sha256,
        mime: &image.mime,
        size_bytes: image.bytes.len() as u64,
        width: image.width,
        height: image.height,
        source,
    };
    let ages = AvatarAges::from_config(&state.config.avatars);
    match state
        .store
        .avatars()
        .record_ready(org, key, &stored, ages, now)
    {
        Ok(change) => {
            enforce_quota(state).await;
            refresh_stored_bytes(state);
            if change == AvatarChange::Changed {
                Outcome::Ready
            } else {
                Outcome::Same
            }
        }
        Err(_) => fail(state, org, key, "failed_store", now).await,
    }
}

async fn record_absent(
    state: &ServerState,
    request: &AvatarRequest,
    key: &AvatarKey,
    now: i64,
) -> Outcome {
    let ages = AvatarAges::from_config(&state.config.avatars);
    match state
        .store
        .avatars()
        .record_absent(request.org, key, ages, now)
    {
        Ok(_) => {
            enforce_quota(state).await;
            refresh_stored_bytes(state);
            Outcome::Absent
        }
        Err(_) => fail(state, request.org, key, "failed_store", now).await,
    }
}

async fn fail(
    state: &ServerState,
    org: OrgId,
    key: &AvatarKey,
    code: &'static str,
    now: i64,
) -> Outcome {
    let _ = state.store.avatars().record_failed(org, key, code, now);
    Outcome::Failed(code)
}

async fn enforce_quota(state: &ServerState) {
    let limits = AvatarLimits::from_config(&state.config.avatars);
    let store = Arc::clone(&state.store);
    let result = tokio::task::spawn_blocking(move || store.avatars().enforce_quota(&limits)).await;
    let eviction = match result {
        Ok(Ok(eviction)) => eviction,
        _ => return,
    };
    if eviction.entries > 0 {
        state.metrics.avatars.evictions.increment(eviction.entries);
    }
    if !eviction.hashes.is_empty() {
        let folder = state.config.avatars_folder();
        let _ = tokio::task::spawn_blocking(move || {
            for stored in eviction.hashes {
                let _ = avatar::remove(&folder, stored.org_id, &stored.sha256);
            }
        })
        .await;
    }
}

fn refresh_stored_bytes(state: &ServerState) {
    if let Ok(usage) = state.store.avatars().usage(None) {
        state
            .metrics
            .avatars
            .stored_bytes
            .set(i64::try_from(usage.bytes).unwrap_or(i64::MAX));
    }
}

fn find_contact_conversation(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
    key: &str,
) -> Option<Conversation> {
    let filter = FilterConversations {
        external_peer: Some(key.to_owned()),
        channel: Some("whatsapp".to_owned()),
        ..FilterConversations::default()
    };
    let mut after = None;
    loop {
        let page = Page {
            after,
            limit: CONVERSATION_PAGE_LIMIT,
        };
        let rows = state
            .store
            .conversations()
            .list_filter(org, &filter, page)
            .ok()?;
        if rows.is_empty() {
            return None;
        }
        if let Some(found) = rows
            .iter()
            .find(|conversation| conversation.integration_id == Some(integration))
        {
            return Some(found.clone());
        }
        if rows.len() < CONVERSATION_PAGE_LIMIT as usize {
            return None;
        }
        after = rows.last().map(|conversation| conversation.id.as_uuid());
    }
}

fn find_account_conversation(
    state: &ServerState,
    org: OrgId,
    integration: IntegrationId,
    agent_id: AgentId,
) -> Option<Conversation> {
    let mut after = None;
    loop {
        let rows = state
            .store
            .conversations()
            .list_by_agent_channel(org, agent_id, "whatsapp", after, CONVERSATION_PAGE_LIMIT)
            .ok()?;
        if rows.is_empty() {
            return None;
        }
        if let Some(found) = rows
            .iter()
            .find(|conversation| conversation.integration_id == Some(integration))
        {
            return Some(found.clone());
        }
        if rows.len() < CONVERSATION_PAGE_LIMIT as usize {
            return None;
        }
        after = rows.last().map(|conversation| conversation.id);
    }
}

fn conversation_alias(
    state: &ServerState,
    org: OrgId,
    conversation: &Conversation,
) -> Option<String> {
    let messages = state
        .store
        .messages()
        .last_set(org, conversation.id, MAX_CHAT_ALIAS_MESSAGES)
        .ok()?;
    for message in messages.into_iter().rev() {
        let Ok(Some(target)) = state
            .store
            .reactions()
            .target_for(org, conversation.id, message.id)
        else {
            continue;
        };
        if let Some(alias) = target
            .chat_alias
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
        {
            return Some(alias);
        }
    }
    None
}

fn peer_jid(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.len() > 128 {
        return None;
    }
    if let Some((local, server)) = value.split_once('@') {
        if local.is_empty() || server.contains('@') {
            return None;
        }
        if !matches!(
            server,
            "s.whatsapp.net" | "lid" | "g.us" | "broadcast" | "newsletter" | "c.us"
        ) {
            return None;
        }
        if !local
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'))
        {
            return None;
        }
        if !local.bytes().any(|byte| byte.is_ascii_digit()) {
            return None;
        }
        return Some(value.to_owned());
    }
    if !value.bytes().all(|byte| byte.is_ascii_digit())
        || !value.bytes().any(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some(format!("{value}@s.whatsapp.net"))
}

fn push_unique(candidates: &mut Vec<String>, candidate: String) {
    if !candidates.contains(&candidate) && candidates.len() < MAX_CANDIDATES {
        candidates.push(candidate);
    }
}

pub(crate) fn evolution_failure_code(error: &EvolutionError) -> &'static str {
    match error {
        EvolutionError::InvalidConfiguration(_) => "failed_evolution_invalid",
        EvolutionError::Response { .. } => "failed_evolution_response",
        EvolutionError::Network(reason) if reason.contains("timed out") => {
            "failed_evolution_timeout"
        }
        EvolutionError::Network(_) => "failed_evolution_network",
        EvolutionError::InvalidResponse(_) => "failed_evolution_invalid_response",
        EvolutionError::AttachmentTooLarge { .. }
        | EvolutionError::AttachmentExpired(_)
        | EvolutionError::ResponseTooLarge { .. }
        | EvolutionError::BlobUnreadable { .. } => "failed_evolution",
    }
}

fn cdn_failure_code(error: &AvatarError) -> &'static str {
    match error {
        AvatarError::InvalidUrl => "failed_cdn_invalid_url",
        AvatarError::UserInfo => "failed_cdn_userinfo",
        AvatarError::ExplicitPort => "failed_cdn_port",
        AvatarError::HostNotAllowed => "failed_cdn_host",
        AvatarError::SchemeNotAllowed => "failed_cdn_scheme",
        AvatarError::HttpsRequired => "failed_cdn_https",
        AvatarError::Status(_) => "failed_cdn_status",
        AvatarError::Expired => "failed_cdn_expired",
        AvatarError::TooLarge => "failed_cdn_size",
        AvatarError::Timeout => "failed_cdn_timeout",
        AvatarError::Network => "failed_cdn_network",
        AvatarError::Client => "failed_cdn_client",
        AvatarError::Empty => "failed_cdn_empty",
        AvatarError::UnsupportedType => "failed_cdn_type",
        AvatarError::InvalidImage => "failed_cdn_image",
        AvatarError::DimensionsTooLarge => "failed_cdn_dimensions",
    }
}
