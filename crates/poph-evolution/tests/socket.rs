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
