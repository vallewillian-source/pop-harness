use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use poph_evolution::{EventSocket, SocketEvent, SocketOptions};
use poph_types::config::EvolutionInbound;
use serde_json::Value;
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;

use crate::evolution::{EventSource, EvolutionChannel, process_event};
use crate::state::ServerState;

pub(crate) const PER_INSTANCE_QUEUE: usize = 256;
pub(crate) const INDEX_REFRESH: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct SupervisorHandle {
    wake: Notify,
    last_event: Mutex<HashMap<String, i64>>,
}

impl SupervisorHandle {
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    async fn wake_requested(&self) {
        self.wake.notified().await;
    }

    pub fn record_event_at(&self, instance: &str, at_ms: i64) {
        let mut guard = self
            .last_event
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        guard.insert(instance.to_owned(), at_ms);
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
}

struct Job {
    channel: EvolutionChannel,
    event_name: String,
    payload: Value,
    event_time: i64,
}

pub fn start(state: &ServerState) -> Option<JoinHandle<()>> {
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
    let state = state.clone();
    Some(tokio::spawn(async move { run(state, socket).await }))
}

async fn run(state: ServerState, mut socket: EventSocket) {
    let handle = state.evolution_socket_handle();
    let mut routes = build_index(&state);
    let mut workers: HashMap<String, mpsc::Sender<Job>> = HashMap::new();
    let mut refresh = tokio::time::interval(INDEX_REFRESH);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    refresh.tick().await;
    loop {
        tokio::select! {
            event = socket.recv() => match event {
                Some(event) => {
                    dispatch_event(&state, &handle, &mut routes, &mut workers, event).await;
                }
                None => break,
            },
            _ = handle.wake_requested() => {
                routes = build_index(&state);
            }
            _ = refresh.tick() => {
                routes = build_index(&state);
            }
        }
    }
}

async fn dispatch_event(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    routes: &mut HashMap<String, EvolutionChannel>,
    workers: &mut HashMap<String, mpsc::Sender<Job>>,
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
                    event = %name,
                    outcome = "missing_instance",
                    "websocket event dropped"
                );
                return;
            };
            let Some(channel) = routes.get(&instance).cloned() else {
                tracing::debug!(
                    target: "poph_server::evolution",
                    instance = %instance,
                    event = %name,
                    outcome = "unknown_instance",
                    "websocket event dropped"
                );
                return;
            };
            let mut channel = channel;
            channel.attachment_limit = state.media_limit();
            let event_time = event_timestamp_ms(&payload).unwrap_or_else(now_ms);
            let job = Job {
                channel,
                event_name: name,
                payload,
                event_time,
            };
            let sender = ensure_worker(state, handle, workers, &instance);
            let job = match sender.send(job).await {
                Ok(()) => return,
                Err(error) => error.0,
            };
            workers.remove(&instance);
            let sender = ensure_worker(state, handle, workers, &instance);
            let _ = sender.send(job).await;
        }
    }
}

fn ensure_worker(
    state: &ServerState,
    handle: &Arc<SupervisorHandle>,
    workers: &mut HashMap<String, mpsc::Sender<Job>>,
    instance: &str,
) -> mpsc::Sender<Job> {
    if let Some(existing) = workers.get(instance) {
        return existing.clone();
    }
    let (sender, receiver) = mpsc::channel(PER_INSTANCE_QUEUE);
    let worker_state = state.clone();
    let worker_handle = Arc::clone(handle);
    tokio::spawn(async move { worker(worker_state, worker_handle, receiver).await });
    workers.insert(instance.to_owned(), sender.clone());
    sender
}

async fn worker(state: ServerState, handle: Arc<SupervisorHandle>, mut jobs: mpsc::Receiver<Job>) {
    while let Some(job) = jobs.recv().await {
        let payload = normalized_payload(&job.payload, &job.event_name);
        let open = is_connection_open(&job.event_name, &payload);
        let channel = job.channel;
        let instance = channel.instance.clone();
        let processed =
            process_event(&state, channel.clone(), &payload, EventSource::Websocket).await;
        match &processed {
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(
                    target: "poph_server::evolution",
                    instance = %instance,
                    code = error.code(),
                    status = error.status().as_u16(),
                    "websocket event processing failed"
                );
            }
        }
        if open {
            on_ready(&state, Some(&channel)).await;
        }
        if processed.is_ok() {
            handle.record_event_at(&instance, job.event_time);
        }
    }
}

pub(crate) async fn on_ready(_state: &ServerState, _channel: Option<&EvolutionChannel>) {}

fn build_index(state: &ServerState) -> HashMap<String, EvolutionChannel> {
    let cluster = state.cluster();
    let local = cluster
        .declares_cluster()
        .then(|| cluster.config.instance_id.trim().to_owned());
    let mut routes = HashMap::new();
    for channel in state.whatsapp_resolver().all() {
        if let Some(local) = local.as_deref() {
            let org = channel.org.to_string();
            let destination = cluster
                .config
                .org_instance(&org)
                .map(str::trim)
                .unwrap_or(local);
            if destination != local {
                continue;
            }
        }
        routes.insert(channel.instance.clone(), channel);
    }
    routes
}

fn payload_instance(payload: &Value) -> Option<String> {
    payload
        .get("instance")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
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
