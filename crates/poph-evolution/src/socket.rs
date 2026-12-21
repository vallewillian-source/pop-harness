use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::stream::SplitSink;
use futures::{SinkExt, StreamExt};
use poph_types::Secret;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Request};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

const SOCKET_PATH: &str = "/socket.io/?EIO=4&transport=websocket";
const API_KEY_HEADER: &str = "apikey";
const BACKOFF_BASE: Duration = Duration::from_secs(1);
const LOG_TARGET: &str = "poph_evolution";
const CONNECT_ERROR_LIMIT: usize = 200;
const MAX_BINARY_ATTACHMENTS: usize = 64;

type WsSink = SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>;

#[derive(Clone, Debug)]
pub struct SocketOptions {
    pub max_backoff: Duration,
    pub channel_capacity: usize,
    pub handshake_timeout: Duration,
}

impl Default for SocketOptions {
    fn default() -> Self {
        Self {
            max_backoff: Duration::from_secs(30),
            channel_capacity: 256,
            handshake_timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    Closed,
    Transport,
    HeartbeatTimeout,
    HandshakeTimeout,
    Auth,
    Protocol,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SocketEvent {
    Connected,
    Event { name: String, payload: Value },
    Disconnected { reason: DisconnectReason },
}

#[derive(Debug, thiserror::Error)]
pub enum SocketError {
    #[error("invalid evolution websocket url")]
    InvalidUrl,
    #[error("invalid evolution api key")]
    InvalidKey,
}

pub struct EventSocket {
    events: mpsc::Receiver<SocketEvent>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
    url: String,
}

impl EventSocket {
    pub fn connect(
        url_base: &str,
        key: Secret,
        options: SocketOptions,
    ) -> Result<Self, SocketError> {
        let url = socket_url(url_base)?;
        let request = build_request(&url, &key)?;
        let (events_tx, events_rx) = mpsc::channel(options.channel_capacity.max(1));
        let (stop_tx, stop_rx) = watch::channel(false);
        let task = tokio::spawn(supervise(request, options, events_tx, stop_rx));
        Ok(Self {
            events: events_rx,
            stop: stop_tx,
            task,
            url,
        })
    }

    pub async fn recv(&mut self) -> Option<SocketEvent> {
        self.events.recv().await
    }

    pub async fn stop(mut self) {
        let _ = self.stop.send(true);
        let _ = (&mut self.task).await;
    }
}

impl Drop for EventSocket {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

impl fmt::Debug for EventSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventSocket")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

enum Outcome {
    Stopped,
    ConsumerGone,
    Ended {
        reached_connected: bool,
        reason: DisconnectReason,
    },
}

enum Step {
    Continue,
    End(Outcome),
}

enum SendOutcome {
    Sent,
    Failed,
    Stopped,
}

struct PendingBinary {
    name: String,
    payload: Value,
    attachments: usize,
    collected: Vec<Vec<u8>>,
    collected_bytes: usize,
}

struct Session {
    connected: bool,
    heartbeat_limit: Option<Duration>,
    pending: Option<PendingBinary>,
}

impl Session {
    fn ended(&self, reason: DisconnectReason) -> Step {
        Step::End(ended(self.connected, reason))
    }

    fn outcome(&self, reason: DisconnectReason) -> Outcome {
        ended(self.connected, reason)
    }
}

fn ended(reached_connected: bool, reason: DisconnectReason) -> Outcome {
    Outcome::Ended {
        reached_connected,
        reason,
    }
}

#[derive(Deserialize)]
struct OpenPacket {
    #[serde(rename = "pingInterval")]
    ping_interval: u64,
    #[serde(rename = "pingTimeout")]
    ping_timeout: u64,
}

fn socket_url(url_base: &str) -> Result<String, SocketError> {
    let parsed = reqwest::Url::parse(url_base).map_err(|_| SocketError::InvalidUrl)?;
    let scheme = match parsed.scheme() {
        "http" => "ws",
        "https" => "wss",
        _ => return Err(SocketError::InvalidUrl),
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SocketError::InvalidUrl);
    }
    let host = parsed.host_str().ok_or(SocketError::InvalidUrl)?;
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let prefix = parsed.path().trim_end_matches('/');
    Ok(format!("{scheme}://{authority}{prefix}{SOCKET_PATH}"))
}

fn build_request(url: &str, key: &Secret) -> Result<Request<()>, SocketError> {
    let mut request = url
        .into_client_request()
        .map_err(|_| SocketError::InvalidUrl)?;
    let value = HeaderValue::from_str(key.expose()).map_err(|_| SocketError::InvalidKey)?;
    request.headers_mut().insert(API_KEY_HEADER, value);
    Ok(request)
}

fn websocket_config() -> WebSocketConfig {
    let limit = MAX_FRAME_BYTES.saturating_mul(2);
    WebSocketConfig::default()
        .max_frame_size(Some(limit))
        .max_message_size(Some(limit))
}

async fn supervise(
    request: Request<()>,
    options: SocketOptions,
    events: mpsc::Sender<SocketEvent>,
    mut stop: watch::Receiver<bool>,
) {
    let mut attempt: u32 = 0;
    loop {
        if is_stopped(&stop) {
            break;
        }
        match connect_once(&request, &options, &events, &mut stop).await {
            Outcome::Stopped | Outcome::ConsumerGone => break,
            Outcome::Ended {
                reached_connected,
                reason,
            } => {
                if reached_connected {
                    attempt = 0;
                }
                if !matches!(reason, DisconnectReason::Auth) {
                    tracing::debug!(target: LOG_TARGET, ?reason, "Evolution socket disconnected");
                }
                if !emit(&events, SocketEvent::Disconnected { reason }, &mut stop).await {
                    break;
                }
                let delay = backoff_delay(attempt, options.max_backoff);
                attempt = attempt.saturating_add(1);
                if sleep_or_stop(delay, &mut stop).await {
                    break;
                }
            }
        }
    }
}

async fn connect_once(
    request: &Request<()>,
    options: &SocketOptions,
    events: &mpsc::Sender<SocketEvent>,
    stop: &mut watch::Receiver<bool>,
) -> Outcome {
    let handshake = options.handshake_timeout.max(Duration::from_millis(1));
    let connection = tokio_tungstenite::connect_async_with_config(
        request.clone(),
        Some(websocket_config()),
        false,
    );
    let (socket, _) = tokio::select! {
        _ = wait_stop(stop) => return Outcome::Stopped,
        result = tokio::time::timeout(handshake, connection) => match result {
            Ok(Ok(pair)) => pair,
            Ok(Err(error)) => {
                tracing::debug!(
                    target: LOG_TARGET,
                    reason = transport_error_kind(&error),
                    "Evolution socket connect failed"
                );
                return ended(false, DisconnectReason::Transport);
            }
            Err(_) => {
                return ended(false, DisconnectReason::HandshakeTimeout);
            }
        }
    };
    let (mut sink, mut stream) = socket.split();
    let mut session = Session {
        connected: false,
        heartbeat_limit: None,
        pending: None,
    };
    let mut deadline = Instant::now() + handshake;
    loop {
        let frame = tokio::select! {
            _ = wait_stop(stop) => return Outcome::Stopped,
            _ = tokio::time::sleep_until(deadline) => {
                let reason = if session.heartbeat_limit.is_some() {
                    DisconnectReason::HeartbeatTimeout
                } else {
                    DisconnectReason::HandshakeTimeout
                };
                return session.outcome(reason);
            }
            frame = stream.next() => frame,
        };
        let message = match frame {
            Some(Ok(message)) => message,
            Some(Err(error)) => {
                tracing::debug!(
                    target: LOG_TARGET,
                    reason = transport_error_kind(&error),
                    "Evolution socket read failed"
                );
                return session.outcome(DisconnectReason::Transport);
            }
            None => {
                return session.outcome(DisconnectReason::Transport);
            }
        };
        match message {
            Message::Text(text) => {
                if frame_within_limit(text.len())
                    && let Step::End(outcome) =
                        process_text(text.as_str(), &mut session, &mut sink, events, stop).await
                {
                    return outcome;
                }
            }
            Message::Binary(bytes) => {
                if let Step::End(outcome) =
                    process_binary(bytes.to_vec(), &mut session, events, stop).await
                {
                    return outcome;
                }
            }
            Message::Close(_) => return session.outcome(DisconnectReason::Closed),
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
        deadline = Instant::now() + session.heartbeat_limit.unwrap_or(handshake);
    }
}

async fn process_text(
    text: &str,
    session: &mut Session,
    sink: &mut WsSink,
    events: &mpsc::Sender<SocketEvent>,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    let mut chars = text.chars();
    let Some(kind) = chars.next() else {
        return Step::Continue;
    };
    let body = chars.as_str();
    match kind {
        '0' => {
            let Some(limit) = parse_open(body) else {
                tracing::warn!(target: LOG_TARGET, "Evolution socket open packet rejected");
                return session.ended(DisconnectReason::Protocol);
            };
            session.heartbeat_limit = Some(limit);
            send_answer(sink, "40", session, stop).await
        }
        '1' => session.ended(DisconnectReason::Closed),
        '2' => send_answer(sink, "3", session, stop).await,
        '3' | '6' => Step::Continue,
        '4' => process_socketio(body, session, events, stop).await,
        _ => {
            tracing::debug!(target: LOG_TARGET, packet = %kind, "Evolution socket packet ignored");
            Step::Continue
        }
    }
}

async fn send_answer(
    sink: &mut WsSink,
    answer: &'static str,
    session: &Session,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    match send_text(sink, answer, stop).await {
        SendOutcome::Sent => Step::Continue,
        SendOutcome::Stopped => Step::End(Outcome::Stopped),
        SendOutcome::Failed => session.ended(DisconnectReason::Transport),
    }
}

async fn process_socketio(
    body: &str,
    session: &mut Session,
    events: &mpsc::Sender<SocketEvent>,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    let mut chars = body.chars();
    let Some(kind) = chars.next() else {
        return Step::Continue;
    };
    let body = chars.as_str();
    match kind {
        '0' => {
            if !body.is_empty() && !body.starts_with('{') {
                tracing::debug!(target: LOG_TARGET, "Evolution socket foreign namespace ignored");
                return Step::Continue;
            }
            if session.connected {
                return Step::Continue;
            }
            session.connected = true;
            if emit(events, SocketEvent::Connected, stop).await {
                Step::Continue
            } else {
                Step::End(Outcome::ConsumerGone)
            }
        }
        '4' => {
            let message = connect_error_message(body);
            tracing::warn!(
                target: LOG_TARGET,
                message = %message,
                "Evolution socket connect refused"
            );
            session.ended(DisconnectReason::Auth)
        }
        '1' => session.ended(DisconnectReason::Closed),
        '2' => {
            abort_pending(session, "interrupted by a text event");
            let Some((name, payload)) = parse_event(body) else {
                tracing::warn!(target: LOG_TARGET, "Evolution socket event frame rejected");
                return Step::Continue;
            };
            if !session.connected {
                tracing::debug!(
                    target: LOG_TARGET,
                    event = %name,
                    "Evolution socket event before connect ignored"
                );
                return Step::Continue;
            }
            emit_step(events, SocketEvent::Event { name, payload }, stop).await
        }
        '3' => {
            tracing::debug!(target: LOG_TARGET, "Evolution socket ack ignored");
            Step::Continue
        }
        '5' => {
            abort_pending(session, "interrupted by another binary event");
            process_binary_event(body, session, events, stop).await
        }
        '6' => {
            tracing::debug!(target: LOG_TARGET, "Evolution socket binary ack ignored");
            Step::Continue
        }
        _ => {
            tracing::debug!(target: LOG_TARGET, packet = %kind, "Evolution socket packet ignored");
            Step::Continue
        }
    }
}

fn frame_within_limit(bytes: usize) -> bool {
    if bytes > MAX_FRAME_BYTES {
        tracing::warn!(
            target: LOG_TARGET,
            bytes,
            limit = MAX_FRAME_BYTES,
            "Evolution socket frame dropped for exceeding the size limit"
        );
        false
    } else {
        true
    }
}

fn parse_open(body: &str) -> Option<Duration> {
    let open: OpenPacket = serde_json::from_str(body).ok()?;
    let total = open.ping_interval.saturating_add(open.ping_timeout);
    Some(Duration::from_millis(total).max(Duration::from_millis(1)))
}

fn connect_error_message(body: &str) -> String {
    let message = match serde_json::from_str::<Value>(body) {
        Ok(Value::String(message)) => message,
        Ok(Value::Object(map)) => map
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| "connect error".to_owned()),
        _ => "connect error".to_owned(),
    };
    message.chars().take(CONNECT_ERROR_LIMIT).collect()
}

fn parse_event(body: &str) -> Option<(String, Value)> {
    let Value::Array(mut items) = serde_json::from_str::<Value>(body).ok()? else {
        return None;
    };
    if items.is_empty() {
        return None;
    }
    let Value::String(name) = items.remove(0) else {
        return None;
    };
    let payload = if items.is_empty() {
        Value::Null
    } else {
        items.remove(0)
    };
    Some((name, payload))
}

fn parse_binary_event(body: &str) -> Option<(usize, String, Value)> {
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    let attachments = body[..digits].parse::<usize>().ok()?;
    let rest = &body[digits..];
    let json = rest
        .strip_prefix('-')
        .or_else(|| (attachments == 0).then_some(rest))?;
    let (name, payload) = parse_event(json)?;
    Some((attachments, name, payload))
}

async fn process_binary_event(
    body: &str,
    session: &mut Session,
    events: &mpsc::Sender<SocketEvent>,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    let Some((attachments, name, payload)) = parse_binary_event(body) else {
        tracing::warn!(target: LOG_TARGET, "Evolution socket binary event frame rejected");
        return Step::Continue;
    };
    if attachments > MAX_BINARY_ATTACHMENTS {
        tracing::warn!(
            target: LOG_TARGET,
            attachments,
            limit = MAX_BINARY_ATTACHMENTS,
            "Evolution socket binary event rejected for attachment count"
        );
        return Step::Continue;
    }
    if !session.connected {
        tracing::debug!(
            target: LOG_TARGET,
            event = %name,
            "Evolution socket event before connect ignored"
        );
        return Step::Continue;
    }
    if attachments == 0 {
        return emit_step(events, SocketEvent::Event { name, payload }, stop).await;
    }
    session.pending = Some(PendingBinary {
        name,
        payload,
        attachments,
        collected: Vec::with_capacity(attachments.min(8)),
        collected_bytes: 0,
    });
    Step::Continue
}

async fn process_binary(
    bytes: Vec<u8>,
    session: &mut Session,
    events: &mpsc::Sender<SocketEvent>,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    let bytes_len = bytes.len();
    if !frame_within_limit(bytes_len) {
        abort_pending(session, "binary frame exceeded the size limit");
        return Step::Continue;
    }
    let Some(pending) = session.pending.as_mut() else {
        tracing::debug!(
            target: LOG_TARGET,
            bytes = bytes_len,
            "Evolution socket binary frame without pending event ignored"
        );
        return Step::Continue;
    };
    let total = pending.collected_bytes.saturating_add(bytes_len);
    if total > MAX_FRAME_BYTES {
        abort_pending(session, "binary attachments exceeded the size limit");
        return Step::Continue;
    }
    pending.collected_bytes = total;
    pending.collected.push(bytes);
    if pending.collected.len() < pending.attachments {
        return Step::Continue;
    }
    let Some(mut pending) = session.pending.take() else {
        return Step::Continue;
    };
    fill_placeholders(&mut pending.payload, &pending.collected);
    let event = SocketEvent::Event {
        name: pending.name,
        payload: pending.payload,
    };
    emit_step(events, event, stop).await
}

fn abort_pending(session: &mut Session, reason: &'static str) {
    if let Some(pending) = session.pending.take() {
        tracing::warn!(
            target: LOG_TARGET,
            expected = pending.attachments,
            collected = pending.collected.len(),
            collected_bytes = pending.collected_bytes,
            reason,
            "Evolution socket binary event dropped"
        );
    }
}

fn fill_placeholders(value: &mut Value, buffers: &[Vec<u8>]) {
    match value {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| fill_placeholders(item, buffers)),
        Value::Object(map) => {
            let index = if map.len() == 2 && map.get("_placeholder") == Some(&Value::Bool(true)) {
                map.get("num")
                    .and_then(Value::as_u64)
                    .and_then(|num| usize::try_from(num).ok())
            } else {
                None
            };
            if let Some(bytes) = index.and_then(|index| buffers.get(index)) {
                *value = json!({"type": "Buffer", "data": bytes});
                return;
            }
            for entry in map.values_mut() {
                fill_placeholders(entry, buffers);
            }
        }
        _ => {}
    }
}

async fn emit_step(
    events: &mpsc::Sender<SocketEvent>,
    event: SocketEvent,
    stop: &mut watch::Receiver<bool>,
) -> Step {
    if emit(events, event, stop).await {
        Step::Continue
    } else {
        Step::End(Outcome::ConsumerGone)
    }
}

async fn send_text(
    sink: &mut WsSink,
    text: &'static str,
    stop: &mut watch::Receiver<bool>,
) -> SendOutcome {
    tokio::select! {
        _ = wait_stop(stop) => SendOutcome::Stopped,
        result = sink.send(Message::text(text)) => match result {
            Ok(()) => SendOutcome::Sent,
            Err(error) => {
                tracing::debug!(
                    target: LOG_TARGET,
                    reason = transport_error_kind(&error),
                    "Evolution socket write failed"
                );
                SendOutcome::Failed
            }
        }
    }
}

async fn emit(
    events: &mpsc::Sender<SocketEvent>,
    event: SocketEvent,
    stop: &mut watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        result = events.send(event) => result.is_ok(),
        _ = wait_stop(stop) => false,
    }
}

async fn sleep_or_stop(delay: Duration, stop: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(delay) => false,
        _ = wait_stop(stop) => true,
    }
}

async fn wait_stop(stop: &mut watch::Receiver<bool>) -> bool {
    loop {
        let stopped = { *stop.borrow() };
        if stopped {
            return true;
        }
        if stop.changed().await.is_err() {
            return true;
        }
    }
}

fn is_stopped(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow()
}

fn backoff_delay(attempt: u32, max_backoff: Duration) -> Duration {
    let max_ms = max_backoff.as_millis().min(u64::MAX as u128) as u64;
    let factor = 1u64.checked_shl(attempt.min(63)).unwrap_or(u64::MAX);
    let cap_ms = (BACKOFF_BASE.as_millis() as u64)
        .saturating_mul(factor)
        .min(max_ms)
        .max(1);
    let span = cap_ms.saturating_add(1);
    Duration::from_millis((next_random() % span).max(1))
}

static JITTER_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_random() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let counter = JITTER_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut value = nanos ^ counter.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn transport_error_kind(error: &WsError) -> &'static str {
    match error {
        WsError::ConnectionClosed | WsError::AlreadyClosed => "closed",
        WsError::Io(_) => "io",
        WsError::Tls(_) => "tls",
        WsError::Capacity(_) => "capacity",
        WsError::Protocol(_) => "protocol",
        WsError::WriteBufferFull(_) => "write_buffer_full",
        WsError::Utf8(_) => "utf8",
        WsError::AttackAttempt => "attack_attempt",
        WsError::Url(_) => "url",
        WsError::Http(_) => "http",
        WsError::HttpFormat(_) => "http_format",
    }
}
