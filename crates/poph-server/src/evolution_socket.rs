use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_evolution::{EventSocket, SocketEvent, SocketOptions};
use poph_types::config::EvolutionInbound;
use poph_types::{IntegrationId, OrgId};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;

use crate::evolution::{EventSource, EvolutionChannel, InstanceOwner, process_event};
use crate::evolution_catchup;
use crate::state::ServerState;

pub(crate) const PER_INSTANCE_QUEUE: usize = 256;
pub(crate) const INDEX_REFRESH: Duration = Duration::from_secs(30);
const LABEL_LIMIT: usize = 64;

#[derive(Default)]
struct Index {
    owned: HashMap<String, EvolutionChannel>,
    foreign: HashSet<String>,
}

#[derive(Default)]
struct CatchupEntry {
    running: bool,
    pending: bool,
    gap_floor: Option<i64>,
}

pub struct SupervisorHandle {
    wake: Notify,
    requested: AtomicU64,
    applied: AtomicU64,
    applied_tx: watch::Sender<u64>,
    active: AtomicBool,
    last_event: Mutex<HashMap<String, i64>>,
    routes: Mutex<Arc<Index>>,
    catchup: Mutex<HashMap<String, CatchupEntry>>,
    catchup_tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl Default for SupervisorHandle {
    fn default() -> Self {
        let (applied_tx, _) = watch::channel(0);
        Self {
            wake: Notify::new(),
            requested: AtomicU64::new(0),
            applied: AtomicU64::new(0),
            applied_tx,
            active: AtomicBool::new(false),
            last_event: Mutex::new(HashMap::new()),
            routes: Mutex::new(Arc::new(Index::default())),
            catchup: Mutex::new(HashMap::new()),
            catchup_tasks: Mutex::new(Vec::new()),
        }
    }
}

impl SupervisorHandle {
    pub fn wake(&self) -> u64 {
        let ticket = self.requested.fetch_add(1, Ordering::SeqCst) + 1;
        self.wake.notify_one();
        ticket
    }

    pub(crate) fn request_refresh(&self) -> Option<u64> {
        self.active.load(Ordering::SeqCst).then(|| self.wake())
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn activate(&self) {
        self.active.store(true, Ordering::SeqCst);
    }

    fn deactivate(&self) {
        self.active.store(false, Ordering::SeqCst);
        let _ = self.applied_tx.send(u64::MAX);
    }

    pub(crate) async fn wait_refreshed(&self, ticket: u64) {
        let mut receiver = self.applied_tx.subscribe();
        loop {
            if !self.is_active() || self.applied.load(Ordering::SeqCst) >= ticket {
                return;
            }
            if receiver.changed().await.is_err() {
                return;
            }
            let _ = receiver.borrow_and_update();
        }
    }

    async fn wait_refresh_settled(&self) {
        let mut receiver = self.applied_tx.subscribe();
        loop {
            if !self.is_active() {
                return;
            }
            let ticket = self.requested.load(Ordering::SeqCst);
            if self.applied.load(Ordering::SeqCst) >= ticket {
                return;
            }
            if receiver.changed().await.is_err() {
                return;
            }
            let _ = receiver.borrow_and_update();
        }
    }

    async fn wake_requested(&self) {
        self.wake.notified().await;
    }

    fn publish_index(&self, index: Arc<Index>, ticket: u64) {
        {
            let mut routes = self
                .routes
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            *routes = index;
        }
        let applied = self.applied.fetch_max(ticket, Ordering::SeqCst).max(ticket);
        let _ = self.applied_tx.send(applied);
    }

    fn current_route(&self, instance: &str) -> Option<EvolutionChannel> {
        let routes = self
            .routes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        routes.owned.get(instance).cloned()
    }

    fn is_foreign(&self, instance: &str) -> bool {
        let routes = self
            .routes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        routes.foreign.contains(instance)
    }

    pub fn record_event_at(&self, instance: &str, at_ms: i64) {
        let mut guard = self
            .last_event
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = guard.entry(instance.to_owned()).or_insert(at_ms);
        *entry = (*entry).max(at_ms);
    }

    fn forget_event_at(&self, instance: &str) {
        self.last_event
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(instance);
    }

    pub fn last_event_at(&self, instance: &str) -> Option<i64> {
        self.last_event
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(instance)
            .copied()
    }

    pub fn last_events(&self) -> HashMap<String, i64> {
        self.last_event
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    pub(crate) fn begin_catchup(&self, instance: &str) -> bool {
        let mut guard = self
            .catchup
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = guard.entry(instance.to_owned()).or_default();
        if entry.running {
            entry.pending = true;
            false
        } else {
            entry.running = true;
            true
        }
    }

    pub(crate) fn finish_catchup(&self, instance: &str) -> bool {
        let mut guard = self
            .catchup
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let Some(entry) = guard.get_mut(instance) else {
            return false;
        };
        if entry.pending {
            entry.pending = false;
            return true;
        }
        entry.running = false;
        false
    }

    pub(crate) fn record_gap_boundary(&self, instance: &str, at_ms: i64) {
        let mut guard = self
            .catchup
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let entry = guard.entry(instance.to_owned()).or_default();
        entry.gap_floor = Some(entry.gap_floor.map_or(at_ms, |current| current.min(at_ms)));
    }

    pub(crate) fn gap_boundary(&self, instance: &str) -> Option<i64> {
        self.catchup
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(instance)
            .and_then(|entry| entry.gap_floor)
    }

    pub(crate) fn clear_gap_boundary(&self, instance: &str, covered: i64) {
        let mut guard = self
            .catchup
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(entry) = guard.get_mut(instance)
            && entry.gap_floor == Some(covered)
        {
            entry.gap_floor = None;
        }
    }

    pub(crate) fn track_catchup_task(&self, join: JoinHandle<()>) {
        let mut guard = self
            .catchup_tasks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.retain(|handle| !handle.is_finished());
        guard.push(join);
    }

    fn abort_catchup_tasks(&self) {
        let mut guard = self
            .catchup_tasks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        for handle in guard.drain(..) {
            handle.abort();
        }
    }

    pub(crate) fn owned_channels(&self) -> Vec<EvolutionChannel> {
        self.routes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .owned
            .values()
            .cloned()
            .collect()
    }
}

pub struct SupervisorTask {
    stop: watch::Sender<bool>,
    join: JoinHandle<()>,
}

impl SupervisorTask {
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.join.await;
    }
}

struct Job {
    org: OrgId,
    integration: IntegrationId,
    event_name: String,
    payload: Value,
    event_time: i64,
}

struct Worker {
    sender: mpsc::Sender<Job>,
    overflow: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn take_handle(&mut self) -> Option<JoinHandle<()>> {
        self.handle.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(handle) = &self.handle {
            handle.abort();
        }
    }
}

struct ActiveGuard(Arc<SupervisorHandle>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.deactivate();
    }
}

pub fn start(state: &ServerState) -> Option<SupervisorTask> {
    if state.evolution_inbound() != EvolutionInbound::Websocket {
        return None;
    }
    let Some(runtime) = state.evolution_runtime() else {
        tracing::warn!(
            target: "poph_server::evolution",
            "websocket inbound configured without an Evolution runtime: the supervisor was not started"
        );
        return None;
    };
    let websocket = state.evolution_websocket();
    let options = SocketOptions {
        max_backoff: Duration::from_secs(websocket.reconnect_max_backoff_secs.max(1)),
        ..SocketOptions::default()
    };
    let socket = match runtime.event_socket(options) {
        Ok(socket) => socket,
        Err(error) => {
            tracing::warn!(
                target: "poph_server::evolution",
                reason = %error,
                "websocket inbound supervisor not started: invalid Evolution socket configuration"
            );
            return None;
        }
    };
    let handle = state.evolution_socket_handle();
    handle.activate();
    let (stop, stop_rx) = watch::channel(false);
    let state = state.clone();
    let join = tokio::spawn(async move { run(state, socket, stop_rx).await });
    Some(SupervisorTask { stop, join })
}

async fn run(state: ServerState, mut socket: EventSocket, mut stop: watch::Receiver<bool>) {
    let handle = state.evolution_socket_handle();
    let _active = ActiveGuard(Arc::clone(&handle));
    let mut routes = Arc::new(build_index(&state));
    let ticket = handle.requested.load(Ordering::SeqCst);
    handle.publish_index(Arc::clone(&routes), ticket);
    let mut workers: HashMap<String, Worker> = HashMap::new();
    let mut retired: Vec<JoinHandle<()>> = Vec::new();
    let mut refresh = tokio::time::interval(INDEX_REFRESH);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    refresh.tick().await;
    let interval = Duration::from_secs(state.evolution_websocket().catchup_interval_secs.max(1));
    let mut catchup_timer =
        tokio::time::interval_at(tokio::time::Instant::now() + interval, interval);
    catchup_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut connected = false;
    loop {
        tokio::select! {
            biased;
            stopped = stop.changed() => {
                if stopped.is_err() || *stop.borrow() {
                    break;
                }
            }
            _ = handle.wake_requested() => {
                refresh_routes(&state, &handle, &mut routes, &mut workers, &mut retired);
                reap_retired(&mut retired);
            }
            _ = refresh.tick() => {
                refresh_routes(&state, &handle, &mut routes, &mut workers, &mut retired);
                reap_retired(&mut retired);
            }
            _ = catchup_timer.tick() => {
                if connected {
                    let channels: Vec<EvolutionChannel> =
                        routes.owned.values().cloned().collect();
                    for channel in channels {
                        evolution_catchup::trigger(&state, channel);
                    }
                }
            }
            event = socket.recv() => match event {
                Some(event) => {
                    let connection = match &event {
                        SocketEvent::Connected => Some(true),
                        SocketEvent::Disconnected { .. } => Some(false),
                        SocketEvent::Event { .. } => None,
                    };
                    dispatch_event(
                        &state,
                        &handle,
                        &mut routes,
                        &mut workers,
                        &mut retired,
                        event,
                    )
                    .await;
                    if let Some(state_connected) = connection {
                        connected = state_connected;
                    }
                    reap_retired(&mut retired);
                }
                None => break,
            }
        }
    }
    handle.deactivate();
    handle.abort_catchup_tasks();
    shutdown_workers(&mut workers, &mut retired).await;
    socket.stop().await;
}

fn refresh_routes(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    routes: &mut Arc<Index>,
    workers: &mut HashMap<String, Worker>,
    retired: &mut Vec<JoinHandle<()>>,
) {
    let ticket = handle.requested.load(Ordering::SeqCst);
    let next = Arc::new(build_index(state));
    let mut removed = HashSet::new();
    for instance in routes.owned.keys() {
        let keep = next.owned.get(instance).is_some_and(|current| {
            routes
                .owned
                .get(instance)
                .is_some_and(|old| same_identity(old, current))
        });
        if !keep {
            handle.forget_event_at(instance);
            removed.insert(instance.clone());
        }
    }
    for instance in workers.keys().cloned().collect::<Vec<_>>() {
        let keep = routes
            .owned
            .get(&instance)
            .zip(next.owned.get(&instance))
            .is_some_and(|(old, current)| same_identity(old, current));
        if !keep {
            removed.insert(instance);
        }
    }
    for instance in removed {
        retire_worker(&instance, workers, retired);
        let outcome = if next.foreign.contains(&instance) {
            "foreign_org"
        } else {
            "stale_route"
        };
        tracing::debug!(
            target: "poph_server::evolution",
            instance = %drop_label(&instance),
            outcome,
            "websocket route retired"
        );
    }
    handle.publish_index(Arc::clone(&next), ticket);
    *routes = next;
}

fn retire_worker(
    instance: &str,
    workers: &mut HashMap<String, Worker>,
    retired: &mut Vec<JoinHandle<()>>,
) {
    if let Some(mut worker) = workers.remove(instance)
        && let Some(join) = worker.take_handle()
    {
        join.abort();
        retired.push(join);
    }
}

fn reap_retired(retired: &mut Vec<JoinHandle<()>>) {
    retired.retain(|handle| !handle.is_finished());
}

async fn shutdown_workers(
    workers: &mut HashMap<String, Worker>,
    retired: &mut Vec<JoinHandle<()>>,
) {
    let mut handles = Vec::new();
    for (_, mut worker) in workers.drain() {
        if let Some(join) = worker.take_handle() {
            join.abort();
            handles.push(join);
        }
    }
    for join in retired.drain(..) {
        join.abort();
        handles.push(join);
    }
    for join in handles {
        let _ = join.await;
    }
}

async fn dispatch_event(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    routes: &mut Arc<Index>,
    workers: &mut HashMap<String, Worker>,
    retired: &mut Vec<JoinHandle<()>>,
    event: SocketEvent,
) {
    match event {
        SocketEvent::Connected => {
            tracing::info!(
                target: "poph_server::evolution",
                "Evolution websocket inbound connected"
            );
            on_ready(state, None).await;
        }
        SocketEvent::Disconnected { reason } => {
            tracing::debug!(
                target: "poph_server::evolution",
                ?reason,
                "Evolution websocket inbound disconnected"
            );
        }
        SocketEvent::Event { name, payload } => {
            let Some(instance) = payload_instance(&payload) else {
                tracing::debug!(
                    target: "poph_server::evolution",
                    event = %drop_label(&name),
                    outcome = "missing_instance",
                    "websocket event dropped"
                );
                return;
            };
            let channel = match routes.owned.get(&instance) {
                Some(channel) => channel.clone(),
                None => {
                    refresh_routes(state, handle, routes, workers, retired);
                    match routes.owned.get(&instance) {
                        Some(channel) => channel.clone(),
                        None => {
                            let outcome = if routes.foreign.contains(&instance) {
                                "foreign_org"
                            } else {
                                "unknown_instance"
                            };
                            tracing::debug!(
                                target: "poph_server::evolution",
                                instance = %drop_label(&instance),
                                event = %drop_label(&name),
                                outcome,
                                "websocket event dropped"
                            );
                            return;
                        }
                    }
                }
            };
            let payload = normalized_payload(&payload, &name);
            if crate::contact_sync::is_contacts_upsert(&payload) {
                if let Err(error) =
                    process_event(state, channel, &payload, EventSource::Websocket).await
                {
                    tracing::warn!(
                        target: "poph_server::evolution",
                        instance = %drop_label(&instance),
                        code = error.code(),
                        outcome = "contact_event_refused",
                        "websocket contact event refused"
                    );
                }
                return;
            }
            let job = Job {
                org: channel.org,
                integration: channel.integration,
                event_name: name.clone(),
                event_time: event_timestamp_ms(&payload).unwrap_or_else(now_ms),
                payload,
            };
            enqueue_job(state, handle, workers, retired, &instance, &name, job);
        }
    }
}

fn enqueue_job(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    workers: &mut HashMap<String, Worker>,
    retired: &mut Vec<JoinHandle<()>>,
    instance: &str,
    event_name: &str,
    job: Job,
) {
    let (sender, overflow) = ensure_worker(state, handle, workers, instance);
    match sender.try_send(job) {
        Ok(()) => {}
        Err(mpsc::error::TrySendError::Full(job)) => {
            handle.record_gap_boundary(instance, job.event_time);
            overflow_warning(instance, event_name, &overflow)
        }
        Err(mpsc::error::TrySendError::Closed(job)) => {
            if let Some(mut worker) = workers.remove(instance)
                && let Some(join) = worker.take_handle()
            {
                join.abort();
                retired.push(join);
            }
            let (sender, overflow) = ensure_worker(state, handle, workers, instance);
            match sender.try_send(job) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(job)) => {
                    handle.record_gap_boundary(instance, job.event_time);
                    overflow_warning(instance, event_name, &overflow)
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    tracing::warn!(
                        target: "poph_server::evolution",
                        instance = %drop_label(instance),
                        event = %drop_label(event_name),
                        outcome = "worker_closed",
                        "websocket event dropped because the worker closed"
                    );
                }
            }
        }
    }
}

fn overflow_warning(instance: &str, event_name: &str, overflow: &Arc<AtomicBool>) {
    overflow.store(true, Ordering::SeqCst);
    tracing::warn!(
        target: "poph_server::evolution",
        instance = %drop_label(instance),
        event = %drop_label(event_name),
        outcome = "queue_full",
        "websocket event overflowed the instance queue and is left for catch-up"
    );
}

fn ensure_worker(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    workers: &mut HashMap<String, Worker>,
    instance: &str,
) -> (mpsc::Sender<Job>, Arc<AtomicBool>) {
    if let Some(existing) = workers.get(instance) {
        return (existing.sender.clone(), Arc::clone(&existing.overflow));
    }
    let (sender, receiver) = mpsc::channel(PER_INSTANCE_QUEUE);
    let overflow = Arc::new(AtomicBool::new(false));
    let worker_state = state.clone();
    let worker_handle = Arc::clone(handle);
    let worker_instance = instance.to_owned();
    let worker_overflow = Arc::clone(&overflow);
    let join = tokio::spawn(async move {
        worker(
            worker_state,
            worker_handle,
            worker_instance,
            receiver,
            worker_overflow,
        )
        .await
    });
    workers.insert(
        instance.to_owned(),
        Worker {
            sender: sender.clone(),
            overflow: Arc::clone(&overflow),
            handle: Some(join),
        },
    );
    (sender, overflow)
}

async fn worker(
    state: ServerState,
    handle: Arc<SupervisorHandle>,
    instance: String,
    mut jobs: mpsc::Receiver<Job>,
    overflow: Arc<AtomicBool>,
) {
    while let Some(job) = jobs.recv().await {
        handle.wait_refresh_settled().await;
        if !handle.is_active() {
            break;
        }
        let Some(mut channel) = handle.current_route(&instance) else {
            let outcome = if handle.is_foreign(&instance) {
                "foreign_org"
            } else {
                "stale_route"
            };
            tracing::debug!(
                target: "poph_server::evolution",
                instance = %drop_label(&instance),
                outcome,
                "stale websocket event dropped"
            );
            if overflow.swap(false, Ordering::SeqCst) {
                on_ready(&state, None).await;
            }
            continue;
        };
        if channel.org != job.org || channel.integration != job.integration {
            tracing::debug!(
                target: "poph_server::evolution",
                instance = %drop_label(&instance),
                outcome = "stale_route",
                "stale websocket event dropped"
            );
            if overflow.swap(false, Ordering::SeqCst) {
                on_ready(&state, None).await;
            }
            continue;
        }
        let owner = state
            .whatsapp_resolver()
            .current_owner(&instance)
            .ok()
            .flatten();
        let expected = InstanceOwner {
            org: job.org,
            integration: job.integration,
        };
        let owned = state.cluster().owns_org(&job.org.to_string());
        if !owned || owner != Some(expected) {
            let outcome = if owned { "stale_route" } else { "foreign_org" };
            tracing::debug!(
                target: "poph_server::evolution",
                instance = %drop_label(&instance),
                outcome,
                "stale websocket event dropped"
            );
            if overflow.swap(false, Ordering::SeqCst) {
                on_ready(&state, None).await;
            }
            continue;
        }
        channel.attachment_limit = state.media_limit();
        let payload = normalized_payload(&job.payload, &job.event_name);
        let open = is_connection_open(&job.event_name, &payload);
        let processed =
            process_event(&state, channel.clone(), &payload, EventSource::Websocket).await;
        match &processed {
            Ok(value) => {
                if open {
                    on_ready(&state, Some(&channel)).await;
                }
                if advances_watermark(value) {
                    handle.record_event_at(&instance, job.event_time);
                }
            }
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    instance = %drop_label(&instance),
                    code = error.code(),
                    status = error.status().as_u16(),
                    "websocket event processing failed"
                );
                if open {
                    on_ready(&state, Some(&channel)).await;
                }
            }
        }
        if overflow.swap(false, Ordering::SeqCst) {
            on_ready(&state, Some(&channel)).await;
        }
    }
}

pub(crate) async fn on_ready(state: &ServerState, channel: Option<&EvolutionChannel>) {
    match channel {
        Some(channel) => {
            if channel_is_current(state, channel) {
                evolution_catchup::trigger(state, channel.clone());
            }
        }
        None => {
            for channel in state.evolution_socket_handle().owned_channels() {
                if channel_is_current(state, &channel) {
                    evolution_catchup::trigger(state, channel);
                }
            }
        }
    }
}

fn channel_is_current(state: &ServerState, channel: &EvolutionChannel) -> bool {
    let owned = state.cluster().owns_org(&channel.org.to_string());
    let current = state
        .whatsapp_resolver()
        .current_owner(&channel.instance)
        .ok()
        .flatten();
    owned
        && current
            == Some(InstanceOwner {
                org: channel.org,
                integration: channel.integration,
            })
}

fn build_index(state: &ServerState) -> Index {
    let cluster = state.cluster();
    let mut index = Index::default();
    for channel in state.whatsapp_resolver().all() {
        if cluster.owns_org(&channel.org.to_string()) {
            index.owned.insert(channel.instance.clone(), channel);
        } else {
            index.foreign.insert(channel.instance.clone());
        }
    }
    index
}

fn same_identity(left: &EvolutionChannel, right: &EvolutionChannel) -> bool {
    left.org == right.org && left.integration == right.integration
}

fn payload_instance(payload: &Value) -> Option<String> {
    payload
        .get("instance")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn drop_label(value: &str) -> String {
    let trimmed = value.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= LABEL_LIMIT
        && trimmed.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });
    if valid {
        trimmed.to_owned()
    } else {
        "<invalid>".to_owned()
    }
}

fn normalized_payload(payload: &Value, event_name: &str) -> Value {
    let mut object = match payload {
        Value::Object(map) => map.clone(),
        _ => return payload.clone(),
    };
    let missing = object
        .get("event")
        .and_then(Value::as_str)
        .is_none_or(|value| value.trim().is_empty());
    if missing {
        object.insert("event".to_owned(), Value::String(event_name.to_owned()));
    }
    Value::Object(object)
}

fn advances_watermark(value: &Value) -> bool {
    matches!(
        value.get("situation").and_then(Value::as_str),
        Some("new") | Some("duplicate")
    )
}

fn is_connection_open(event_name: &str, payload: &Value) -> bool {
    let event = payload
        .get("event")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or(event_name);
    if !event.eq_ignore_ascii_case("connection.update") {
        return false;
    }
    let data = payload.get("data").unwrap_or(&Value::Null);
    let state = data
        .get("state")
        .or_else(|| data.get("status"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(state.as_str(), "open" | "connected")
}

fn event_timestamp_ms(payload: &Value) -> Option<i64> {
    let value = payload.get("data")?.get("messageTimestamp")?;
    let raw = match value {
        Value::Number(number) => number.as_i64()?,
        Value::String(text) => text.trim().parse::<i64>().ok()?,
        _ => return None,
    };
    if raw <= 0 {
        return None;
    }
    Some(if raw > 10_000_000_000 {
        raw
    } else {
        raw.saturating_mul(1000)
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}
