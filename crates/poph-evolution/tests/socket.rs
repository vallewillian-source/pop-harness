use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, Uri};
use axum::response::IntoResponse;
use axum::routing::get;
use futures::{SinkExt, StreamExt};
use poph_evolution::{DisconnectReason, EventSocket, MAX_FRAME_BYTES, SocketEvent, SocketOptions};
use poph_types::Secret;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const KEY: &str = "evolution-socket-secret-key";
const OPEN: &str =
    r#"0{"sid":"fake","pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}"#;
const CONNECTED: &str = r#"40{"sid":"fake"}"#;

#[derive(Clone, Debug)]
struct HandshakeRecord {
    path: String,
    query: String,
    apikey: Option<String>,
}

#[derive(Clone)]
struct FakeState {
    handshakes: Arc<Mutex<Vec<HandshakeRecord>>>,
    connections: Arc<AtomicUsize>,
    incoming: mpsc::UnboundedSender<Connection>,
}

enum Command {
    Send(String),
    SendBinary(Vec<u8>),
    Abort,
}

struct Connection {
    commands: mpsc::UnboundedSender<Command>,
    frames: mpsc::UnboundedReceiver<String>,
}

impl Connection {
    fn send(&self, text: impl Into<String>) {
        let _ = self.commands.send(Command::Send(text.into()));
    }

    fn send_binary(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.commands.send(Command::SendBinary(bytes.into()));
    }

    fn abort(&self) {
        let _ = self.commands.send(Command::Abort);
    }

    async fn received(&mut self) -> String {
        self.frames.recv().await.expect("client frame")
    }
}

struct Fake {
    url_base: String,
    state: FakeState,
    incoming: mpsc::UnboundedReceiver<Connection>,
    task: tokio::task::JoinHandle<()>,
}

impl Fake {
    async fn start(prefix: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("address");
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
        let state = FakeState {
            handshakes: Arc::new(Mutex::new(Vec::new())),
            connections: Arc::new(AtomicUsize::new(0)),
            incoming: incoming_tx,
        };
        let path = format!("{prefix}/socket.io/");
        let app = Router::new()
            .route(&path, get(upgrade))
            .with_state(state.clone());
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            url_base: format!("http://{addr}{prefix}"),
            state,
            incoming: incoming_rx,
            task,
        }
    }

    async fn accept(&mut self) -> Connection {
        self.incoming.recv().await.expect("connection")
    }

    fn handshakes(&self) -> Vec<HandshakeRecord> {
        self.state.handshakes.lock().expect("lock").clone()
    }

    fn connection_count(&self) -> usize {
        self.state.connections.load(Ordering::SeqCst)
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn upgrade(
    ws: WebSocketUpgrade,
    State(state): State<FakeState>,
    uri: Uri,
    headers: HeaderMap,
) -> impl IntoResponse {
    let record = HandshakeRecord {
        path: uri.path().to_owned(),
        query: uri.query().unwrap_or_default().to_owned(),
        apikey: headers
            .get("apikey")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
    };
    state.handshakes.lock().expect("lock").push(record);
    state.connections.fetch_add(1, Ordering::SeqCst);
    let (commands_tx, commands_rx) = mpsc::unbounded_channel();
    let (frames_tx, frames_rx) = mpsc::unbounded_channel();
    let connection = Connection {
        commands: commands_tx,
        frames: frames_rx,
    };
    let _ = state.incoming.send(connection);
    ws.on_upgrade(move |socket| run_socket(socket, commands_rx, frames_tx))
}

async fn run_socket(
    socket: WebSocket,
    mut commands: mpsc::UnboundedReceiver<Command>,
    frames: mpsc::UnboundedSender<String>,
) {
    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Send(text)) => {
                    if sink.send(WsMessage::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Some(Command::SendBinary(bytes)) => {
                    if sink.send(WsMessage::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                Some(Command::Abort) | None => break,
            },
            message = stream.next() => match message {
                Some(Ok(WsMessage::Text(text))) => {
                    let _ = frames.send(text.to_string());
                }
                Some(Ok(WsMessage::Binary(bytes))) => {
                    let _ = frames.send(format!("binary:{}", bytes.len()));
                }
                Some(Ok(WsMessage::Ping(_))) | Some(Ok(WsMessage::Pong(_))) => {}
                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => break,
            },
        }
    }
}

fn client(fake: &Fake, options: SocketOptions) -> EventSocket {
    EventSocket::connect(&fake.url_base, Secret::new(KEY.to_owned()), options).expect("socket")
}

async fn handshake(connection: &mut Connection, socket: &mut EventSocket) {
    connection.send(OPEN);
    assert_eq!(connection.received().await, "40");
    connection.send(CONNECTED);
    assert_eq!(socket.recv().await, Some(SocketEvent::Connected));
}

async fn next_event(socket: &mut EventSocket) -> SocketEvent {
    tokio::time::timeout(Duration::from_secs(5), socket.recv())
        .await
        .expect("event timeout")
        .expect("event")
}

async fn next_frame(connection: &mut Connection) -> String {
    tokio::time::timeout(Duration::from_secs(5), connection.received())
        .await
        .expect("frame timeout")
}

#[tokio::test]
async fn handshake_sends_apikey_header_and_keeps_key_out_of_query_and_debug() {
    let mut fake = Fake::start("/evolution").await;
    let base = format!("{}/", fake.url_base);
    let mut socket =
        EventSocket::connect(&base, Secret::new(KEY.to_owned()), SocketOptions::default())
            .expect("socket");
    assert!(!format!("{socket:?}").contains(KEY));
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    assert!(!format!("{socket:?}").contains(KEY));
    let records = fake.handshakes();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.path, "/evolution/socket.io/");
    assert_eq!(record.query, "EIO=4&transport=websocket");
    assert_eq!(record.apikey.as_deref(), Some(KEY));
    assert!(!record.query.contains(KEY));
    assert!(!record.path.contains(KEY));
    socket.stop().await;
}

#[tokio::test]
async fn ping_is_answered_with_pong_and_noop_is_ignored() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    connection.send("6");
    connection.send(r#"42["connection.update",{"state":"open"}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "connection.update".to_owned(),
            payload: json!({"state": "open"}),
        }
    );
    socket.stop().await;
}

#[tokio::test]
async fn events_arrive_in_order_and_ack_and_binary_packets_are_ignored() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(r#"42["messages.upsert",{"instance":"a","n":1}]"#);
    connection.send(r#"43["ack",1]"#);
    connection.send(r#"45["binary",{"_placeholder":true}]"#);
    connection.send(r#"46["binary-ack",2]"#);
    connection.send(r#"42["messages.upsert",{"instance":"a","n":2}]"#);
    connection.send(r#"42["qrcode.updated",{"instance":"a"}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "messages.upsert".to_owned(),
            payload: json!({"instance": "a", "n": 1}),
        }
    );
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "messages.upsert".to_owned(),
            payload: json!({"instance": "a", "n": 2}),
        }
    );
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "qrcode.updated".to_owned(),
            payload: json!({"instance": "a"}),
        }
    );
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    socket.stop().await;
}

#[tokio::test]
async fn auth_error_reconnects_with_backoff_then_connects() {
    let mut fake = Fake::start("").await;
    let options = SocketOptions {
        max_backoff: Duration::from_millis(50),
        ..SocketOptions::default()
    };
    let mut socket = client(&fake, options);
    let mut first = fake.accept().await;
    first.send(OPEN);
    assert_eq!(next_frame(&mut first).await, "40");
    first.send(r#"44{"message":"Unauthorized"}"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Disconnected {
            reason: DisconnectReason::Auth,
        }
    );
    let mut second = fake.accept().await;
    handshake(&mut second, &mut socket).await;
    assert_eq!(fake.connection_count(), 2);
    socket.stop().await;
}

#[tokio::test(start_paused = true)]
async fn server_drop_reconnects_with_backoff() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut first = fake.accept().await;
    handshake(&mut first, &mut socket).await;
    first.abort();
    match socket.recv().await.expect("disconnect") {
        SocketEvent::Disconnected { reason } => {
            assert!(matches!(
                reason,
                DisconnectReason::Closed | DisconnectReason::Transport
            ));
        }
        other => panic!("unexpected event {other:?}"),
    }
    assert_eq!(fake.connection_count(), 1);
    tokio::time::advance(Duration::from_secs(1)).await;
    let mut second = fake.accept().await;
    handshake(&mut second, &mut socket).await;
    assert_eq!(fake.connection_count(), 2);
    socket.stop().await;
}

#[tokio::test(start_paused = true)]
async fn heartbeat_silence_times_out_and_reconnects() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut first = fake.accept().await;
    first.send(r#"0{"sid":"fake","pingInterval":40,"pingTimeout":40}"#);
    assert_eq!(first.received().await, "40");
    first.send(CONNECTED);
    assert_eq!(socket.recv().await, Some(SocketEvent::Connected));
    tokio::time::advance(Duration::from_millis(80)).await;
    assert_eq!(
        socket.recv().await,
        Some(SocketEvent::Disconnected {
            reason: DisconnectReason::HeartbeatTimeout,
        })
    );
    assert_eq!(fake.connection_count(), 1);
    tokio::time::advance(Duration::from_secs(1)).await;
    let mut second = fake.accept().await;
    handshake(&mut second, &mut socket).await;
    assert_eq!(fake.connection_count(), 2);
    socket.stop().await;
}

#[tokio::test]
async fn oversized_frame_is_dropped_and_connection_survives() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    let big = format!(r#"42["oversized","{}"]"#, "x".repeat(MAX_FRAME_BYTES));
    assert!(big.len() > MAX_FRAME_BYTES);
    connection.send(big);
    connection.send(r#"42["after",{"ok":true}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "after".to_owned(),
            payload: json!({"ok": true}),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    socket.stop().await;
}

#[tokio::test]
async fn debug_output_contains_no_key() {
    let fake = Fake::start("").await;
    let socket = client(&fake, SocketOptions::default());
    let debug = format!("{socket:?}");
    assert!(!debug.contains(KEY));
    assert!(debug.contains("EventSocket"));
    socket.stop().await;
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct WebhookEnvelope {
    event: String,
    instance: String,
    data: WebhookData,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct WebhookData {
    key: WebhookKey,
    message: WebhookMessage,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct WebhookKey {
    id: String,
    #[serde(rename = "remoteJid")]
    remote_jid: String,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct WebhookMessage {
    conversation: String,
    #[serde(rename = "messageContextInfo")]
    message_context_info: MessageContextInfo,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct MessageContextInfo {
    #[serde(rename = "messageSecret")]
    message_secret: BufferBytes,
    #[serde(rename = "deviceListMetadata")]
    device_list_metadata: BufferBytes,
}

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
struct BufferBytes {
    #[serde(rename = "type")]
    kind: String,
    data: Vec<u8>,
}

#[tokio::test]
async fn binary_event_with_android_messages_upsert_payload_reassembles_buffers() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(
        r#"452-["messages.upsert",{"event":"messages.upsert","instance":"a","data":{"key":{"id":"ABC123","remoteJid":"5511000000000@s.whatsapp.net","fromMe":false},"pushName":"Ada","message":{"conversation":"hello","messageContextInfo":{"messageSecret":{"_placeholder":true,"num":0},"deviceListMetadata":{"_placeholder":true,"num":1}}}}}]"#,
    );
    connection.send_binary(vec![1, 2, 3, 4]);
    connection.send_binary(vec![9, 8, 7]);
    let SocketEvent::Event { name, payload } = next_event(&mut socket).await else {
        panic!("expected event");
    };
    assert_eq!(name, "messages.upsert");
    assert_eq!(
        payload["data"]["message"]["messageContextInfo"]["messageSecret"],
        json!({"type": "Buffer", "data": [1, 2, 3, 4]})
    );
    assert_eq!(
        payload["data"]["message"]["messageContextInfo"]["deviceListMetadata"],
        json!({"type": "Buffer", "data": [9, 8, 7]})
    );
    let decoded: WebhookEnvelope = serde_json::from_value(payload).expect("webhook payload");
    assert_eq!(decoded.event, "messages.upsert");
    assert_eq!(decoded.instance, "a");
    assert_eq!(decoded.data.key.id, "ABC123");
    assert_eq!(decoded.data.key.remote_jid, "5511000000000@s.whatsapp.net");
    assert_eq!(decoded.data.message.conversation, "hello");
    assert_eq!(
        decoded.data.message.message_context_info.message_secret,
        BufferBytes {
            kind: "Buffer".to_owned(),
            data: vec![1, 2, 3, 4],
        }
    );
    assert_eq!(
        decoded
            .data
            .message
            .message_context_info
            .device_list_metadata,
        BufferBytes {
            kind: "Buffer".to_owned(),
            data: vec![9, 8, 7],
        }
    );
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}

#[tokio::test]
async fn nested_placeholders_inside_objects_and_arrays_are_replaced() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(
        r#"452-["nested",{"items":[{"raw":{"_placeholder":true,"num":1}},["x",{"_placeholder":true,"num":0}]],"plain":{"_placeholder":false,"num":0},"missing":{"_placeholder":true,"num":9}}]"#,
    );
    connection.send_binary(vec![0xAA]);
    connection.send_binary(vec![0xBB, 0xCC]);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "nested".to_owned(),
            payload: json!({
                "items": [
                    {"raw": {"type": "Buffer", "data": [187, 204]}},
                    ["x", {"type": "Buffer", "data": [170]}]
                ],
                "plain": {"_placeholder": false, "num": 0},
                "missing": {"_placeholder": true, "num": 9}
            }),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}

#[tokio::test]
async fn binary_event_with_zero_attachments_emits_without_binary_frames() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(r#"450-["zero-dash",{"ok":true}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "zero-dash".to_owned(),
            payload: json!({"ok": true}),
        }
    );
    connection.send(r#"450["zero-plain",{"ok":2}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "zero-plain".to_owned(),
            payload: json!({"ok": 2}),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}

#[tokio::test]
async fn binary_frames_out_of_order_and_extra_are_ignored_and_text_event_follows() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send_binary(vec![1, 2, 3]);
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    connection.send(r#"451-["ordered",{"blob":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![7, 7]);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "ordered".to_owned(),
            payload: json!({"blob": {"type": "Buffer", "data": [7, 7]}}),
        }
    );
    connection.send_binary(vec![8, 8]);
    connection.send(r#"42["after-binary",{"ok":true}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "after-binary".to_owned(),
            payload: json!({"ok": true}),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}

#[tokio::test]
async fn malformed_attachment_count_and_new_packets_reset_pending_event() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(r#"452-["stale",{"a":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![1]);
    connection.send(r#"45x-["bad"]"#);
    connection.send(r#"4565-["too-many",{"a":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![2]);
    connection.send(r#"451-["fresh",{"b":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![3]);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "fresh".to_owned(),
            payload: json!({"b": {"type": "Buffer", "data": [3]}}),
        }
    );
    connection.send(r#"452-["interrupted",{"a":{"_placeholder":true,"num":0}}]"#);
    connection.send(r#"42["text-while-pending",{"ok":true}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "text-while-pending".to_owned(),
            payload: json!({"ok": true}),
        }
    );
    connection.send_binary(vec![4]);
    connection.send(r#"451-["replaced",{"c":{"_placeholder":true,"num":0}}]"#);
    connection.send(r#"451-["replacement",{"d":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![5]);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "replacement".to_owned(),
            payload: json!({"d": {"type": "Buffer", "data": [5]}}),
        }
    );
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}

#[tokio::test]
async fn oversized_binary_frame_aborts_pending_event_and_connection_survives() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(r#"451-["big",{"blob":{"_placeholder":true,"num":0}}]"#);
    connection.send_binary(vec![0u8; MAX_FRAME_BYTES + 1]);
    connection.send_binary(vec![1, 2]);
    connection.send(r#"42["after-oversized-binary",{"ok":true}]"#);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "after-oversized-binary".to_owned(),
            payload: json!({"ok": true}),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    socket.stop().await;
}

#[tokio::test]
async fn ping_between_binary_event_text_and_attachments_is_answered() {
    let mut fake = Fake::start("").await;
    let mut socket = client(&fake, SocketOptions::default());
    let mut connection = fake.accept().await;
    handshake(&mut connection, &mut socket).await;
    connection.send(r#"451-["paused",{"blob":{"_placeholder":true,"num":0}}]"#);
    connection.send("2");
    assert_eq!(next_frame(&mut connection).await, "3");
    connection.send_binary(vec![4, 5]);
    assert_eq!(
        next_event(&mut socket).await,
        SocketEvent::Event {
            name: "paused".to_owned(),
            payload: json!({"blob": {"type": "Buffer", "data": [4, 5]}}),
        }
    );
    assert_eq!(fake.connection_count(), 1);
    socket.stop().await;
}
