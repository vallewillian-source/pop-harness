use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use futures::{SinkExt, StreamExt};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, Usage};
use poph_evolution::SECRET_HEADER;
use poph_server::ServerState;
use poph_server::cluster::LiveCluster;
use poph_server::evolution::{
    EvolutionChannel, EvolutionRuntime, channels_from_config, effective_instance_name,
};
use poph_server::evolution_catchup::run_catchup;
use poph_store::{Direction, NewAgent, NewOrg, OutboxState, Page, Store, TurnState};
use poph_types::config::{
    ClusterConfig, ClusterInstance, EvolutionConfig, EvolutionInbound, EvolutionInstanceConfig,
    EvolutionWebsocketConfig, GlobalTokenConfig,
};
use poph_types::{AgentId, HarnessConfig, IntegrationId, OrgId, Registry, Secret};
use rand_core::OsRng;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Notify, mpsc, oneshot};

const TOKEN_GLOBAL: &str = "pophg_ews05-global-token";
const PHONE: &str = "5511999990000";
const OWNER_PHONE: &str = "5511888880000";
const QUESTION: &str = "what is the delivery deadline of order four four seven one";
const REPLY: &str = "the deadline is five business days after the confirmation";
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const OPEN_PACKET: &str =
    r#"0{"sid":"fake","pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}"#;
const CONNECTED_PACKET: &str = r#"40{"sid":"fake"}"#;

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    crate::common::logs::captured_debug()
}

#[derive(Clone, Debug)]
struct Handshake {
    path: String,
    query: String,
    apikey: Option<String>,
}

enum SocketCommand {
    Emit { name: String, payload: Value },
    EmitBinary { text: String, buffers: Vec<Vec<u8>> },
    Ping,
    Drop,
}

struct DownloadGate {
    message_id: String,
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

struct FindGate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}

struct FakeData {
    key: String,
    webhook_calls: Vec<(String, Value)>,
    connection_state_calls: Vec<String>,
    fetch_instances: Vec<String>,
    open_instances: HashSet<String>,
    client_frames: Vec<String>,
    handshakes: Vec<Handshake>,
    connections: usize,
    handshaked: usize,
    sends: Vec<Value>,
    created: Vec<Value>,
    settings: Vec<(String, Value)>,
    downloads: Vec<String>,
    download_gate: Option<DownloadGate>,
    find_messages: HashMap<String, Vec<Value>>,
    find_messages_requests: Vec<(String, Value)>,
    find_messages_failures: usize,
    find_messages_gate: Option<FindGate>,
    owner_phone_gate: Option<FindGate>,
    sockets: Vec<mpsc::UnboundedSender<SocketCommand>>,
}

impl FakeData {
    fn new(key: &str) -> Self {
        Self {
            key: key.to_owned(),
            webhook_calls: Vec::new(),
            connection_state_calls: Vec::new(),
            fetch_instances: Vec::new(),
            open_instances: HashSet::new(),
            client_frames: Vec::new(),
            handshakes: Vec::new(),
            connections: 0,
            handshaked: 0,
            sends: Vec::new(),
            created: Vec::new(),
            settings: Vec::new(),
            downloads: Vec::new(),
            download_gate: None,
            find_messages: HashMap::new(),
            find_messages_requests: Vec::new(),
            find_messages_failures: 0,
            find_messages_gate: None,
            owner_phone_gate: None,
            sockets: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct FakeEvolution(Arc<Mutex<FakeData>>);

impl FakeEvolution {
    fn new(key: &str) -> Self {
        Self(Arc::new(Mutex::new(FakeData::new(key))))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeData> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn with<T>(&self, f: impl FnOnce(&mut FakeData) -> T) -> T {
        f(&mut self.lock())
    }

    fn read<T>(&self, f: impl FnOnce(&FakeData) -> T) -> T {
        f(&self.lock())
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let presented = headers.get("apikey").and_then(|value| value.to_str().ok());
        presented.is_some_and(|value| self.read(|data| data.key == value))
    }

    fn gate_download(&self, message_id: &str) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.with(|data| {
            data.download_gate = Some(DownloadGate {
                message_id: message_id.to_owned(),
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
            });
        });
        (entered, release)
    }

    fn set_open(&self, instance: &str) {
        self.with(|data| {
            data.open_instances.insert(instance.to_owned());
        });
    }

    fn push_messages(&self, instance: &str, records: Vec<Value>) {
        self.with(|data| {
            data.find_messages
                .entry(instance.to_owned())
                .or_default()
                .extend(records);
        });
    }

    fn fail_find_messages(&self, times: usize) {
        self.with(|data| {
            data.find_messages_failures = times;
        });
    }

    fn gate_find_messages(&self) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.with(|data| {
            data.find_messages_gate = Some(FindGate {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
            });
        });
        (entered, release)
    }

    fn gate_owner_phone(&self) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.with(|data| {
            data.owner_phone_gate = Some(FindGate {
                entered: Arc::clone(&entered),
                release: Arc::clone(&release),
            });
        });
        (entered, release)
    }

    fn find_messages_requests(&self) -> Vec<(String, Value)> {
        self.read(|data| data.find_messages_requests.clone())
    }

    fn ping(&self) {
        let sender = self
            .read(|data| data.sockets.last().cloned())
            .expect("websocket connection");
        sender.send(SocketCommand::Ping).expect("ping command");
    }

    fn client_frames(&self) -> Vec<String> {
        self.read(|data| data.client_frames.clone())
    }

    fn emit(&self, name: &str, payload: Value) {
        let sender = self
            .read(|data| data.sockets.last().cloned())
            .expect("websocket connection");
        sender
            .send(SocketCommand::Emit {
                name: name.to_owned(),
                payload,
            })
            .expect("event command");
    }

    fn emit_binary(&self, text: String, buffers: Vec<Vec<u8>>) {
        let sender = self
            .read(|data| data.sockets.last().cloned())
            .expect("websocket connection");
        sender
            .send(SocketCommand::EmitBinary { text, buffers })
            .expect("binary event command");
    }

    fn drop_socket(&self) {
        let sender = self
            .read(|data| data.sockets.last().cloned())
            .expect("websocket connection");
        let _ = sender.send(SocketCommand::Drop);
    }
}

async fn socket_upgrade(
    ws: WebSocketUpgrade,
    State(fake): State<FakeEvolution>,
    uri: Uri,
    headers: HeaderMap,
) -> impl IntoResponse {
    let record = Handshake {
        path: uri.path().to_owned(),
        query: uri.query().unwrap_or_default().to_owned(),
        apikey: headers
            .get("apikey")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
    };
    let (commands_tx, commands_rx) = mpsc::unbounded_channel();
    fake.with(|data| {
        data.handshakes.push(record);
        data.connections += 1;
        data.sockets.push(commands_tx);
    });
    ws.on_upgrade(move |socket| run_socket(socket, commands_rx, fake))
}

async fn run_socket(
    socket: WebSocket,
    mut commands: mpsc::UnboundedReceiver<SocketCommand>,
    fake: FakeEvolution,
) {
    let (mut sink, mut stream) = socket.split();
    if sink
        .send(WsMessage::Text(OPEN_PACKET.into()))
        .await
        .is_err()
    {
        return;
    }
    let mut connected = false;
    loop {
        tokio::select! {
            message = stream.next() => match message {
                Some(Ok(WsMessage::Text(text))) => {
                    let text = text.to_string();
                    fake.with(|data| data.client_frames.push(text.clone()));
                    if !connected && text == "40" {
                        connected = true;
                        fake.with(|data| data.handshaked += 1);
                        if sink.send(WsMessage::Text(CONNECTED_PACKET.into())).await.is_err() {
                            break;
                        }
                    } else if text == "2"
                        && sink.send(WsMessage::Text("3".into())).await.is_err()
                    {
                        break;
                    }
                }
                Some(Ok(WsMessage::Binary(_))) | Some(Ok(WsMessage::Ping(_))) | Some(Ok(WsMessage::Pong(_))) => {}
                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => break,
            },
            command = commands.recv() => match command {
                Some(SocketCommand::Emit { name, payload }) => {
                    let frame = format!(
                        "42{}",
                        serde_json::to_string(&json!([name, payload])).expect("event frame")
                    );
                    if sink.send(WsMessage::Text(frame.into())).await.is_err() {
                        break;
                    }
                }
                Some(SocketCommand::EmitBinary { text, buffers }) => {
                    if sink.send(WsMessage::Text(text.into())).await.is_err() {
                        break;
                    }
                    let mut failed = false;
                    for bytes in buffers {
                        if sink
                            .send(WsMessage::Binary(bytes.into()))
                            .await
                            .is_err()
                        {
                            failed = true;
                            break;
                        }
                    }
                    if failed {
                        break;
                    }
                }
                Some(SocketCommand::Ping) => {
                    if sink.send(WsMessage::Text("2".into())).await.is_err() {
                        break;
                    }
                }
                Some(SocketCommand::Drop) | None => break,
            },
        }
    }
}

async fn webhook_set(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    fake.with(|data| data.webhook_calls.push((instance, body)));
    (StatusCode::OK, Json(json!({"status": "ok"})))
}

async fn download_media(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    let message_id = body["message"]["key"]["id"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let gate = {
        let mut data = fake.lock();
        data.downloads.push(message_id.clone());
        match data.download_gate.take() {
            Some(gate) if gate.message_id == message_id => Some((gate.entered, gate.release)),
            Some(other) => {
                data.download_gate = Some(other);
                None
            }
            None => None,
        }
    };
    if let Some((entered, release)) = gate {
        entered.notify_one();
        release.notified().await;
    }
    (
        StatusCode::OK,
        Json(json!({"base64": PNG_B64, "mimetype": "image/png"})),
    )
}

fn record_timestamp_ms(record: &Value) -> Option<i64> {
    let value = record.get("messageTimestamp")?;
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

async fn find_messages(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    let recovery = body.pointer("/where/messageType").is_none();
    let failed = {
        let mut data = fake.lock();
        data.find_messages_requests
            .push((instance.clone(), body.clone()));
        if recovery && data.find_messages_failures > 0 {
            data.find_messages_failures -= 1;
            true
        } else {
            false
        }
    };
    let gate = if recovery {
        fake.with(|data| data.find_messages_gate.take())
    } else {
        None
    };
    if let Some(gate) = gate {
        gate.entered.notify_one();
        gate.release.notified().await;
    }
    if failed {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"message": "Service Unavailable"})),
        );
    }
    if !recovery {
        return (
            StatusCode::OK,
            Json(json!({"messages": {"records": [], "total": 0, "pages": 0}})),
        );
    }
    let gte = body
        .pointer("/where/messageTimestamp/gte")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MIN);
    let lte = body
        .pointer("/where/messageTimestamp/lte")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MAX);
    let page = body.get("page").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let offset = body
        .get("offset")
        .and_then(Value::as_u64)
        .unwrap_or(50)
        .max(1) as usize;
    let (slice, total, pages) = fake.with(|data| {
        let mut indexed: Vec<(i64, usize)> = data
            .find_messages
            .get(&instance)
            .map(|records| {
                records
                    .iter()
                    .enumerate()
                    .filter_map(|(index, record)| {
                        let timestamp = record_timestamp_ms(record)?;
                        (timestamp >= gte && timestamp <= lte).then_some((timestamp, index))
                    })
                    .collect()
            })
            .unwrap_or_default();
        indexed.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
        let total = indexed.len();
        let pages = total.div_ceil(offset);
        let start = (page - 1).saturating_mul(offset);
        let slice: Vec<Value> = if start >= total {
            Vec::new()
        } else {
            let end = (start + offset).min(total);
            let records = data
                .find_messages
                .get(&instance)
                .expect("records of the instance");
            indexed[start..end]
                .iter()
                .map(|(_, index)| records[*index].clone())
                .collect()
        };
        (slice, total, pages)
    });
    (
        StatusCode::OK,
        Json(json!({"messages": {"records": slice, "total": total, "pages": pages}})),
    )
}

async fn connection_state(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    let state = fake.with(|data| {
        data.connection_state_calls.push(instance.clone());
        if data.open_instances.contains(&instance) {
            "open"
        } else {
            "close"
        }
    });
    (
        StatusCode::OK,
        Json(json!({"instance": {"instanceName": instance, "state": state}})),
    )
}

async fn fetch_instances(
    State(fake): State<FakeEvolution>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    let name = query
        .get("instanceName")
        .cloned()
        .unwrap_or_else(|| "store-a".to_owned());
    let gate = fake.with(|data| {
        data.fetch_instances.push(name.clone());
        data.owner_phone_gate
            .take()
            .map(|gate| (gate.entered, gate.release))
    });
    if let Some((entered, release)) = gate {
        entered.notify_one();
        release.notified().await;
    }
    (
        StatusCode::OK,
        Json(json!([{
            "instance": {
                "instanceName": name,
                "ownerJid": format!("{OWNER_PHONE}@s.whatsapp.net"),
            }
        }])),
    )
}

async fn create_instance(
    State(fake): State<FakeEvolution>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    let name = body["instanceName"].as_str().unwrap_or_default().to_owned();
    fake.with(|data| data.created.push(body));
    (
        StatusCode::OK,
        Json(json!({"instance": {"instanceName": name, "status": "created"}})),
    )
}

async fn set_settings(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    fake.with(|data| data.settings.push((instance, body)));
    (StatusCode::OK, Json(json!({"status": "ok"})))
}

async fn connect_instance(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    (
        StatusCode::OK,
        Json(json!({
            "instance": instance,
            "base64": "data:image/png;base64,QR",
            "code": "2@qr-code",
            "count": 1,
        })),
    )
}

async fn send_text(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !fake.authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    fake.with(|data| data.sends.push(body));
    (StatusCode::OK, Json(json!({"key": {"id": "OUT-1"}})))
}

async fn start_fake_evolution(key: &str) -> (String, FakeEvolution) {
    let fake = FakeEvolution::new(key);
    let router = Router::new()
        .route("/socket.io/", get(socket_upgrade))
        .route("/webhook/set/{instance}", post(webhook_set))
        .route(
            "/chat/getBase64FromMediaMessage/{instance}",
            post(download_media),
        )
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .route("/instance/fetchInstances", get(fetch_instances))
        .route("/instance/create", post(create_instance))
        .route("/settings/set/{instance}", post(set_settings))
        .route("/instance/connect/{instance}", get(connect_instance))
        .route("/message/sendText/{instance}", post(send_text))
        .route("/chat/findMessages/{instance}", post(find_messages))
        .with_state(fake.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake)
}

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn response(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 120,
            output: 30,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

#[derive(Clone)]
struct Member {
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    instance: String,
    secret: String,
}

fn build_flow(
    store: &Arc<Store>,
    registry: &Registry,
    scripts: Vec<Script>,
) -> (Flow, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::with_scripts(scripts));
    let provider: Arc<dyn LlmProvider> = fake.clone();
    let config = ConfigHot::new(
        Arc::clone(store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
    let engine = TurnEngine::new(
        Arc::clone(store),
        config,
        limiter,
        provider,
        TurnOptions::default(),
        MetricsTurn::register(registry).expect("turn metrics"),
    );
    let processor = Arc::new(TurnProcessor::new(Arc::new(engine)));
    let actors = Actors::new(
        processor.clone(),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::with_metrics(
        Arc::clone(store),
        actors,
        FlowOptions::default(),
        MetricsFlow::register(registry).expect("queue metrics"),
    );
    processor.attach_io(flow.clone());
    (flow, fake)
}

struct ReplyRow {
    quoted_message_id: Option<String>,
    quoted_external_id: Option<String>,
    scope: String,
    author_kind: String,
    kind: String,
    text: String,
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    members: Vec<Member>,
    evo: FakeEvolution,
    key: String,
    logs: Arc<Mutex<Vec<u8>>>,
    state: ServerState,
    llm: Option<Arc<FakeProvider>>,
    clock: Option<Arc<AtomicI64>>,
    disable: Option<oneshot::Sender<()>>,
    finished: Option<oneshot::Receiver<()>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClusterFixture {
    None,
    LocalOwned,
    RemoteOwned,
}

async fn build(
    label: &str,
    mode: EvolutionInbound,
    instances: &[(&str, &str)],
    webhook_base_url: Option<&str>,
    cluster: ClusterFixture,
    scripts: Option<Vec<Script>>,
) -> Scenario {
    build_inner(
        label,
        mode,
        instances,
        webhook_base_url,
        cluster,
        scripts,
        None,
    )
    .await
}

async fn build_timed(
    label: &str,
    mode: EvolutionInbound,
    instances: &[(&str, &str)],
    webhook_base_url: Option<&str>,
    cluster: ClusterFixture,
    scripts: Option<Vec<Script>>,
    now_ms: i64,
) -> Scenario {
    build_inner(
        label,
        mode,
        instances,
        webhook_base_url,
        cluster,
        scripts,
        Some(Arc::new(AtomicI64::new(now_ms))),
    )
    .await
}

async fn build_inner(
    label: &str,
    mode: EvolutionInbound,
    instances: &[(&str, &str)],
    webhook_base_url: Option<&str>,
    cluster: ClusterFixture,
    scripts: Option<Vec<Script>>,
    clock: Option<Arc<AtomicI64>>,
) -> Scenario {
    let logs = captured_logs();
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let folder =
        std::env::temp_dir().join(format!("poph-ews05-{label}-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("data")).expect("data folder");

    let mut config = HarnessConfig::default();
    config.data.directory = folder.join("data");
    config.server.port = 7480;
    config.admin.global_tokens = vec![GlobalTokenConfig {
        label: "test".to_owned(),
        hash: hash_argon2(TOKEN_GLOBAL),
    }];
    config.validate().expect("valid base configuration");

    let store = Arc::new(match &clock {
        Some(now) => {
            let now = Arc::clone(now);
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || now.load(Ordering::SeqCst)))
        }
        None => Store::open(&config).expect("opens the database"),
    });
    let key = format!("evolution-key-{label}");
    let (url, evo) = start_fake_evolution(&key).await;

    let mut members = Vec::new();
    let mut secrets = HashMap::new();
    let mut declared = Vec::new();
    for (suffix, instance) in instances {
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label} {suffix}"),
                slug: format!("org-{label}-{suffix}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Attendant {label} {suffix}"),
                    slug: format!("attendant-{label}-{suffix}"),
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                "{}",
                "# Attendant\n\nYou serve the store.",
                true,
            )
            .expect("writes the instructions");
        let integration: IntegrationId = store
            .create_integration_with_config(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": instance}),
                None,
            )
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        let secret_var = format!(
            "POPH_EWS05_SECRET_{}_{}",
            label.to_uppercase().replace('-', "_"),
            suffix.to_uppercase()
        );
        let secret = format!("secret-{label}-{suffix}");
        secrets.insert(secret_var.clone(), secret.clone());
        declared.push(EvolutionInstanceConfig {
            org_id: org.to_string(),
            instance: (*instance).to_owned(),
            integration_id: integration.to_string(),
            secret_env: secret_var,
        });
        members.push(Member {
            org,
            agent,
            integration,
            instance: (*instance).to_owned(),
            secret,
        });
    }

    config.evolution = Some(EvolutionConfig {
        url_base: url.clone(),
        webhook_base_url: webhook_base_url.map(str::to_owned),
        inbound: mode,
        websocket: Some(EvolutionWebsocketConfig::default()),
        instances: declared,
    });
    config
        .validate()
        .expect("valid configuration with Evolution");

    let channels: Vec<EvolutionChannel> =
        channels_from_config(&config, Some(Secret::new(key.clone())), &|name| {
            secrets.get(name).cloned()
        })
        .expect("channels of the configuration");
    let runtime = EvolutionRuntime::new(url, Secret::new(key.clone())).expect("Evolution runtime");
    let mut state = ServerState::new(Arc::clone(&store), config)
        .expect("server state")
        .with_evolution_channels(channels)
        .with_evolution_runtime(runtime);
    if cluster != ClusterFixture::None {
        let mut orgs = BTreeMap::new();
        for (index, member) in members.iter().enumerate() {
            let foreign = match cluster {
                ClusterFixture::None => false,
                ClusterFixture::LocalOwned => index > 0,
                ClusterFixture::RemoteOwned => true,
            };
            if foreign {
                orgs.insert(member.org.to_string(), "node-b".to_owned());
            }
        }
        state = state.with_cluster(LiveCluster {
            path: folder.join("cluster.toml"),
            config: ClusterConfig {
                instance_id: "node-a".to_owned(),
                default_instance: Some("node-a".to_owned()),
                instances: vec![
                    ClusterInstance {
                        id: "node-a".to_owned(),
                        url: "http://127.0.0.1:1".to_owned(),
                    },
                    ClusterInstance {
                        id: "node-b".to_owned(),
                        url: "http://127.0.0.1:2".to_owned(),
                    },
                ],
                orgs,
            },
            secret: Some(Secret::new("cluster-secret-ews05".to_owned())),
        });
    }
    let mut llm = None;
    if let Some(scripts) = scripts {
        let (flow, fake) = build_flow(&store, &state.registry, scripts);
        llm = Some(fake);
        state = state.with_turn(flow, Duration::from_millis(20));
    }
    let state_view = state.clone();
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    let (disable, signal) = oneshot::channel();
    let (finished_tx, finished) = oneshot::channel();
    tokio::spawn(async move {
        let _ = poph_server::serve_at(listener, state, async {
            let _ = signal.await;
        })
        .await;
        let _ = finished_tx.send(());
    });
    let scenario = Scenario {
        base: format!("http://{address}"),
        client: Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("HTTP client"),
        folder,
        store,
        members,
        evo,
        key,
        logs,
        state: state_view,
        llm,
        clock,
        disable: Some(disable),
        finished: Some(finished),
    };
    scenario.wait_until_up().await;
    scenario
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Scenario {
    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(response) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && response.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    async fn wait_reconciled(&self) {
        wait_for("startup inbound reconciliation", || {
            self.state.inbound_reconciled()
        })
        .await;
    }

    fn set_clock(&self, ms: i64) {
        if let Some(clock) = &self.clock {
            clock.store(ms, Ordering::SeqCst);
        }
    }

    fn channel(&self, instance: &str) -> EvolutionChannel {
        self.state
            .evolution_channels
            .iter()
            .find(|channel| channel.instance == instance)
            .cloned()
            .expect("configured channel")
    }

    async fn wait_catchup_finished(&self, instance: &str, minimum: usize) {
        wait_for("catch-up finished log", || {
            self.log_lines()
                .iter()
                .filter(|line| {
                    line.contains("catch-up finished") && log_has_field(line, "instance", instance)
                })
                .count()
                >= minimum
        })
        .await;
    }

    async fn shutdown(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(finished) = self.finished.take() {
            tokio::time::timeout(Duration::from_secs(10), finished)
                .await
                .expect("serve_at finished")
                .expect("serve_at completion");
        }
    }

    fn has_log(&self, predicate: impl Fn(&str) -> bool) -> bool {
        self.log_lines().iter().any(|line| predicate(line))
    }

    fn member(&self, index: usize) -> &Member {
        &self.members[index]
    }

    fn pending(&self, org: OrgId) -> u64 {
        self.store
            .inbox()
            .count_pending(org)
            .expect("pending count")
    }

    fn inbox_rows(&self) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database")
            .query_row("SELECT COUNT(*) FROM inbox", [], |row| row.get(0))
            .expect("counts inbox rows")
    }

    fn external_ids(&self) -> Vec<String> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        let mut statement = connection
            .prepare("SELECT external_message_id FROM inbox ORDER BY received_at, id")
            .expect("prepares inbox query");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("queries inbox ids");
        rows.map(|row| row.expect("inbox id")).collect()
    }

    fn attachment_ready(&self, org: OrgId, external_id: &str) -> bool {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        let ready: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM attachments a
                   JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
                  WHERE a.org_id = ?1 AND m.external_id = ?2 AND a.media_state = 'ready'",
                rusqlite::params![org.to_string(), external_id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        ready == 1
    }

    fn attachment_state(&self, org: OrgId, external_id: &str) -> Option<String> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        connection
            .query_row(
                "SELECT a.media_state FROM attachments a
                   JOIN messages m ON m.org_id = a.org_id AND m.id = a.message_id
                  WHERE a.org_id = ?1 AND m.external_id = ?2
                  ORDER BY a.created_at, a.id LIMIT 1",
                rusqlite::params![org.to_string(), external_id],
                |row| row.get(0),
            )
            .ok()
    }

    fn conversation_count(&self, org: OrgId) -> usize {
        self.store
            .conversations()
            .list(org, None, Page::with_limit(50))
            .expect("lists conversations")
            .len()
    }

    fn stored_replies(&self, org: OrgId) -> Vec<String> {
        let conversations = self
            .store
            .conversations()
            .list(org, None, Page::with_limit(50))
            .expect("lists conversations");
        let Some(conversation) = conversations.first() else {
            return Vec::new();
        };
        self.store
            .messages()
            .list(org, conversation.id, Page::with_limit(100))
            .expect("lists messages")
            .into_iter()
            .filter(|message| message.direction == Direction::Outbound)
            .map(|message| message.text)
            .collect()
    }

    fn turns(&self, org: OrgId) -> Vec<poph_store::Turn> {
        let conversations = self
            .store
            .conversations()
            .list(org, None, Page::with_limit(50))
            .expect("lists conversations");
        let Some(conversation) = conversations.first() else {
            return Vec::new();
        };
        self.store
            .turns()
            .list(org, conversation.id, Page::with_limit(50))
            .expect("lists turns")
    }

    fn sent_outbox(&self, org: OrgId) -> u64 {
        self.store
            .outbox()
            .count_by_state(org, OutboxState::Sent)
            .expect("outbox count")
    }

    fn integration_state(&self, member: &Member) -> String {
        self.store
            .get_integration(member.org, member.agent, member.integration)
            .expect("integration")
            .connection_state
    }

    fn integration_phone(&self, member: &Member) -> Option<String> {
        self.store
            .get_integration(member.org, member.agent, member.integration)
            .expect("integration")
            .configuration
            .get("phone")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    fn llm_received(&self) -> usize {
        self.llm.as_ref().map_or(0, |llm| llm.received().len())
    }

    fn turns_count(&self) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database")
            .query_row("SELECT COUNT(*) FROM turns", [], |row| row.get(0))
            .expect("counts turns")
    }

    async fn webhook(&self, member: &Member, body: &Value) -> (StatusCode, Value) {
        let response = self
            .client
            .post(format!(
                "{}/webhook/evolution/{}/{}",
                self.base, member.org, member.instance
            ))
            .header(SECRET_HEADER, member.secret.as_str())
            .json(body)
            .send()
            .await
            .expect("webhook request");
        let status = response.status();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn wait_connected(&self, expected: usize) {
        wait_for("websocket handshake", || {
            self.evo.read(|data| data.handshaked) >= expected
        })
        .await;
    }

    fn log_lines(&self) -> Vec<String> {
        let bytes = self
            .logs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn reply_row(&self, external_id: &str) -> Option<ReplyRow> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        connection
            .query_row(
                "SELECT r.quoted_message_id, r.quoted_external_id, r.scope, r.author_kind,
                        r.kind, r.text
                   FROM message_replies r
                   JOIN messages m ON m.org_id = r.org_id AND m.id = r.message_id
                  WHERE m.external_id = ?1
                  LIMIT 1",
                [external_id],
                |row| {
                    Ok(ReplyRow {
                        quoted_message_id: row.get(0)?,
                        quoted_external_id: row.get(1)?,
                        scope: row.get(2)?,
                        author_kind: row.get(3)?,
                        kind: row.get(4)?,
                        text: row.get(5)?,
                    })
                },
            )
            .ok()
    }

    fn message_id_by_external(&self, external_id: &str) -> Option<String> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        connection
            .query_row(
                "SELECT id FROM messages WHERE external_id = ?1 AND direction = 'in' LIMIT 1",
                [external_id],
                |row| row.get(0),
            )
            .ok()
    }

    fn reply_count(&self) -> i64 {
        rusqlite::Connection::open(self.store.harness_path())
            .expect("opens the database")
            .query_row("SELECT COUNT(*) FROM message_replies", [], |row| row.get(0))
            .expect("counts replies")
    }
}

async fn wait_for(label: &str, mut condition: impl FnMut() -> bool) {
    for _ in 0..800 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {label}");
}

fn message_record_at(id: &str, text: &str, timestamp_secs: i64) -> Value {
    message_record_from(PHONE, id, text, timestamp_secs, false)
}

fn message_record_from(
    phone: &str,
    id: &str,
    text: &str,
    timestamp_secs: i64,
    from_me: bool,
) -> Value {
    json!({
        "key": {
            "id": id,
            "remoteJid": format!("{phone}@s.whatsapp.net"),
            "fromMe": from_me
        },
        "pushName": "Test Customer",
        "messageType": "conversation",
        "message": {"conversation": text},
        "messageTimestamp": timestamp_secs
    })
}

fn message_event(instance: &str, id: &str, text: &str) -> Value {
    message_event_at(instance, id, text, 1795177000)
}

fn message_event_at(instance: &str, id: &str, text: &str, timestamp_secs: i64) -> Value {
    message_event_from(instance, id, text, PHONE, timestamp_secs)
}

fn message_event_from(
    instance: &str,
    id: &str,
    text: &str,
    phone: &str,
    timestamp_secs: i64,
) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": message_record_from(phone, id, text, timestamp_secs, false)
    })
}

fn device_record_at(id: &str, text: &str, timestamp_secs: i64) -> Value {
    message_record_from(PHONE, id, text, timestamp_secs, true)
}

fn reply_record_at(
    id: &str,
    text: &str,
    stanza_id: &str,
    quoted_text: &str,
    timestamp_secs: i64,
) -> Value {
    let mut record = message_record_at(id, text, timestamp_secs);
    record["contextInfo"] = json!({
        "stanzaId": stanza_id,
        "participant": format!("{PHONE}@s.whatsapp.net"),
        "quotedMessage": {"conversation": quoted_text}
    });
    record
}

fn reply_event_at(
    instance: &str,
    id: &str,
    text: &str,
    stanza_id: &str,
    quoted_text: &str,
    timestamp_secs: i64,
) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": reply_record_at(id, text, stanza_id, quoted_text, timestamp_secs)
    })
}

fn device_reply_record_at(
    id: &str,
    text: &str,
    stanza_id: &str,
    quoted_text: &str,
    timestamp_secs: i64,
) -> Value {
    let mut record = device_record_at(id, text, timestamp_secs);
    record["contextInfo"] = json!({
        "stanzaId": stanza_id,
        "participant": format!("{PHONE}@s.whatsapp.net"),
        "quotedMessage": {"conversation": quoted_text}
    });
    record
}

fn reaction_record_at(id: &str, target: &str, timestamp_secs: i64) -> Value {
    json!({
        "key": {
            "id": id,
            "remoteJid": format!("{PHONE}@s.whatsapp.net"),
            "fromMe": true
        },
        "messageType": "reactionMessage",
        "message": {
            "reactionMessage": {
                "key": {
                    "id": target,
                    "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                    "fromMe": false
                },
                "text": "👍",
                "senderTimestampMs": timestamp_secs * 1000
            }
        },
        "messageTimestamp": timestamp_secs
    })
}

fn image_event(instance: &str, id: &str, caption: &str) -> Value {
    image_event_at(instance, id, caption, 1795177000)
}

fn image_event_at(instance: &str, id: &str, caption: &str, timestamp_secs: i64) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "imageMessage",
            "message": {"imageMessage": {
                "mimetype": "image/png",
                "caption": caption,
                "url": "https://mmg.whatsapp.net/v/t62.7118-24/fake",
                "directPath": "/v/t62.7118-24/fake",
                "mediaKey": "fake-media-key",
                "jpegThumbnail": "ZmFrZS10aHVtYg=="
            }},
            "messageTimestamp": timestamp_secs
        }
    })
}

fn state_event(instance: &str, state: &str) -> Value {
    json!({
        "event": "connection.update",
        "instance": instance,
        "data": {"state": state}
    })
}

fn log_has_field(line: &str, key: &str, value: &str) -> bool {
    line.contains(&format!("{key}={value}")) || line.contains(&format!("{key}=\"{value}\""))
}

fn recorded_log(scenario: &Scenario, instance: &str, source: &str, status: &str) -> Option<usize> {
    let lines = scenario.log_lines();
    lines.iter().position(|line| {
        line.contains("WhatsApp message recorded")
            && log_has_field(line, "instance", instance)
            && log_has_field(line, "source", source)
            && log_has_field(line, "status", status)
    })
}

fn dropped_log(scenario: &Scenario, instance: &str, outcome: &str) -> bool {
    scenario.log_lines().iter().any(|line| {
        (line.contains("websocket event dropped")
            || line.contains("stale websocket event dropped")
            || line.contains("websocket route retired"))
            && log_has_field(line, "instance", instance)
            && log_has_field(line, "outcome", outcome)
    })
}

fn create_metadata_integration(
    store: &Store,
    label: &str,
    instance: Option<&str>,
) -> (OrgId, AgentId, IntegrationId) {
    let org = store
        .orgs()
        .create(NewOrg {
            name: format!("Org {label}"),
            slug: format!("org-{label}"),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: format!("Attendant {label}"),
                slug: format!("attendant-{label}"),
                model: "gemini-3.8-flash-tiered".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the agent")
        .id;
    let created = match instance {
        Some(name) => store.create_integration_with_config(
            org,
            agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": name}),
            None,
        ),
        None => store.create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned()),
    };
    let integration: IntegrationId = created
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    (org, agent, integration)
}

fn write_cluster_file(scenario: &Scenario, org: OrgId, owner: Option<&str>) {
    let mut orgs = BTreeMap::new();
    if let Some(owner) = owner {
        orgs.insert(org.to_string(), owner.to_owned());
    }
    let config = ClusterConfig {
        instance_id: "node-a".to_owned(),
        default_instance: Some("node-a".to_owned()),
        instances: vec![
            ClusterInstance {
                id: "node-a".to_owned(),
                url: "http://127.0.0.1:1".to_owned(),
            },
            ClusterInstance {
                id: "node-b".to_owned(),
                url: "http://127.0.0.1:2".to_owned(),
            },
        ],
        orgs,
    };
    fs::write(
        scenario.folder.join("cluster.toml"),
        toml::to_string(&config).expect("cluster toml"),
    )
    .expect("writes the cluster file");
}

async fn rename_integration_via_api(
    scenario: &Scenario,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    from: &str,
    to: &str,
) {
    scenario
        .store
        .set_integration_connection_state_for_instance(org, integration, None, from, "disconnected")
        .expect("marks the integration disconnected");
    let version = scenario
        .store
        .get_integration(org, agent, integration)
        .expect("integration")
        .version;
    let response = scenario
        .client
        .patch(format!(
            "{}/admin/v1/orgs/{}/agents/{}/integrations/{}",
            scenario.base, org, agent, integration
        ))
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", version.to_string())
        .json(&json!({"config_json": {"evolution_instance_name": to}}))
        .send()
        .await
        .expect("rename request");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{raw}");
    assert_eq!(body["configuration"]["evolution_instance_name"], to);
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_message_queues_turn_like_webhook() {
    let ws = build(
        "turn-ws",
        EvolutionInbound::Websocket,
        &[("a", "store-a")],
        None,
        ClusterFixture::None,
        Some(vec![response(REPLY)]),
    )
    .await;
    let hook = build(
        "turn-hook",
        EvolutionInbound::Webhook,
        &[("a", "store-a")],
        Some("http://harness.test"),
        ClusterFixture::None,
        Some(vec![response(REPLY)]),
    )
    .await;

    ws.wait_connected(1).await;
    let ws_member = ws.member(0).clone();
    ws.evo.emit(
        "messages.upsert",
        message_event("store-a", "MSG-WS-1", QUESTION),
    );
    wait_for("websocket reply sent", || {
        ws.sent_outbox(ws_member.org) == 1
    })
    .await;

    let hook_member = hook.member(0).clone();
    let (status, body) = hook
        .webhook(
            &hook_member,
            &message_event("store-a", "MSG-WS-1", QUESTION),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new");
    wait_for("webhook reply sent", || {
        hook.sent_outbox(hook_member.org) == 1
    })
    .await;

    for (label, scenario, member) in [
        ("websocket", &ws, &ws_member),
        ("webhook", &hook, &hook_member),
    ] {
        assert_eq!(scenario.llm_received(), 1, "{label} model calls");
        assert_eq!(scenario.pending(member.org), 0, "{label} pending inbox");
        let turns = scenario.turns(member.org);
        assert_eq!(turns.len(), 1, "{label} turns");
        assert_eq!(turns[0].state, TurnState::Completed, "{label} turn state");
        assert_eq!(
            scenario.stored_replies(member.org),
            vec![REPLY.to_owned()],
            "{label} stored reply"
        );
        assert_eq!(scenario.inbox_rows(), 1, "{label} inbox rows");
        assert_eq!(scenario.external_ids(), vec!["MSG-WS-1".to_owned()]);
    }
    assert_eq!(
        ws.evo.read(|data| data.sends.len()),
        1,
        "websocket mode sends the reply once"
    );
    assert_eq!(
        hook.evo.read(|data| data.sends.len()),
        1,
        "webhook mode sends the reply once"
    );
    wait_for("last event time recorded", || {
        ws.state.last_websocket_event_at("store-a") == Some(1_795_177_000_000)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicate_event_over_websocket_and_webhook_records_one_inbox_row() {
    let scenario = build(
        "duplicate",
        EvolutionInbound::Websocket,
        &[("a", "store-dup")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let member = scenario.member(0).clone();
    let event = message_event("store-dup", "MSG-DUP-1", "hello duplicate");
    scenario.evo.emit("messages.upsert", event.clone());
    wait_for("websocket inbox row", || scenario.inbox_rows() == 1).await;
    wait_for("websocket new log", || {
        recorded_log(&scenario, "store-dup", "websocket", "new").is_some()
    })
    .await;
    assert_eq!(scenario.pending(member.org), 1);

    let (status, body) = scenario.webhook(&member, &event).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "duplicate");
    assert_eq!(scenario.inbox_rows(), 1, "one inbox row after both paths");
    assert_eq!(scenario.external_ids(), vec!["MSG-DUP-1".to_owned()]);

    wait_for("ordered duplicate logs", || {
        matches!(
            (
                recorded_log(&scenario, "store-dup", "websocket", "new"),
                recorded_log(&scenario, "store-dup", "webhook", "duplicate"),
            ),
            (Some(first), Some(second)) if first < second
        )
    })
    .await;
    let lines: Vec<String> = scenario
        .log_lines()
        .into_iter()
        .filter(|line| line.contains("WhatsApp message recorded") && line.contains("store-dup"))
        .collect();
    println!("websocket duplicate demo:\n{}", lines.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn connection_update_open_marks_connected_and_syncs_owner_phone() {
    let scenario = build(
        "state-open",
        EvolutionInbound::Websocket,
        &[("a", "store-a")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let member = scenario.member(0).clone();
    scenario
        .evo
        .emit("connection.update", state_event("store-a", "open"));
    wait_for("integration connected and phone synced", || {
        scenario.integration_state(&member) == "connected"
            && scenario.integration_phone(&member).as_deref() == Some(OWNER_PHONE)
    })
    .await;
    assert_eq!(
        scenario.evo.read(|data| data.fetch_instances.clone()),
        vec!["store-a".to_owned()],
        "owner phone sync must call fetchInstances once for this instance"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cluster_reconciliation_only_touches_owned_instances() {
    let scenario = build(
        "cluster-reconcile",
        EvolutionInbound::Websocket,
        &[("a", "cluster-owned"), ("b", "cluster-foreign")],
        None,
        ClusterFixture::LocalOwned,
        None,
    )
    .await;
    scenario.wait_reconciled().await;
    let owned = scenario.member(0).clone();
    let foreign = scenario.member(1).clone();
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket reconciliation must not POST /webhook/set"
    );
    assert_eq!(
        scenario
            .evo
            .read(|data| data.connection_state_calls.clone()),
        vec!["cluster-owned".to_owned()]
    );
    assert!(scenario.evo.read(|data| data.fetch_instances.is_empty()));

    scenario.evo.with(|data| {
        data.webhook_calls.clear();
        data.connection_state_calls.clear();
        data.fetch_instances.clear();
    });
    scenario.evo.set_open("cluster-owned");
    scenario.evo.set_open("cluster-foreign");
    let summary =
        poph_server::evolution::reconcile_inbound(&scenario.state, EvolutionInbound::Websocket)
            .await;
    assert_eq!(summary.disabled, 0);
    assert_eq!(summary.failed, 0);
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket reconciliation must leave webhooks untouched"
    );
    assert_eq!(
        scenario
            .evo
            .read(|data| data.connection_state_calls.clone()),
        vec!["cluster-owned".to_owned()],
        "only the owned instance is queried"
    );
    assert_eq!(
        scenario.evo.read(|data| data.fetch_instances.clone()),
        vec!["cluster-owned".to_owned()],
        "only the owned instance syncs the owner phone"
    );
    assert_eq!(
        scenario.integration_phone(&owned).as_deref(),
        Some(OWNER_PHONE)
    );
    assert_eq!(scenario.integration_phone(&foreign), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_instance_and_other_node_org_are_dropped_without_rows() {
    let scenario = build(
        "cluster-filter",
        EvolutionInbound::Websocket,
        &[("a", "cluster-a"), ("b", "cluster-b")],
        None,
        ClusterFixture::LocalOwned,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket mode must not POST /webhook/set while routing events"
    );
    let owned = scenario.member(0).clone();
    let foreign = scenario.member(1).clone();
    scenario.evo.emit(
        "messages.upsert",
        message_event("ghost-cluster", "MSG-GHOST-1", "ghost text"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("cluster-b", "MSG-FOREIGN-1", "foreign text"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("cluster-a", "MSG-OWNED-1", "owned text"),
    );
    wait_for("owned inbox row", || scenario.inbox_rows() == 1).await;
    wait_for("owned pending row", || scenario.pending(owned.org) == 1).await;
    assert_eq!(
        scenario.external_ids(),
        vec!["MSG-OWNED-1".to_owned()],
        "only the owned instance writes an inbox row"
    );
    assert_eq!(scenario.pending(foreign.org), 0);
    assert_eq!(scenario.conversation_count(foreign.org), 0);
    wait_for("drop reason logs", || {
        dropped_log(&scenario, "ghost-cluster", "unknown_instance")
            && dropped_log(&scenario, "cluster-b", "foreign_org")
    })
    .await;
    assert!(
        !scenario.has_log(|line| {
            line.contains("websocket event processing failed")
                && (line.contains("ghost-cluster") || line.contains("cluster-b"))
        }),
        "dropped events must not produce processing errors"
    );
    assert!(
        !scenario.has_log(|line| line.contains("ghost text") || line.contains("foreign text")),
        "dropped events must not log payload text"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_never_mutates_previously_registered_webhooks_in_websocket_mode() {
    let scenario = build(
        "startup-ws",
        EvolutionInbound::Websocket,
        &[("a", "startup-a"), ("b", "startup-b")],
        Some("http://ignored.example.test"),
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_reconciled().await;
    scenario.wait_connected(1).await;
    scenario.evo.emit(
        "messages.upsert",
        message_event("startup-a", "MSG-STARTUP-1", "startup message"),
    );
    wait_for("startup instance message ingested", || {
        scenario.inbox_rows() == 1
    })
    .await;
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket mode must leave existing webhooks untouched: {:?}",
        scenario.evo.read(|data| data.webhook_calls.clone())
    );
    let handshakes = scenario.evo.read(|data| data.handshakes.clone());
    assert_eq!(handshakes.len(), 1);
    assert_eq!(handshakes[0].path, "/socket.io/");
    assert_eq!(handshakes[0].query, "EIO=4&transport=websocket");
    assert_eq!(handshakes[0].apikey.as_deref(), Some(scenario.key.as_str()));
    let warnings = scenario
        .log_lines()
        .into_iter()
        .filter(|line| {
            line.contains("webhook_base_url is configured while inbound mode is websocket")
        })
        .count();
    assert_eq!(warnings, 1, "webhook_base_url warning logged once");
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_registers_webhook_and_never_opens_websocket_in_webhook_mode() {
    let scenario = build(
        "startup-hook",
        EvolutionInbound::Webhook,
        &[("a", "hook-start")],
        Some("http://harness.test"),
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_reconciled().await;
    let member = scenario.member(0).clone();
    let calls = scenario.evo.read(|data| data.webhook_calls.clone());
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "hook-start");
    assert_eq!(
        calls[0].1,
        json!({
            "webhook": {
                "enabled": true,
                "url": format!(
                    "http://harness.test/webhook/evolution/{}/hook-start",
                    member.org
                ),
                "byEvents": false,
                "base64": false,
                "headers": {SECRET_HEADER: member.secret},
                "events": ["MESSAGES_UPSERT", "CONNECTION_UPDATE", "QRCODE_UPDATED", "CONTACTS_UPSERT"]
            }
        })
    );
    assert!(
        !scenario.state.evolution_socket_active(),
        "webhook mode must not start the websocket supervisor"
    );
    assert_eq!(
        scenario.evo.read(|data| data.connections),
        0,
        "webhook mode must not attempt a websocket connection"
    );
    assert!(scenario.evo.read(|data| data.handshakes.is_empty()));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_route_in_websocket_mode_wakes_supervisor_for_new_instance() {
    let scenario = build(
        "connect-route",
        EvolutionInbound::Websocket,
        &[],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;

    let org = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "New Org".to_owned(),
            slug: "new-org".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = scenario
        .store
        .agents()
        .create(
            org,
            NewAgent {
                name: "New Attendant".to_owned(),
                slug: "new-attendant".to_owned(),
                model: "gemini-3.8-flash-tiered".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the agent")
        .id;
    let integration: IntegrationId = scenario
        .store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let derived = effective_instance_name(&json!({}), None, integration);

    let response = scenario
        .client
        .post(format!(
            "{}/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/qrcode",
            scenario.base, org, agent, integration
        ))
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", "1")
        .json(&json!({}))
        .send()
        .await
        .expect("qrcode request");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{raw}");
    assert_eq!(body["inbound"], "ready");
    assert_eq!(body["instance"], derived);
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket connect must not POST /webhook/set: {:?}",
        scenario.evo.read(|data| data.webhook_calls.clone())
    );

    scenario.evo.emit(
        "messages.upsert",
        message_event(&derived, "MSG-NEW-1", "new instance message"),
    );
    wait_for("new instance event ingested", || scenario.inbox_rows() == 1).await;
    assert_eq!(scenario.pending(org), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-NEW-1".to_owned()]);
    assert_eq!(
        scenario.integration_state(&Member {
            org,
            agent,
            integration,
            instance: derived,
            secret: String::new(),
        }),
        "awaiting_scan"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dropped_socket_reconnects_and_keeps_ingesting() {
    let scenario = build(
        "reconnect",
        EvolutionInbound::Websocket,
        &[("a", "store-a")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let member = scenario.member(0).clone();
    scenario.evo.emit(
        "messages.upsert",
        message_event("store-a", "MSG-R1", "first"),
    );
    wait_for("first inbox row", || scenario.inbox_rows() == 1).await;

    scenario.evo.drop_socket();
    scenario.wait_connected(2).await;
    let handshakes = scenario.evo.read(|data| data.handshakes.clone());
    assert!(handshakes.len() >= 2);
    for handshake in &handshakes {
        assert_eq!(handshake.apikey.as_deref(), Some(scenario.key.as_str()));
        assert_eq!(handshake.path, "/socket.io/");
    }

    scenario.evo.emit(
        "messages.upsert",
        message_event("store-a", "MSG-R2", "second"),
    );
    wait_for("second inbox row after reconnect", || {
        scenario.inbox_rows() == 2
    })
    .await;
    assert_eq!(
        scenario.external_ids(),
        vec!["MSG-R1".to_owned(), "MSG-R2".to_owned()]
    );
    assert_eq!(scenario.pending(member.org), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_attachment_on_one_instance_does_not_delay_another() {
    let scenario = build(
        "slow-attachment",
        EvolutionInbound::Websocket,
        &[("a", "store-a"), ("b", "store-b")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let first = scenario.member(0).clone();
    let second = scenario.member(1).clone();
    let (entered, release) = scenario.evo.gate_download("MSG-SLOW-IMG");
    let started = std::time::Instant::now();
    scenario.evo.emit(
        "messages.upsert",
        image_event("store-a", "MSG-SLOW-IMG", "slow"),
    );
    wait_for("first instance row while its download is held", || {
        scenario.pending(first.org) == 1
    })
    .await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    scenario.evo.emit(
        "messages.upsert",
        message_event("store-b", "MSG-FAST-1", "fast"),
    );
    wait_for("second instance inbox row while first downloads", || {
        scenario.pending(second.org) == 1
    })
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "websocket recorded the messages in {:?} while the file was held",
        started.elapsed()
    );
    assert_eq!(scenario.inbox_rows(), 2);
    assert_eq!(
        scenario
            .attachment_state(first.org, "MSG-SLOW-IMG")
            .as_deref(),
        Some("pending")
    );

    release.notify_one();
    wait_for("first instance media ready after release", || {
        scenario.attachment_ready(first.org, "MSG-SLOW-IMG")
    })
    .await;
    let ids = scenario.external_ids();
    assert!(ids.contains(&"MSG-SLOW-IMG".to_owned()));
    assert!(ids.contains(&"MSG-FAST-1".to_owned()));
    assert_eq!(scenario.pending(first.org), 1);
    assert_eq!(scenario.pending(second.org), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_route_already_open_in_websocket_mode_wakes_supervisor_and_refreshes_index() {
    let scenario = build(
        "connect-open",
        EvolutionInbound::Websocket,
        &[],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let (org, agent, integration) =
        create_metadata_integration(&scenario.store, "connect-open-meta", None);
    let derived = effective_instance_name(&json!({}), None, integration);
    scenario.evo.set_open(&derived);
    let version = scenario
        .store
        .get_integration(org, agent, integration)
        .expect("integration")
        .version;
    let response = scenario
        .client
        .post(format!(
            "{}/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/qrcode",
            scenario.base, org, agent, integration
        ))
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", version.to_string())
        .json(&json!({}))
        .send()
        .await
        .expect("qrcode request");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{raw}");
    assert_eq!(body["state"], "open");
    assert_eq!(body["connection_state"], "connected");
    assert_eq!(body["inbound"], "ready");
    assert!(
        scenario.evo.read(|data| data.webhook_calls.is_empty()),
        "websocket already-open connect must not POST /webhook/set: {:?}",
        scenario.evo.read(|data| data.webhook_calls.clone())
    );
    assert!(
        scenario
            .evo
            .read(|data| data.fetch_instances.contains(&derived)),
        "owner phone sync queried the new instance"
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event(&derived, "MSG-OPEN-1", "open instance message"),
    );
    wait_for("already-open instance event ingested", || {
        scenario.inbox_rows() == 1
    })
    .await;
    assert_eq!(scenario.pending(org), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-OPEN-1".to_owned()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_connect_open_branch_keeps_registration_untouched() {
    let scenario = build(
        "hook-open",
        EvolutionInbound::Webhook,
        &[("a", "hook-open-inst")],
        Some("http://harness.test"),
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_reconciled().await;
    let member = scenario.member(0).clone();
    scenario.evo.set_open(&member.instance);
    let calls_before = scenario.evo.read(|data| data.webhook_calls.len());
    assert_eq!(calls_before, 1);
    let version = scenario
        .store
        .get_integration(member.org, member.agent, member.integration)
        .expect("integration")
        .version;
    let response = scenario
        .client
        .post(format!(
            "{}/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/qrcode",
            scenario.base, member.org, member.agent, member.integration
        ))
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", version.to_string())
        .json(&json!({}))
        .send()
        .await
        .expect("qrcode request");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{raw}");
    assert_eq!(body["state"], "open");
    assert_eq!(body["connection_state"], "connected");
    assert_eq!(body["phone"], OWNER_PHONE);
    assert_eq!(body["inbound"], "ready");
    assert_eq!(
        scenario.evo.read(|data| data.webhook_calls.len()),
        calls_before,
        "webhook mode open branch does not register again"
    );
    assert_eq!(scenario.integration_state(&member), "connected");
    assert!(!scenario.state.evolution_socket_active());
    assert_eq!(scenario.evo.read(|data| data.connections), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn integration_rename_drops_old_instance_immediately_and_routes_new_name() {
    let scenario = build(
        "rename",
        EvolutionInbound::Websocket,
        &[],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let (org, agent, integration) =
        create_metadata_integration(&scenario.store, "rename-meta", Some("route-x"));
    scenario.evo.emit(
        "messages.upsert",
        message_event("route-x", "MSG-X-1", "first"),
    );
    wait_for("first dynamic instance row", || scenario.inbox_rows() == 1).await;
    assert_eq!(scenario.pending(org), 1);

    rename_integration_via_api(&scenario, org, agent, integration, "route-x", "route-y").await;
    scenario.evo.emit(
        "messages.upsert",
        message_event("route-x", "MSG-X-STALE", "stale"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("route-y", "MSG-Y-1", "new name"),
    );
    wait_for("renamed instance row ingested", || {
        scenario.inbox_rows() == 2
    })
    .await;
    let ids = scenario.external_ids();
    assert_eq!(ids.len(), 2, "stale event must not write: {ids:?}");
    assert!(ids.contains(&"MSG-X-1".to_owned()));
    assert!(ids.contains(&"MSG-Y-1".to_owned()));
    assert!(!ids.contains(&"MSG-X-STALE".to_owned()));
    wait_for("old route drop reason", || {
        dropped_log(&scenario, "route-x", "unknown_instance")
            || dropped_log(&scenario, "route-x", "stale_route")
    })
    .await;
    assert!(!scenario.has_log(|line| {
        line.contains("websocket event processing failed") && line.contains("route-x")
    }));
}

#[tokio::test(flavor = "multi_thread")]
async fn renamed_integration_keeps_media_recorded_before_the_rename() {
    let scenario = build(
        "rename-gate",
        EvolutionInbound::Websocket,
        &[],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let (org_a, agent_a, integration_a) =
        create_metadata_integration(&scenario.store, "rename-gate-a", Some("gate-x"));
    let (org_b, _agent_b, _integration_b) =
        create_metadata_integration(&scenario.store, "rename-gate-b", Some("gate-b"));
    let (entered, release) = scenario.evo.gate_download("MSG-GATE-IMG");
    scenario.evo.emit(
        "messages.upsert",
        image_event("gate-x", "MSG-GATE-IMG", "gated"),
    );
    wait_for("gated media row", || scenario.pending(org_a) == 1).await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    scenario.evo.emit(
        "messages.upsert",
        message_event("gate-b", "MSG-GATE-B", "marker"),
    );
    wait_for("marker instance row", || scenario.pending(org_b) == 1).await;

    rename_integration_via_api(&scenario, org_a, agent_a, integration_a, "gate-x", "gate-y").await;
    scenario.evo.emit(
        "messages.upsert",
        message_event("gate-x", "MSG-GATE-STALE", "stale"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("gate-y", "MSG-GATE-NEW", "new name"),
    );
    wait_for("new name row after rename", || scenario.inbox_rows() >= 3).await;
    assert!(
        dropped_log(&scenario, "gate-x", "unknown_instance")
            || dropped_log(&scenario, "gate-x", "stale_route"),
        "old route must be retired with a reason"
    );
    release.notify_one();
    wait_for("media recorded before rename finishes downloading", || {
        scenario.attachment_ready(org_a, "MSG-GATE-IMG")
    })
    .await;
    let ids = scenario.external_ids();
    assert!(ids.contains(&"MSG-GATE-IMG".to_owned()));
    assert!(ids.contains(&"MSG-GATE-B".to_owned()));
    assert!(ids.contains(&"MSG-GATE-NEW".to_owned()));
    assert!(!ids.contains(&"MSG-GATE-STALE".to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn cluster_reload_drops_events_from_old_owner_immediately() {
    let scenario = build(
        "cluster-move-out",
        EvolutionInbound::Websocket,
        &[("a", "move-out")],
        None,
        ClusterFixture::LocalOwned,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let member = scenario.member(0).clone();
    scenario.evo.emit(
        "messages.upsert",
        message_event("move-out", "MSG-BEFORE", "before"),
    );
    wait_for("owned row before reload", || scenario.inbox_rows() == 1).await;
    write_cluster_file(&scenario, member.org, Some("node-b"));
    poph_server::cluster::reload(&scenario.state).expect("cluster reload");
    scenario.evo.emit(
        "messages.upsert",
        message_event("move-out", "MSG-AFTER", "after"),
    );
    wait_for("foreign drop after reload", || {
        dropped_log(&scenario, "move-out", "foreign_org")
    })
    .await;
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-BEFORE".to_owned()]);
    assert_eq!(
        scenario
            .store
            .get_integration(member.org, member.agent, member.integration)
            .expect("integration")
            .status,
        "active"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cluster_reload_assigns_org_to_local_and_accepts_immediately() {
    let scenario = build(
        "cluster-move-in",
        EvolutionInbound::Websocket,
        &[("a", "move-in")],
        None,
        ClusterFixture::RemoteOwned,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    assert!(scenario.evo.read(|data| data.webhook_calls.is_empty()));
    assert!(
        scenario
            .evo
            .read(|data| data.connection_state_calls.is_empty())
    );
    let member = scenario.member(0).clone();
    write_cluster_file(&scenario, member.org, None);
    poph_server::cluster::reload(&scenario.state).expect("cluster reload");
    scenario.evo.emit(
        "messages.upsert",
        message_event("move-in", "MSG-MOVE-IN", "new owner"),
    );
    wait_for("event accepted after becoming owned", || {
        scenario.inbox_rows() == 1
    })
    .await;
    assert_eq!(scenario.pending(member.org), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-MOVE-IN".to_owned()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn gated_attachment_does_not_block_other_instances_or_heartbeat() {
    let scenario = build(
        "saturation",
        EvolutionInbound::Websocket,
        &[("a", "sat-a"), ("b", "sat-b")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let first = scenario.member(0).clone();
    let second = scenario.member(1).clone();
    let (entered, release) = scenario.evo.gate_download("MSG-SAT-IMG");
    scenario.evo.emit(
        "messages.upsert",
        image_event("sat-a", "MSG-SAT-IMG", "gated"),
    );
    wait_for("gated instance row", || scenario.pending(first.org) == 1).await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    for index in 0..4 {
        scenario.evo.emit(
            "messages.upsert",
            message_event("sat-a", &format!("MSG-SAT-{index}"), "queued"),
        );
    }
    scenario.evo.ping();
    scenario.evo.emit(
        "messages.upsert",
        message_event("sat-b", "MSG-SAT-B", "other instance"),
    );
    wait_for("other instance row during gated download", || {
        scenario.pending(second.org) == 1
    })
    .await;
    wait_for("heartbeat pong during gated download", || {
        scenario
            .evo
            .client_frames()
            .iter()
            .any(|frame| frame == "3")
    })
    .await;
    assert_eq!(scenario.inbox_rows(), 6);
    assert_eq!(
        scenario
            .attachment_state(first.org, "MSG-SAT-IMG")
            .as_deref(),
        Some("pending")
    );
    release.notify_one();
    wait_for("gated media ready", || {
        scenario.attachment_ready(first.org, "MSG-SAT-IMG")
    })
    .await;
    assert_eq!(scenario.inbox_rows(), 6);
    assert!(!scenario
        .has_log(|line| line.contains("queue_full") && log_has_field(line, "instance", "sat-a")));
}

#[tokio::test(flavor = "multi_thread")]
async fn ignored_event_does_not_advance_last_event_time() {
    let scenario = build(
        "watermark",
        EvolutionInbound::Websocket,
        &[("a", "watermark-a")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    scenario.evo.emit(
        "messages.upsert",
        message_event("watermark-a", "MSG-W-1", "first"),
    );
    wait_for("first timestamp recorded", || {
        scenario.inbox_rows() == 1
            && scenario.state.last_websocket_event_at("watermark-a") == Some(1_795_177_000_000)
    })
    .await;
    scenario.evo.emit(
        "send.message",
        json!({
            "event": "send.message",
            "instance": "watermark-a",
            "data": {"messageTimestamp": 1795577000}
        }),
    );
    scenario.evo.emit("messages.upsert", {
        let mut event = message_event("watermark-a", "MSG-W-2", "second");
        event["data"]["messageTimestamp"] = json!(1795177001);
        event
    });
    wait_for("second timestamp recorded", || {
        scenario.inbox_rows() == 2
            && scenario.state.last_websocket_event_at("watermark-a") == Some(1_795_177_001_000)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn graceful_shutdown_keeps_recorded_messages_and_stops_gated_download() {
    let mut scenario = build(
        "shutdown",
        EvolutionInbound::Websocket,
        &[("a", "shut-a"), ("b", "shut-b")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    let first = scenario.member(0).clone();
    let second = scenario.member(1).clone();
    let (entered, release) = scenario.evo.gate_download("MSG-SHUT-IMG");
    scenario.evo.emit(
        "messages.upsert",
        image_event("shut-a", "MSG-SHUT-IMG", "gated"),
    );
    wait_for("gated media row before shutdown", || {
        scenario.pending(first.org) == 1
    })
    .await;
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    scenario.evo.emit(
        "messages.upsert",
        message_event("shut-a", "MSG-SHUT-AFTER", "recorded before shutdown"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("shut-b", "MSG-SHUT-B", "marker"),
    );
    wait_for("marker row before shutdown", || {
        scenario.pending(second.org) == 1
    })
    .await;
    wait_for("second row on the first instance", || {
        scenario.inbox_rows() == 3
    })
    .await;
    scenario.shutdown().await;
    assert!(!scenario.state.evolution_socket_active());
    assert_eq!(scenario.inbox_rows(), 3);
    let ids = scenario.external_ids();
    assert!(ids.contains(&"MSG-SHUT-IMG".to_owned()));
    assert!(ids.contains(&"MSG-SHUT-AFTER".to_owned()));
    assert!(ids.contains(&"MSG-SHUT-B".to_owned()));
    release.notify_one();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(scenario.inbox_rows(), 3);
    assert_eq!(
        scenario
            .attachment_state(first.org, "MSG-SHUT-IMG")
            .as_deref(),
        Some("pending")
    );
}

const CLOCK_BASE_MS: i64 = 1_797_900_000_000;
const CLOCK_BASE_SECS: i64 = 1_797_900_000;

fn recovery_requests(scenario: &Scenario) -> Vec<(String, Value)> {
    scenario
        .evo
        .find_messages_requests()
        .into_iter()
        .filter(|(_, body)| body.pointer("/where/messageType").is_none())
        .collect()
}

fn request_window(body: &Value) -> (i64, i64) {
    (
        body.pointer("/where/messageTimestamp/gte")
            .and_then(Value::as_i64)
            .expect("window gte"),
        body.pointer("/where/messageTimestamp/lte")
            .and_then(Value::as_i64)
            .expect("window lte"),
    )
}

fn catchup_log_has(scenario: &Scenario, instance: &str, fields: &[(&str, &str)]) -> bool {
    scenario.log_lines().iter().any(|line| {
        line.contains("catch-up finished")
            && log_has_field(line, "instance", instance)
            && fields
                .iter()
                .all(|(key, value)| log_has_field(line, key, value))
    })
}

async fn catchup_scenario(
    label: &str,
    instance: &str,
    scripts: Option<Vec<Script>>,
    now_ms: i64,
) -> Scenario {
    let scenario = build_timed(
        label,
        EvolutionInbound::Websocket,
        &[("a", instance)],
        None,
        ClusterFixture::None,
        scripts,
        now_ms,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.wait_reconciled().await;
    scenario.wait_catchup_finished(instance, 1).await;
    scenario
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_after_reconnect_records_gap_messages_once_and_queues_turns_once() {
    let scenario = catchup_scenario(
        "catchup-reconnect",
        "reconnect-a",
        Some(vec![response(REPLY), response(REPLY), response(REPLY)]),
        CLOCK_BASE_MS,
    )
    .await;
    let member = scenario.member(0).clone();
    for phone in ["5511999990001", "5511999990002", "5511999990003"] {
        let id = format!("MSG-GAP-{phone}");
        let record = message_record_from(phone, &id, "recovered", CLOCK_BASE_SECS - 60, false);
        scenario.evo.push_messages("reconnect-a", vec![record]);
    }
    scenario.evo.drop_socket();
    scenario.wait_connected(2).await;
    wait_for("three recovered inbox rows", || scenario.inbox_rows() == 3).await;
    wait_for("three turns completed", || scenario.turns_count() == 3).await;
    wait_for("three replies sent", || {
        scenario.sent_outbox(member.org) == 3
    })
    .await;
    assert_eq!(scenario.pending(member.org), 0);
    assert_eq!(scenario.llm_received(), 3);
    let mut ids = scenario.external_ids();
    ids.sort();
    assert_eq!(
        ids,
        vec![
            "MSG-GAP-5511999990001",
            "MSG-GAP-5511999990002",
            "MSG-GAP-5511999990003"
        ]
    );
    assert!(catchup_log_has(
        &scenario,
        "reconnect-a",
        &[("scanned", "3"), ("new", "3"), ("duplicate", "0")]
    ));
    let catchup_new = scenario
        .log_lines()
        .iter()
        .filter(|line| {
            line.contains("WhatsApp message recorded")
                && log_has_field(line, "instance", "reconnect-a")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "new")
        })
        .count();
    assert_eq!(
        catchup_new, 3,
        "each recovered message logged as catchup new"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_race_with_live_event_records_one_inbox_row() {
    let scenario = catchup_scenario("catchup-race", "race-a", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    let record = message_record_at("MSG-RACE-1", "same message", CLOCK_BASE_SECS - 30);
    scenario.evo.push_messages("race-a", vec![record.clone()]);
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let (entered, release) = scenario.evo.gate_find_messages();
    let state = scenario.state.clone();
    let channel = scenario.channel("race-a");
    let task = tokio::spawn(async move { run_catchup(&state, &channel, None).await });
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("findMessages request entered the gate");
    scenario.evo.emit(
        "messages.upsert",
        json!({"event": "messages.upsert", "instance": "race-a", "data": record}),
    );
    wait_for("live inbox row", || {
        scenario.inbox_rows() == 1 && scenario.pending(member.org) == 1
    })
    .await;
    release.notify_one();
    let summary = task.await.expect("catch-up task");
    assert_eq!(summary.scanned, 1, "catch-up scanned");
    assert_eq!(summary.new, 0, "catch-up new");
    assert_eq!(summary.duplicate, 1, "catch-up duplicate");
    assert_eq!(scenario.inbox_rows(), 1, "one inbox row after the race");
    assert_eq!(scenario.external_ids(), vec!["MSG-RACE-1".to_owned()]);
    assert_eq!(scenario.pending(member.org), 1, "one pending entry");
    wait_for("both path logs", || {
        recorded_log(&scenario, "race-a", "websocket", "new").is_some()
            && recorded_log(&scenario, "race-a", "catchup", "duplicate").is_some()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_clamps_window_to_max_lookback() {
    let scenario = catchup_scenario("catchup-lookback", "lookback-a", None, CLOCK_BASE_MS).await;
    let old_sec = CLOCK_BASE_SECS - 7 * 3600;
    let recent_sec = CLOCK_BASE_SECS - 60;
    scenario.evo.push_messages(
        "lookback-a",
        vec![
            message_record_at("MSG-OLD-1", "too old", old_sec),
            message_record_at("MSG-RECENT-1", "recent", recent_sec),
        ],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("lookback-a");
    let summary = run_catchup(&state, &channel, Some(old_sec * 1000)).await;
    let expected_since = CLOCK_BASE_MS - 21_600_000;
    assert_eq!(summary.since_ms, expected_since);
    assert_eq!(summary.until_ms, CLOCK_BASE_MS);
    assert_eq!(summary.scanned, 1);
    assert_eq!(summary.new, 1);
    let requests = recovery_requests(&scenario);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        request_window(&requests[0].1),
        (expected_since, CLOCK_BASE_MS)
    );
    assert_eq!(scenario.external_ids(), vec!["MSG-RECENT-1".to_owned()]);
    assert_eq!(
        scenario.pending(scenario.member(0).org),
        1,
        "only the recent message is pending"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_records_from_me_device_message_and_discards_echo() {
    let scenario = catchup_scenario("catchup-device", "device-a", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    scenario
        .store
        .matrix()
        .enable(member.org)
        .expect("enables matrix module");
    let (status, body) = scenario
        .webhook(
            &member,
            &message_event_at("device-a", "MSG-NORMAL-1", "hello", CLOCK_BASE_SECS - 300),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new");
    wait_for("normal inbox row", || scenario.inbox_rows() == 1).await;
    let conversation = scenario
        .store
        .conversations()
        .list(member.org, None, Page::with_limit(5))
        .expect("lists conversations")[0]
        .id
        .to_string();
    {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at, sent_at, external_message_id)
                 VALUES ('out-echo-1', ?1, ?2, 'turn-echo-1', 0, 'text', '{\"text\":\"echo\"}',
                     'sent', 1, ?3, ?3, 'MSG-ECHO-1')",
                rusqlite::params![member.org.to_string(), &conversation, CLOCK_BASE_MS],
            )
            .expect("inserts confirmed outgoing message");
    }
    scenario.evo.push_messages(
        "device-a",
        vec![
            device_record_at("MSG-DEV-1", "answered on the phone", CLOCK_BASE_SECS - 60),
            device_record_at("MSG-ECHO-1", "echo", CLOCK_BASE_SECS - 30),
        ],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("device-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 2);
    assert_eq!(summary.new, 1);
    assert_eq!(summary.ignored, 1);
    assert_eq!(summary.duplicate, 0);
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let (direction, origin, turn_id, text): (String, String, Option<String>, String) = connection
        .query_row(
            "SELECT direction, origin, turn_id, text FROM messages WHERE external_id = 'MSG-DEV-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("device message row");
    assert_eq!(direction, "out");
    assert_eq!(origin, "device");
    assert_eq!(turn_id, None);
    assert_eq!(text, "answered on the phone");
    let conversation_status: String = connection
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [&conversation],
            |row| row.get(0),
        )
        .expect("conversation status");
    assert_eq!(conversation_status, "transferred");
    let echo_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-ECHO-1'",
            [],
            |row| row.get(0),
        )
        .expect("counts echo rows");
    assert_eq!(echo_count, 0, "echo of our own send is discarded");
    assert_eq!(scenario.external_ids(), vec!["MSG-NORMAL-1".to_owned()]);
    assert_eq!(scenario.pending(member.org), 1);
    wait_for("device message log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "device-a")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "new")
        })
    })
    .await;
    assert!(catchup_log_has(
        &scenario,
        "device-a",
        &[("scanned", "2"), ("new", "1"), ("ignored", "1")]
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_skips_reaction_records() {
    let scenario = catchup_scenario("catchup-reaction", "reaction-a", None, CLOCK_BASE_MS).await;
    scenario.evo.push_messages(
        "reaction-a",
        vec![
            message_record_at("MSG-REACT-TARGET", "normal", CLOCK_BASE_SECS - 30),
            reaction_record_at("MSG-REACT-1", "MSG-REACT-TARGET", CLOCK_BASE_SECS - 60),
        ],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("reaction-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 2);
    assert_eq!(summary.new, 1);
    assert_eq!(summary.ignored, 1);
    assert_eq!(summary.duplicate, 0);
    assert_eq!(scenario.external_ids(), vec!["MSG-REACT-TARGET".to_owned()]);
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let reactions: i64 = connection
        .query_row("SELECT COUNT(*) FROM message_reactions", [], |row| {
            row.get(0)
        })
        .expect("counts reactions");
    let events: i64 = connection
        .query_row("SELECT COUNT(*) FROM message_reaction_events", [], |row| {
            row.get(0)
        })
        .expect("counts reaction events");
    assert_eq!(reactions, 0, "reaction records are skipped");
    assert_eq!(events, 0, "reaction records are skipped");
    assert!(catchup_log_has(
        &scenario,
        "reaction-a",
        &[("scanned", "2"), ("new", "1"), ("ignored", "1")]
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_paginates_across_three_pages() {
    let scenario = catchup_scenario("catchup-pages", "pages-a", None, CLOCK_BASE_MS).await;
    let records: Vec<Value> = (0..103)
        .map(|index| {
            message_record_at(
                &format!("MSG-PAGE-{index:03}"),
                "paginated",
                CLOCK_BASE_SECS - 300 + index as i64,
            )
        })
        .collect();
    scenario.evo.push_messages("pages-a", records);
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("pages-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.pages, 3);
    assert_eq!(summary.scanned, 103);
    assert_eq!(summary.new, 103);
    assert_eq!(summary.duplicate, 0);
    assert!(!summary.truncated);
    assert!(!summary.fetch_failed);
    let requests = recovery_requests(&scenario);
    assert_eq!(requests.len(), 3);
    let expected_window = (CLOCK_BASE_MS - 21_600_000, CLOCK_BASE_MS);
    for (index, (instance, body)) in requests.iter().enumerate() {
        assert_eq!(instance, "pages-a");
        assert_eq!(body["page"], json!(index + 1));
        assert_eq!(body["offset"], json!(50));
        assert_eq!(request_window(body), expected_window);
    }
    assert_eq!(scenario.inbox_rows(), 103);
    assert_eq!(scenario.external_ids().len(), 103);
    assert!(catchup_log_has(
        &scenario,
        "pages-a",
        &[
            ("scanned", "103"),
            ("new", "103"),
            ("duplicate", "0"),
            ("pages", "3")
        ]
    ));
    assert!(!scenario.has_log(|line| {
        line.contains("page cap") && log_has_field(line, "instance", "pages-a")
    }));
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_page_cap_warns_and_stops_at_hundred_pages() {
    let scenario = catchup_scenario("catchup-page-cap", "pages-cap", None, CLOCK_BASE_MS).await;
    let records: Vec<Value> = (0..5050)
        .map(|index| {
            reaction_record_at(
                &format!("MSG-CAP-R-{index:05}"),
                "MSG-CAP-TARGET",
                CLOCK_BASE_SECS - 60,
            )
        })
        .collect();
    scenario.evo.push_messages("pages-cap", records);
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("pages-cap");
    let summary = run_catchup(&state, &channel, None).await;
    assert!(summary.truncated);
    assert_eq!(summary.pages, 100);
    assert_eq!(summary.scanned, 5000);
    assert_eq!(summary.ignored, 5000);
    assert_eq!(scenario.inbox_rows(), 0);
    let requests = recovery_requests(&scenario);
    assert_eq!(requests.len(), 100);
    for (index, (_, body)) in requests.iter().enumerate() {
        assert_eq!(body["page"], json!(index + 1));
    }
    assert!(scenario.has_log(|line| {
        line.contains("catch-up stopped at the page cap")
            && log_has_field(line, "instance", "pages-cap")
            && log_has_field(line, "outcome", "page_cap")
    }));
    assert!(catchup_log_has(
        &scenario,
        "pages-cap",
        &[("scanned", "5000"), ("new", "0"), ("ignored", "5000")]
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_failure_is_logged_and_retried_on_next_trigger() {
    let scenario = catchup_scenario("catchup-failure", "fail-a", None, CLOCK_BASE_MS).await;
    scenario.evo.fail_find_messages(1);
    scenario
        .evo
        .emit("connection.update", state_event("fail-a", "open"));
    wait_for("findMessages failure log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("catch-up findMessages failed")
                && log_has_field(line, "instance", "fail-a")
                && log_has_field(line, "outcome", "find_messages_failed")
                && log_has_field(line, "status", "503")
        })
    })
    .await;
    wait_for("failed pass summary", || {
        scenario
            .log_lines()
            .iter()
            .filter(|line| {
                line.contains("catch-up finished")
                    && log_has_field(line, "instance", "fail-a")
                    && log_has_field(line, "fetch_failed", "true")
            })
            .count()
            >= 1
    })
    .await;
    assert_eq!(scenario.inbox_rows(), 0);
    scenario.evo.push_messages(
        "fail-a",
        vec![message_record_at(
            "MSG-RETRY-1",
            "retried",
            CLOCK_BASE_SECS - 30,
        )],
    );
    scenario
        .evo
        .emit("connection.update", state_event("fail-a", "open"));
    wait_for("retried catch-up row", || scenario.inbox_rows() == 1).await;
    assert_eq!(scenario.external_ids(), vec!["MSG-RETRY-1".to_owned()]);
    assert!(catchup_log_has(
        &scenario,
        "fail-a",
        &[("scanned", "1"), ("new", "1"), ("duplicate", "0")]
    ));
    wait_for("retried catch-up source log", || {
        recorded_log(&scenario, "fail-a", "catchup", "new").is_some()
    })
    .await;
    scenario.evo.emit(
        "messages.upsert",
        message_event_at("fail-a", "MSG-LIVE-1", "still alive", CLOCK_BASE_SECS - 10),
    );
    wait_for("live row after failure", || scenario.inbox_rows() == 2).await;
    wait_for("live source log after failure", || {
        recorded_log(&scenario, "fail-a", "websocket", "new").is_some()
    })
    .await;
    assert!(scenario.state.evolution_socket_active());
}

#[tokio::test(flavor = "multi_thread")]
async fn ignored_events_before_open_do_not_move_watermark_past_gap() {
    let base = 1_797_800_000_000i64;
    let base_sec = base / 1000;
    let scenario = catchup_scenario("catchup-watermark", "watermark-gap-a", None, base).await;
    let member = scenario.member(0).clone();
    scenario.evo.emit(
        "messages.upsert",
        message_event_at("watermark-gap-a", "MSG-BASE-1", "baseline", base_sec - 60),
    );
    wait_for("baseline watermark", || {
        scenario.inbox_rows() == 1
            && scenario.state.last_websocket_event_at("watermark-gap-a")
                == Some((base_sec - 60) * 1000)
    })
    .await;
    let next = base + 600_000;
    let next_sec = next / 1000;
    scenario.set_clock(next);
    scenario.evo.push_messages(
        "watermark-gap-a",
        vec![message_record_at(
            "MSG-WGAP-1",
            "missed during gap",
            base_sec + 300,
        )],
    );
    scenario.evo.emit(
        "messages.upsert",
        json!({
            "event": "messages.upsert",
            "instance": "watermark-gap-a",
            "data": {
                "key": {
                    "id": "MSG-IGNORED-1",
                    "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                    "fromMe": false
                },
                "message": {},
                "messageTimestamp": next_sec
            }
        }),
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    scenario
        .evo
        .emit("connection.update", state_event("watermark-gap-a", "open"));
    wait_for("connected state", || {
        scenario.integration_state(&member) == "connected"
    })
    .await;
    wait_for("gap inbox row", || scenario.inbox_rows() == 2).await;
    assert_eq!(
        scenario.state.last_websocket_event_at("watermark-gap-a"),
        Some((base_sec - 60) * 1000),
        "ignored event and open event do not move the watermark past the gap"
    );
    let mut ids = scenario.external_ids();
    ids.sort();
    assert_eq!(ids, vec!["MSG-BASE-1".to_owned(), "MSG-WGAP-1".to_owned()]);
    let requests = recovery_requests(&scenario);
    assert!(!requests.is_empty());
    assert_eq!(request_window(&requests[0].1), (base - 120_000, next));
    assert!(catchup_log_has(
        &scenario,
        "watermark-gap-a",
        &[("scanned", "1"), ("new", "1")]
    ));
    let catchup_rows = scenario
        .log_lines()
        .iter()
        .filter(|line| {
            line.contains("WhatsApp message recorded")
                && log_has_field(line, "instance", "watermark-gap-a")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "new")
        })
        .count();
    assert_eq!(catchup_rows, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn overflow_during_blocked_worker_preserves_earliest_gap_boundary() {
    let scenario = catchup_scenario("catchup-overflow", "overflow-a", None, CLOCK_BASE_MS).await;
    let (entered, release) = scenario.evo.gate_owner_phone();
    scenario.evo.emit(
        "connection.update",
        json!({
            "event": "connection.update",
            "instance": "overflow-a",
            "data": {"state": "open"}
        }),
    );
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("owner fetch started");
    for index in 0..256 {
        scenario.evo.emit(
            "send.message",
            json!({
                "event": "send.message",
                "instance": "overflow-a",
                "data": {"id": format!("IGNORED-{index}")}
            }),
        );
    }
    for index in 0..3 {
        let record = message_record_at(
            &format!("MSG-OVER-DROP-{index}"),
            "dropped during gate",
            CLOCK_BASE_SECS + 5,
        );
        scenario
            .evo
            .push_messages("overflow-a", vec![record.clone()]);
        scenario.evo.emit(
            "messages.upsert",
            json!({"event": "messages.upsert", "instance": "overflow-a", "data": record}),
        );
    }
    wait_for("three queue_full overflow logs", || {
        scenario
            .log_lines()
            .iter()
            .filter(|line| {
                line.contains("queue_full") && log_has_field(line, "instance", "overflow-a")
            })
            .count()
            >= 3
    })
    .await;
    let next = CLOCK_BASE_MS + 300_000;
    scenario.set_clock(next);
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    release.notify_one();
    wait_for("recovered inbox rows", || scenario.inbox_rows() == 3).await;
    let mut ids = scenario.external_ids();
    ids.sort();
    assert_eq!(
        ids,
        vec![
            "MSG-OVER-DROP-0".to_owned(),
            "MSG-OVER-DROP-1".to_owned(),
            "MSG-OVER-DROP-2".to_owned(),
        ]
    );
    let expected_since = CLOCK_BASE_MS + 5_000 - 120_000;
    let requests = recovery_requests(&scenario);
    assert!(!requests.is_empty());
    assert_eq!(request_window(&requests[0].1), (expected_since, next));
    assert!(catchup_log_has(
        &scenario,
        "overflow-a",
        &[("scanned", "3"), ("new", "3"), ("duplicate", "0")]
    ));
    let catchup_rows = scenario
        .log_lines()
        .iter()
        .filter(|line| {
            line.contains("WhatsApp message recorded")
                && log_has_field(line, "instance", "overflow-a")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "new")
        })
        .count();
    assert_eq!(catchup_rows, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_checkpoint_second_pass_reports_duplicates() {
    let scenario =
        catchup_scenario("catchup-checkpoint", "checkpoint-a", None, CLOCK_BASE_MS).await;
    scenario.evo.push_messages(
        "checkpoint-a",
        vec![
            message_record_at("MSG-CK-1", "one", CLOCK_BASE_SECS - 30),
            message_record_at("MSG-CK-2", "two", CLOCK_BASE_SECS - 20),
            message_record_at("MSG-CK-3", "three", CLOCK_BASE_SECS - 10),
        ],
    );
    let state = scenario.state.clone();
    let channel = scenario.channel("checkpoint-a");
    let first = run_catchup(&state, &channel, None).await;
    assert_eq!(first.scanned, 3);
    assert_eq!(first.new, 3);
    assert_eq!(first.duplicate, 0);
    let second = run_catchup(&state, &channel, None).await;
    assert_eq!(second.scanned, 3);
    assert_eq!(second.new, 0);
    assert_eq!(second.duplicate, 3);
    assert_eq!(second.ignored, 0);
    assert_eq!(scenario.inbox_rows(), 3);
    wait_for("ordered catch-up checkpoint logs", || {
        let lines = scenario.log_lines();
        let first = lines.iter().position(|line| {
            line.contains("catch-up finished")
                && log_has_field(line, "instance", "checkpoint-a")
                && log_has_field(line, "scanned", "3")
                && log_has_field(line, "new", "3")
                && log_has_field(line, "duplicate", "0")
        });
        let second = lines.iter().position(|line| {
            line.contains("catch-up finished")
                && log_has_field(line, "instance", "checkpoint-a")
                && log_has_field(line, "scanned", "3")
                && log_has_field(line, "new", "0")
                && log_has_field(line, "duplicate", "3")
        });
        matches!((first, second), (Some(before), Some(after)) if before < after)
    })
    .await;
    let lines: Vec<String> = scenario
        .log_lines()
        .into_iter()
        .filter(|line| {
            line.contains("catch-up finished") && log_has_field(line, "instance", "checkpoint-a")
        })
        .collect();
    println!("catch-up checkpoint demo:\n{}", lines.join("\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_warns_when_history_is_missing_but_live_events_were_seen() {
    let scenario =
        catchup_scenario("catchup-missing-history", "history-a", None, CLOCK_BASE_MS).await;
    scenario.evo.emit(
        "messages.upsert",
        message_event_at("history-a", "MSG-HIST-1", "live", CLOCK_BASE_SECS - 30),
    );
    wait_for("live inbox row", || scenario.inbox_rows() == 1).await;
    wait_for("live watermark", || {
        scenario.state.last_websocket_event_at("history-a") == Some((CLOCK_BASE_SECS - 30) * 1000)
    })
    .await;
    let state = scenario.state.clone();
    let channel = scenario.channel("history-a");
    let summary = run_catchup(&state, &channel, Some((CLOCK_BASE_SECS - 30) * 1000)).await;
    assert_eq!(summary.scanned, 0);
    assert!(scenario.has_log(|line| {
        line.contains("DATABASE_SAVE_DATA_NEW_MESSAGE")
            && log_has_field(line, "instance", "history-a")
            && log_has_field(line, "outcome", "history_missing")
    }));
    assert_eq!(scenario.inbox_rows(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_coalesces_triggers_and_runs_one_pass_at_a_time() {
    let scenario = catchup_scenario("catchup-serial", "serial-a", None, CLOCK_BASE_MS).await;
    scenario.evo.push_messages(
        "serial-a",
        vec![message_record_at(
            "MSG-SERIAL-1",
            "serial",
            CLOCK_BASE_SECS - 30,
        )],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let (entered, release) = scenario.evo.gate_find_messages();
    scenario
        .evo
        .emit("connection.update", state_event("serial-a", "open"));
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("first findMessages request entered the gate");
    scenario
        .evo
        .emit("connection.update", state_event("serial-a", "open"));
    scenario
        .evo
        .emit("connection.update", state_event("serial-a", "open"));
    wait_for("three open events processed", || {
        scenario
            .log_lines()
            .iter()
            .filter(|line| {
                line.contains("WhatsApp connection state updated")
                    && log_has_field(line, "instance", "serial-a")
            })
            .count()
            >= 3
    })
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        recovery_requests(&scenario).len(),
        1,
        "no second pass starts while the first is running"
    );
    release.notify_one();
    wait_for("two catch-up passes finished", || {
        scenario
            .log_lines()
            .iter()
            .filter(|line| {
                line.contains("catch-up finished") && log_has_field(line, "instance", "serial-a")
            })
            .count()
            >= 3
    })
    .await;
    assert_eq!(
        recovery_requests(&scenario).len(),
        2,
        "coalesced triggers run one extra pass"
    );
}

fn device_event(instance: &str, id: &str, text: &str) -> Value {
    let mut event = message_event(instance, id, text);
    event["data"]["key"]["fromMe"] = json!(true);
    event
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_device_message_pauses_and_logs_source() {
    let scenario = build(
        "device-ws-record",
        EvolutionInbound::Websocket,
        &[("a", "device-ws-a")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    scenario.evo.emit(
        "messages.upsert",
        device_event("device-ws-a", "MSG-WS-DEV-1", "typed on the phone"),
    );
    wait_for("device message log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "device-ws-a")
                && log_has_field(line, "source", "websocket")
                && log_has_field(line, "status", "new")
        })
    })
    .await;
    let member = scenario.member(0).clone();
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let (direction, role, origin, turn_id, author_name, text): (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
    ) = connection
        .query_row(
            "SELECT direction, role, origin, turn_id, author_name, text
               FROM messages WHERE external_id = 'MSG-WS-DEV-1'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .expect("device message row");
    assert_eq!(direction, "out");
    assert_eq!(role, "assistant");
    assert_eq!(origin, "device");
    assert_eq!(turn_id, None);
    assert_eq!(author_name, None);
    assert_eq!(text, "typed on the phone");
    let (status, version): (String, i64) = connection
        .query_row(
            "SELECT status, version FROM conversations WHERE org_id = ?1",
            [member.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("conversation state");
    assert_eq!(status, "transferred");
    assert_eq!(version, 1);
    assert_eq!(scenario.turns_count(), 0);
    assert_eq!(scenario.inbox_rows(), 0);
    assert_eq!(scenario.pending(member.org), 0);
    assert_eq!(scenario.sent_outbox(member.org), 0);
    let audits: Vec<(String, String)> = {
        let mut statement = connection
            .prepare(
                "SELECT actor_kind, action FROM audit_log WHERE org_id = ?1 ORDER BY created_at",
            )
            .expect("audit query");
        let rows = statement
            .query_map([member.org.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("audits");
        rows.map(|row| row.expect("audit")).collect()
    };
    assert_eq!(
        audits,
        vec![("system".to_owned(), "device_takeover".to_owned())]
    );

    scenario.evo.emit(
        "messages.upsert",
        device_event("device-ws-a", "MSG-WS-DEV-1", "typed on the phone"),
    );
    wait_for("duplicate device log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "device-ws-a")
                && log_has_field(line, "status", "duplicate")
        })
    })
    .await;
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
                [member.org.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .expect("counts messages"),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_binary_device_frame_pauses_and_logs_source() {
    let scenario = build(
        "device-ws-binary",
        EvolutionInbound::Websocket,
        &[("a", "device-ws-b")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let record = json!({
        "event": "messages.upsert",
        "instance": "device-ws-b",
        "data": {
            "key": {
                "id": "MSG-WS-DEV-BIN-1",
                "remoteJid": format!("{PHONE}@s.whatsapp.net"),
                "fromMe": true
            },
            "messageType": "conversation",
            "message": {
                "conversation": "typed in a binary frame",
                "messageContextInfo": {
                    "messageSecret": {"_placeholder": true, "num": 0},
                    "deviceListMetadata": {"_placeholder": true, "num": 1}
                }
            },
            "messageTimestamp": 1795177000
        }
    });
    let frame = format!("452-{}", json!(["messages.upsert", record]));
    scenario
        .evo
        .emit_binary(frame, vec![vec![1, 2, 3, 4], vec![9, 8, 7]]);
    wait_for("binary device message log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "device-ws-b")
                && log_has_field(line, "source", "websocket")
                && log_has_field(line, "status", "new")
        })
    })
    .await;
    let member = scenario.member(0).clone();
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let (direction, role, origin, text): (String, String, String, String) = connection
        .query_row(
            "SELECT direction, role, origin, text FROM messages WHERE external_id = 'MSG-WS-DEV-BIN-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("binary device message row");
    assert_eq!(direction, "out");
    assert_eq!(role, "assistant");
    assert_eq!(origin, "device");
    assert_eq!(text, "typed in a binary frame");
    let (status, version): (String, i64) = connection
        .query_row(
            "SELECT status, version FROM conversations WHERE org_id = ?1",
            [member.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("conversation state");
    assert_eq!(status, "transferred");
    assert_eq!(version, 1);
    assert_eq!(scenario.turns_count(), 0);
    assert_eq!(scenario.inbox_rows(), 0);
    assert_eq!(scenario.pending(member.org), 0);
    let audits: Vec<(String, String)> = {
        let mut statement = connection
            .prepare("SELECT actor_kind, action FROM audit_log WHERE org_id = ?1")
            .expect("audit query");
        let rows = statement
            .query_map([member.org.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("audits");
        rows.map(|row| row.expect("audit")).collect()
    };
    assert_eq!(
        audits,
        vec![("system".to_owned(), "device_takeover".to_owned())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_records_from_me_device_message_pauses_and_discards_sending_echo() {
    let scenario = catchup_scenario("catchup-device-record", "device-r", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    let (status, body) = scenario
        .webhook(
            &member,
            &message_event_at("device-r", "MSG-NORMAL-2", "hello", CLOCK_BASE_SECS - 300),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new");
    wait_for("normal inbox row", || scenario.inbox_rows() == 1).await;
    let conversation = scenario
        .store
        .conversations()
        .list(member.org, None, Page::with_limit(5))
        .expect("lists conversations")[0]
        .id
        .to_string();
    {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at, sent_at, external_message_id)
                 VALUES ('out-echo-send-2', ?1, ?2, 'turn-echo-send-2', 0, 'text',
                     '{\"text\":\"**echo reply**\"}', 'sending', 1, ?3, NULL, NULL)",
                rusqlite::params![member.org.to_string(), &conversation, CLOCK_BASE_MS],
            )
            .expect("inserts the in-progress send");
    }
    scenario.evo.push_messages(
        "device-r",
        vec![
            device_record_at("MSG-DEV-2", "answered on the phone", CLOCK_BASE_SECS - 60),
            device_record_at("MSG-ECHO-2", "*echo reply*", CLOCK_BASE_SECS - 30),
        ],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("device-r");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 2);
    assert_eq!(summary.new, 1);
    assert_eq!(summary.ignored, 1);
    assert_eq!(summary.duplicate, 0);
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let (direction, origin, turn_id, text): (String, String, Option<String>, String) = connection
        .query_row(
            "SELECT direction, origin, turn_id, text FROM messages WHERE external_id = 'MSG-DEV-2'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("device message row");
    assert_eq!(direction, "out");
    assert_eq!(origin, "device");
    assert_eq!(turn_id, None);
    assert_eq!(text, "answered on the phone");
    let echo_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-ECHO-2'",
            [],
            |row| row.get(0),
        )
        .expect("counts echo rows");
    assert_eq!(echo_count, 0, "echo of our own sending is discarded");
    let conversation_status: String = connection
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [&conversation],
            |row| row.get(0),
        )
        .expect("conversation status");
    assert_eq!(conversation_status, "transferred");
    assert_eq!(scenario.turns_count(), 0);
    assert_eq!(scenario.pending(member.org), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-NORMAL-2".to_owned()]);
    let audits: Vec<(String, String)> = {
        let mut statement = connection
            .prepare("SELECT actor_kind, action FROM audit_log WHERE org_id = ?1")
            .expect("audit query");
        let rows = statement
            .query_map([member.org.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .expect("audits");
        rows.map(|row| row.expect("audit")).collect()
    };
    assert_eq!(
        audits,
        vec![("system".to_owned(), "device_takeover".to_owned())]
    );
    wait_for("device message log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "device-r")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "new")
        })
    })
    .await;
    assert!(catchup_log_has(
        &scenario,
        "device-r",
        &[("scanned", "2"), ("new", "1"), ("ignored", "1")]
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn device_event_replays_across_sources_record_one_message_and_audit() {
    let scenario = catchup_scenario("replay-cross", "replay-a", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    let event = device_event("replay-a", "MSG-REPLAY-DEV-1", "typed once");
    let (status, body) = scenario.webhook(&member, &event).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    wait_for("webhook device log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "replay-a")
                && log_has_field(line, "source", "webhook")
                && log_has_field(line, "status", "new")
        })
    })
    .await;

    scenario.evo.emit("messages.upsert", event);
    wait_for("websocket duplicate log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "replay-a")
                && log_has_field(line, "source", "websocket")
                && log_has_field(line, "status", "duplicate")
        })
    })
    .await;

    scenario.evo.push_messages(
        "replay-a",
        vec![device_record_at(
            "MSG-REPLAY-DEV-1",
            "typed once",
            CLOCK_BASE_SECS - 30,
        )],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("replay-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 1);
    assert_eq!(summary.duplicate, 1);
    wait_for("catchup duplicate log", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("message typed on the device recorded")
                && log_has_field(line, "instance", "replay-a")
                && log_has_field(line, "source", "catchup")
                && log_has_field(line, "status", "duplicate")
        })
    })
    .await;

    let conversation = scenario
        .store
        .conversations()
        .list(member.org, None, Page::with_limit(5))
        .expect("lists conversations")[0]
        .id
        .to_string();
    {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at, sent_at, external_message_id)
                 VALUES ('out-ws-own-1', ?1, ?2, 'turn-ws-own-1', 0, 'text',
                     '{\"text\":\"own send\"}', 'sent', 1, ?3, ?3, 'EVO-WS-OWN-1')",
                rusqlite::params![member.org.to_string(), &conversation, CLOCK_BASE_MS],
            )
            .expect("inserts confirmed send");
    }
    scenario.evo.emit(
        "messages.upsert",
        device_event("replay-a", "EVO-WS-OWN-1", "own send"),
    );
    wait_for("websocket own send echo log", || {
        scenario
            .log_lines()
            .iter()
            .any(|line| line.contains("echo of our own sending discarded"))
    })
    .await;

    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens database");
    let message_count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts messages");
    assert_eq!(
        message_count, 1,
        "one message across all sources and echoes"
    );
    let audits: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1 AND action = 'device_takeover'",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts audits");
    assert_eq!(audits, 1, "one audit across all sources");
    let conversations: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM conversations WHERE org_id = ?1",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts conversations");
    assert_eq!(conversations, 1);
    let replay: (String, String) = connection
        .query_row(
            "SELECT direction, origin FROM messages WHERE org_id = ?1 AND external_id = 'MSG-REPLAY-DEV-1'",
            [member.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads replay message");
    assert_eq!(replay.0, "out");
    assert_eq!(replay.1, "device");
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p5_catchup_stale_device_message_does_not_pause() {
    let scenario = catchup_scenario("v2-p5-catchup", "p5-catch-a", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    let (status, body) = scenario
        .webhook(
            &member,
            &message_event_at(
                "p5-catch-a",
                "MSG-V2-P5C-IN",
                "question",
                CLOCK_BASE_SECS - 30,
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    let customer_id: poph_types::MessageId = body["message_id"]
        .as_str()
        .expect("customer message id")
        .parse()
        .expect("message id");
    let conversation = scenario
        .store
        .conversations()
        .list(member.org, None, Page::with_limit(5))
        .expect("conversations")[0]
        .id;
    let before = scenario
        .store
        .conversations()
        .get(member.org, conversation)
        .expect("conversation");
    let turn = scenario
        .store
        .turns()
        .start_with_messages(member.org, conversation, Some(member.agent), &[customer_id])
        .expect("turn")
        .id;
    scenario
        .store
        .messages()
        .write(
            member.org,
            poph_store::NewMessage {
                conversation_id: conversation,
                direction: Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: poph_store::Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
        )
        .expect("agent reply");
    scenario.evo.push_messages(
        "p5-catch-a",
        vec![device_record_at(
            "MSG-V2-P5C-DEV",
            "phone reply",
            CLOCK_BASE_SECS - 60,
        )],
    );
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("p5-catch-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 1);
    assert_eq!(summary.new, 1);
    let after = scenario
        .store
        .conversations()
        .get(member.org, conversation)
        .expect("conversation");
    assert_eq!(after.status, poph_store::ConversationStatus::Open);
    assert_eq!(after.version, before.version);
    let connection = rusqlite::Connection::open(scenario.store.harness_path()).expect("database");
    let (action, detail): (String, String) = connection
        .query_row(
            "SELECT action, detail_json FROM audit_log
              WHERE org_id = ?1 AND entity_id = ?2
              ORDER BY created_at DESC, rowid DESC LIMIT 1",
            rusqlite::params![member.org.to_string(), conversation.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("audit");
    assert_eq!(action, "device_message");
    let detail: Value = serde_json::from_str(&detail).expect("detail");
    assert_eq!(detail["stale"], true);
    let messages: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND external_id = 'MSG-V2-P5C-DEV'
               AND origin = 'device'",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("messages");
    assert_eq!(messages, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn v2_p4_websocket_deferral_expiry_schedules_catchup_and_keeps_genuine_photo() {
    let scenario = catchup_scenario("v2-f21", "f21-a", None, CLOCK_BASE_MS).await;
    let member = scenario.member(0).clone();
    let conversation = scenario
        .store
        .conversations()
        .create(
            member.org,
            poph_store::NewConversation {
                agent_id: member.agent,
                integration_id: Some(member.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("conversation");
    {
        let connection =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("database");
        connection
            .execute(
                "INSERT INTO outbox
                    (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                     attempts, created_at)
                 VALUES ('out-f21', ?1, ?2, 'turn-f21', 0, 'file',
                     '{\"blob_ref\":\"o/photo.png\",\"name\":\"photo.png\",\"mime\":\"image/png\",\"size_bytes\":10}',
                     'sending', 0, ?3)",
                rusqlite::params![
                    member.org.to_string(),
                    conversation.id.to_string(),
                    CLOCK_BASE_MS,
                ],
            )
            .expect("inserts sending");
    }
    let record = json!({
        "key": {
            "id": "MSG-V2-F21-DEV",
            "remoteJid": format!("{PHONE}@s.whatsapp.net"),
            "fromMe": true
        },
        "messageType": "imageMessage",
        "message": {"imageMessage": {"mimetype": "image/jpeg"}},
        "messageTimestamp": CLOCK_BASE_SECS - 30
    });
    scenario.evo.push_messages("f21-a", vec![record.clone()]);
    scenario.evo.emit(
        "messages.upsert",
        json!({
            "event": "messages.upsert",
            "instance": "f21-a",
            "data": record
        }),
    );
    wait_for("deferral expiry schedules catch-up", || {
        scenario.log_lines().iter().any(|line| {
            line.contains("device media still awaits the sending receipt; catch-up scheduled")
                && log_has_field(line, "instance", "f21-a")
        })
    })
    .await;
    let connection = rusqlite::Connection::open(scenario.store.harness_path()).expect("database");
    let before: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND external_id = 'MSG-V2-F21-DEV'",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("count before");
    assert_eq!(before, 0, "never pauses before the doubt is resolved");
    let status: String = connection
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [conversation.id.to_string()],
            |row| row.get(0),
        )
        .expect("status");
    assert_eq!(status, "open");
    connection
        .execute(
            "UPDATE outbox SET state = 'sent', sent_at = ?1, external_message_id = 'EVO-F21-OTHER'
              WHERE id = 'out-f21'",
            rusqlite::params![CLOCK_BASE_MS],
        )
        .expect("confirms the send");
    wait_for("catch-up records the genuine photo", || {
        connection
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND external_id = 'MSG-V2-F21-DEV'",
                [member.org.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
            == 1
    })
    .await;
    let (origin, text): (String, String) = connection
        .query_row(
            "SELECT origin, text FROM messages WHERE org_id = ?1 AND external_id = 'MSG-V2-F21-DEV'",
            [member.org.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("device row");
    assert_eq!(origin, "device");
    assert_eq!(text, "");
    let status: String = connection
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [conversation.id.to_string()],
            |row| row.get(0),
        )
        .expect("status");
    assert_eq!(status, "transferred");
    let audits: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE org_id = ?1 AND action = 'device_takeover'",
            [member.org.to_string()],
            |row| row.get(0),
        )
        .expect("audits");
    assert_eq!(audits, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_message_reply_is_stored_and_duplicate_does_not_duplicate_it() {
    let scenario = build(
        "ws-reply",
        EvolutionInbound::Websocket,
        &[("a", "store-rpl")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let member = scenario.member(0).clone();
    let event = reply_event_at(
        "store-rpl",
        "MSG-WS-RPL-1",
        "Quoting on websocket",
        "EXT-WS-RPL-1",
        "Quoted over the socket",
        1_795_177_000,
    );
    scenario.evo.emit("messages.upsert", event.clone());
    wait_for("websocket reply row", || {
        scenario.reply_row("MSG-WS-RPL-1").is_some()
    })
    .await;
    let row = scenario.reply_row("MSG-WS-RPL-1").expect("reply row");
    assert_eq!(row.quoted_message_id, None);
    assert_eq!(row.quoted_external_id.as_deref(), Some("EXT-WS-RPL-1"));
    assert_eq!(row.scope, "conversation");
    assert_eq!(row.author_kind, "contact");
    assert_eq!(row.kind, "text");
    assert_eq!(row.text, "Quoted over the socket");
    let (status, body) = scenario.webhook(&member, &event).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["situation"], "duplicate", "{body}");
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.reply_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn catchup_records_reply_quote() {
    let scenario = catchup_scenario("catchup-reply", "reply-a", None, CLOCK_BASE_MS).await;
    let record = reply_record_at(
        "MSG-CATCHUP-RPL-1",
        "Recovered reply",
        "EXT-CATCHUP-RPL-1",
        "Recovered quoted text",
        CLOCK_BASE_SECS - 30,
    );
    scenario.evo.push_messages("reply-a", vec![record]);
    scenario
        .evo
        .with(|data| data.find_messages_requests.clear());
    let state = scenario.state.clone();
    let channel = scenario.channel("reply-a");
    let summary = run_catchup(&state, &channel, None).await;
    assert_eq!(summary.scanned, 1);
    assert_eq!(summary.new, 1);
    let row = scenario
        .reply_row("MSG-CATCHUP-RPL-1")
        .expect("catch-up reply row");
    assert_eq!(row.quoted_message_id, None);
    assert_eq!(row.quoted_external_id.as_deref(), Some("EXT-CATCHUP-RPL-1"));
    assert_eq!(row.scope, "conversation");
    assert_eq!(row.author_kind, "contact");
    assert_eq!(row.kind, "text");
    assert_eq!(row.text, "Recovered quoted text");
    assert_eq!(scenario.reply_count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_reply_before_original_links_late() {
    let scenario = build(
        "ws-late",
        EvolutionInbound::Websocket,
        &[("a", "store-late")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let early = reply_event_at(
        "store-late",
        "MSG-WS-EARLY-1",
        "Early websocket reply",
        "EXT-WS-ORIG-1",
        "Early snippet",
        1_795_176_970,
    );
    scenario.evo.emit("messages.upsert", early);
    wait_for("early websocket reply", || {
        scenario.reply_row("MSG-WS-EARLY-1").is_some()
    })
    .await;
    let pending = scenario.reply_row("MSG-WS-EARLY-1").expect("pending row");
    assert_eq!(pending.quoted_message_id, None);
    assert_eq!(pending.scope, "conversation");
    assert_eq!(pending.text, "Early snippet");
    scenario.evo.emit(
        "messages.upsert",
        message_event("store-late", "EXT-WS-ORIG-1", "Original arrives"),
    );
    wait_for("late link over websocket", || {
        scenario
            .reply_row("MSG-WS-EARLY-1")
            .and_then(|row| row.quoted_message_id)
            .is_some()
    })
    .await;
    let original_id = scenario
        .message_id_by_external("EXT-WS-ORIG-1")
        .expect("original message id");
    let linked = scenario.reply_row("MSG-WS-EARLY-1").expect("linked row");
    assert_eq!(
        linked.quoted_message_id.as_deref(),
        Some(original_id.as_str())
    );
    assert_eq!(linked.text, "Original arrives");
    let connection = rusqlite::Connection::open(scenario.store.harness_path()).expect("database");
    let events: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM org_events WHERE kind = 'message.updated'",
            [],
            |row| row.get(0),
        )
        .expect("counts updated events");
    assert_eq!(events, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_device_message_with_reply_stores_citation() {
    let scenario = build(
        "ws-device-reply",
        EvolutionInbound::Websocket,
        &[("a", "store-dev-rpl")],
        None,
        ClusterFixture::None,
        None,
    )
    .await;
    scenario.wait_connected(1).await;
    let record = device_reply_record_at(
        "MSG-WS-DEV-RPL-1",
        "Answered from the phone",
        "EXT-WS-DEV-QUOTED-1",
        "Quoted customer message",
        1_795_177_000,
    );
    scenario.evo.emit(
        "messages.upsert",
        json!({
            "event": "messages.upsert",
            "instance": "store-dev-rpl",
            "data": record
        }),
    );
    wait_for("device reply row", || {
        scenario.reply_row("MSG-WS-DEV-RPL-1").is_some()
    })
    .await;
    let row = scenario
        .reply_row("MSG-WS-DEV-RPL-1")
        .expect("device reply row");
    assert_eq!(row.quoted_message_id, None);
    assert_eq!(
        row.quoted_external_id.as_deref(),
        Some("EXT-WS-DEV-QUOTED-1")
    );
    assert_eq!(row.scope, "conversation");
    assert_eq!(row.author_kind, "contact");
    assert_eq!(row.kind, "text");
    assert_eq!(row.text, "Quoted customer message");
    let connection = rusqlite::Connection::open(scenario.store.harness_path()).expect("database");
    let (direction, origin): (String, String) = connection
        .query_row(
            "SELECT direction, origin FROM messages WHERE external_id = 'MSG-WS-DEV-RPL-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("device message row");
    assert_eq!(direction, "out");
    assert_eq!(origin, "device");
    assert_eq!(scenario.reply_count(), 1);
}
