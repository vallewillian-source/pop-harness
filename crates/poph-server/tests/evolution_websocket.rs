use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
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
use tracing_subscriber::fmt::MakeWriter;

const TOKEN_GLOBAL: &str = "pophg_ews05-global-token";
const PHONE: &str = "5511999990000";
const OWNER_PHONE: &str = "5511888880000";
const QUESTION: &str = "what is the delivery deadline of order four four seven one";
const REPLY: &str = "the deadline is five business days after the confirmation";
const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
const OPEN_PACKET: &str =
    r#"0{"sid":"fake","pingInterval":25000,"pingTimeout":20000,"maxPayload":1000000}"#;
const CONNECTED_PACKET: &str = r#"40{"sid":"fake"}"#;

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    LOGS.get_or_init(|| {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let _ = tracing_subscriber::fmt()
            .with_writer(Capture(Arc::clone(&buffer)))
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .try_init();
        buffer
    })
    .clone()
}

#[derive(Clone, Debug)]
struct Handshake {
    path: String,
    query: String,
    apikey: Option<String>,
}

enum SocketCommand {
    Emit { name: String, payload: Value },
    Ping,
    Drop,
}

struct DownloadGate {
    message_id: String,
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
    fake.with(|data| data.fetch_instances.push(name.clone()));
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

    let store = Arc::new(Store::open(&config).expect("opens the database"));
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

fn message_event(instance: &str, id: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "data": {
            "key": {"id": id, "remoteJid": format!("{PHONE}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
}

fn image_event(instance: &str, id: &str, caption: &str) -> Value {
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
            "messageTimestamp": 1795177000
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
    let startup_calls = scenario.evo.read(|data| data.webhook_calls.clone());
    assert_eq!(
        startup_calls.len(),
        1,
        "only the owned instance is reconciled: {startup_calls:?}"
    );
    assert_eq!(startup_calls[0].0, "cluster-owned");
    assert_eq!(
        startup_calls[0].1,
        json!({"webhook": {"enabled": false, "url": "", "events": []}})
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
    assert_eq!(summary.disabled, 1);
    assert_eq!(summary.failed, 0);
    let calls = scenario.evo.read(|data| data.webhook_calls.clone());
    assert_eq!(calls.len(), 1, "only owned webhook disabled: {calls:?}");
    assert_eq!(calls[0].0, "cluster-owned");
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
async fn startup_disables_webhooks_in_websocket_mode() {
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
    let calls = scenario.evo.read(|data| data.webhook_calls.clone());
    let mut names: Vec<String> = calls.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["startup-a".to_owned(), "startup-b".to_owned()]);
    for (_, body) in &calls {
        assert_eq!(
            body,
            &json!({"webhook": {"enabled": false, "url": "", "events": []}})
        );
    }
    scenario.wait_connected(1).await;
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
                "events": ["MESSAGES_UPSERT", "CONNECTION_UPDATE", "QRCODE_UPDATED"]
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

    let disables: Vec<(String, Value)> = scenario
        .evo
        .read(|data| data.webhook_calls.clone())
        .into_iter()
        .filter(|(name, _)| name == &derived)
        .collect();
    assert_eq!(disables.len(), 1, "webhook disabled for the new instance");
    assert_eq!(
        disables[0].1,
        json!({"webhook": {"enabled": false, "url": "", "events": []}})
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
    scenario.evo.emit(
        "messages.upsert",
        image_event("store-a", "MSG-SLOW-IMG", "slow"),
    );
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
    assert_eq!(
        scenario.pending(first.org),
        0,
        "first instance still blocked"
    );
    assert_eq!(scenario.inbox_rows(), 1);

    release.notify_one();
    wait_for("first instance inbox row after release", || {
        scenario.pending(first.org) == 1
    })
    .await;
    assert_eq!(scenario.inbox_rows(), 2);
    assert_eq!(
        scenario.external_ids(),
        vec!["MSG-FAST-1".to_owned(), "MSG-SLOW-IMG".to_owned()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_route_already_open_in_websocket_mode_disables_webhook_and_refreshes_index() {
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
    let disables: Vec<(String, Value)> = scenario
        .evo
        .read(|data| data.webhook_calls.clone())
        .into_iter()
        .filter(|(name, _)| name == &derived)
        .collect();
    assert_eq!(disables.len(), 1, "webhook disabled for the open instance");
    assert_eq!(
        disables[0].1,
        json!({"webhook": {"enabled": false, "url": "", "events": []}})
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
async fn renamed_integration_discards_queued_stale_job_after_gate() {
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
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    scenario.evo.emit(
        "messages.upsert",
        message_event("gate-x", "MSG-GATE-QUEUED", "queued behind gate"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("gate-b", "MSG-GATE-B", "marker"),
    );
    wait_for("marker instance row", || scenario.inbox_rows() == 1).await;
    assert_eq!(scenario.pending(org_b), 1);

    rename_integration_via_api(&scenario, org_a, agent_a, integration_a, "gate-x", "gate-y").await;
    scenario.state.refresh_evolution_socket().await;
    assert!(
        dropped_log(&scenario, "gate-x", "stale_route"),
        "old worker route must be retired with a reason"
    );
    release.notify_one();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-GATE-B".to_owned()]);
    assert_eq!(scenario.pending(org_a), 0);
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
async fn saturated_queue_does_not_block_other_instances_or_heartbeat() {
    let mut scenario = build(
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
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    for index in 0..260 {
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
    wait_for("other instance row during saturation", || {
        scenario.pending(second.org) == 1
    })
    .await;
    wait_for("heartbeat pong during saturation", || {
        scenario
            .evo
            .client_frames()
            .iter()
            .any(|frame| frame == "3")
    })
    .await;
    wait_for("overflow warning log", || {
        scenario
            .has_log(|line| line.contains("queue_full") && log_has_field(line, "instance", "sat-a"))
    })
    .await;
    assert_eq!(scenario.pending(first.org), 0);
    assert_eq!(scenario.inbox_rows(), 1);
    scenario.shutdown().await;
    release.notify_one();
    assert!(!scenario.state.evolution_socket_active());
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-SAT-B".to_owned()]);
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
async fn graceful_shutdown_cancels_gated_worker_and_queued_job() {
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
    tokio::time::timeout(Duration::from_secs(5), entered.notified())
        .await
        .expect("download started");
    scenario.evo.emit(
        "messages.upsert",
        message_event("shut-a", "MSG-SHUT-QUEUED", "queued behind gate"),
    );
    scenario.evo.emit(
        "messages.upsert",
        message_event("shut-b", "MSG-SHUT-B", "marker"),
    );
    wait_for("marker row before shutdown", || {
        scenario.pending(second.org) == 1
    })
    .await;
    scenario.shutdown().await;
    assert!(!scenario.state.evolution_socket_active());
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.external_ids(), vec!["MSG-SHUT-B".to_owned()]);
    assert_eq!(scenario.pending(first.org), 0);
    assert_eq!(scenario.turns_count(), 0);
    release.notify_one();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(scenario.inbox_rows(), 1);
    assert_eq!(scenario.pending(first.org), 0);
    assert_eq!(scenario.turns_count(), 0);
}
