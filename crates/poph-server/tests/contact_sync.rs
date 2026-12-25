use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::Router;
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use futures::{SinkExt, StreamExt};
use poph_evolution::{ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_server::ServerState;
use poph_server::contact_sync::CONTACT_EVENT_BODY_CAP;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::backup::{ImportTarget, OrgSnapshot};
use poph_store::{
    AddressBookName, ContactAccess, ContactListFilter, ContactObservation, IntegrationOwner,
    NewAgent, NewOrg, ObservationSource, Store,
};
use poph_types::config::{EvolutionConfig, EvolutionInbound};
use poph_types::{AgentId, HarnessConfig, IntegrationId, OrgId, Secret};
use reqwest::Client;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;

const WEBHOOK_SECRET: &str = "contact-sync-webhook-secret";
const EVOLUTION_KEY: &str = "contact-sync-evolution-key";
const INSTANCE: &str = "loja";
const OWNER_ACTOR: &str = "user:alice";

static COUNTER: AtomicUsize = AtomicUsize::new(0);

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

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inbound {
    Webhook,
    Websocket,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Seed {
    Auto,
    Synced,
    Paused,
}

enum SocketCommand {
    Emit { name: String, payload: Value },
}

struct FakeData {
    key: String,
    contacts: Vec<Value>,
    find_calls: usize,
    find_requests: Vec<Value>,
    calls: Vec<String>,
    fail_find: bool,
    gate: Option<(Arc<Notify>, Arc<Notify>)>,
    webhook_calls: Vec<(String, Value)>,
    connection_state: String,
    owner_jid: Option<String>,
    sockets: Vec<mpsc::UnboundedSender<SocketCommand>>,
    handshaked: usize,
}

#[derive(Clone)]
struct FakeEvolution {
    inner: Arc<Mutex<FakeData>>,
}

impl FakeEvolution {
    fn new(key: &str) -> Self {
        Self {
            inner: Arc::new(Mutex::new(FakeData {
                key: key.to_owned(),
                contacts: Vec::new(),
                find_calls: 0,
                find_requests: Vec::new(),
                calls: Vec::new(),
                fail_find: false,
                gate: None,
                webhook_calls: Vec::new(),
                connection_state: "close".to_owned(),
                owner_jid: None,
                sockets: Vec::new(),
                handshaked: 0,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeData> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn with<T>(&self, f: impl FnOnce(&mut FakeData) -> T) -> T {
        f(&mut self.lock())
    }

    fn read<T>(&self, f: impl FnOnce(&FakeData) -> T) -> T {
        f(&self.lock())
    }

    fn set_contacts(&self, contacts: Vec<Value>) {
        self.with(|data| data.contacts = contacts);
    }

    fn set_fail_find(&self, fail: bool) {
        self.with(|data| data.fail_find = fail);
    }

    fn set_owner_jid(&self, owner: Option<&str>) {
        self.with(|data| data.owner_jid = owner.map(str::to_owned));
    }

    fn gate_find(&self) -> (Arc<Notify>, Arc<Notify>) {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        self.with(|data| {
            data.gate = Some((Arc::clone(&entered), Arc::clone(&release)));
        });
        (entered, release)
    }

    fn find_calls(&self) -> usize {
        self.read(|data| data.find_calls)
    }

    fn paths(&self) -> Vec<String> {
        self.read(|data| data.calls.clone())
    }

    fn clear_calls(&self) {
        self.with(|data| {
            data.calls.clear();
            data.find_calls = 0;
            data.find_requests.clear();
            data.webhook_calls.clear();
        });
    }

    fn webhook_calls(&self) -> Vec<(String, Value)> {
        self.read(|data| data.webhook_calls.clone())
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
            .expect("socket command");
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        headers
            .get("apikey")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| self.read(|data| data.key == value))
    }
}

async fn find_contacts(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    let gate = fake.with(|data| {
        data.calls
            .push(format!("POST /chat/findContacts/{instance}"));
        data.find_calls += 1;
        data.find_requests.push(body);
        data.gate.clone()
    });
    if let Some((entered, release)) = gate {
        entered.notify_one();
        release.notified().await;
    }
    if fake.read(|data| data.fail_find) {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"status": 500, "message": "fake failure"})),
        ));
    }
    let contacts = fake.read(|data| data.contacts.clone());
    Ok(Json(Value::Array(contacts)))
}

async fn connection_state(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    let state = fake.with(|data| {
        data.calls
            .push(format!("GET /instance/connectionState/{instance}"));
        data.connection_state.clone()
    });
    Ok(Json(
        json!({"instance": {"instanceName": instance, "state": state}}),
    ))
}

async fn fetch_instances(
    State(fake): State<FakeEvolution>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    let owner = fake.with(|data| {
        data.calls.push(format!("GET {}", uri.path()));
        data.owner_jid.clone()
    });
    Ok(Json(json!([{
        "instance": {
            "instanceName": INSTANCE,
            "status": "open",
            "ownerJid": owner,
        }
    }])))
}

async fn webhook_set(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    fake.with(|data| {
        data.calls.push(format!("POST /webhook/set/{instance}"));
        data.webhook_calls.push((instance, body));
    });
    Ok(Json(json!({"ok": true})))
}

async fn unexpected(
    State(fake): State<FakeEvolution>,
    method: Method,
    uri: Uri,
) -> (StatusCode, Json<Value>) {
    fake.with(|data| {
        data.calls.push(format!("{method} {}", uri.path()));
    });
    (
        StatusCode::NOT_FOUND,
        Json(json!({"message": "unexpected call"})),
    )
}

async fn socket_upgrade(
    ws: WebSocketUpgrade,
    State(fake): State<FakeEvolution>,
) -> impl IntoResponse {
    let (commands_tx, commands_rx) = mpsc::unbounded_channel();
    fake.with(|data| data.sockets.push(commands_tx));
    ws.on_upgrade(move |socket| run_socket(socket, commands_rx, fake))
}

async fn run_socket(
    socket: WebSocket,
    mut commands: mpsc::UnboundedReceiver<SocketCommand>,
    fake: FakeEvolution,
) {
    let (mut sink, mut stream) = socket.split();
    let open = r#"0{"sid":"fake","pingInterval":25000,"pingTimeout":20000,"maxPayload":100000000}"#;
    if sink.send(WsMessage::Text(open.into())).await.is_err() {
        return;
    }
    let mut connected = false;
    loop {
        tokio::select! {
            message = stream.next() => match message {
                Some(Ok(WsMessage::Text(text))) => {
                    let text = text.to_string();
                    if !connected && text == "40" {
                        connected = true;
                        fake.with(|data| data.handshaked += 1);
                        if sink
                            .send(WsMessage::Text(r#"40{"sid":"fake"}"#.into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    } else if text == "2"
                        && sink.send(WsMessage::Text("3".into())).await.is_err()
                    {
                        break;
                    }
                }
                Some(Ok(WsMessage::Binary(_)))
                | Some(Ok(WsMessage::Ping(_)))
                | Some(Ok(WsMessage::Pong(_))) => {}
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
                None => break,
            },
        }
    }
}

async fn start_fake_evolution() -> (String, FakeEvolution) {
    let fake = FakeEvolution::new(EVOLUTION_KEY);
    let router = Router::new()
        .route("/chat/findContacts/{instance}", post(find_contacts))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .route("/instance/fetchInstances", get(fetch_instances))
        .route("/webhook/set/{instance}", post(webhook_set))
        .route("/socket.io/", get(socket_upgrade))
        .fallback(unexpected)
        .with_state(fake.clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake Evolution");
    let address = listener.local_addr().expect("fake Evolution address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake)
}

struct Harness {
    folder: PathBuf,
    config: HarnessConfig,
    fake_url: String,
    fake: FakeEvolution,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    inbound: Inbound,
}

impl Harness {
    async fn empty(label: &str, inbound: Inbound) -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let sequence = COUNTER.fetch_add(1, Ordering::SeqCst);
        let folder = std::env::temp_dir().join(format!(
            "poph-contact-sync-{label}-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let (fake_url, fake) = start_fake_evolution().await;
        let mode = match inbound {
            Inbound::Webhook => EvolutionInbound::Webhook,
            Inbound::Websocket => EvolutionInbound::Websocket,
        };
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.server.port = 7480;
        config.avatars.enabled = false;
        config.evolution = Some(EvolutionConfig {
            url_base: fake_url.clone(),
            webhook_base_url: None,
            inbound: mode,
            instances: Vec::new(),
            ..Default::default()
        });
        config.validate().expect("valid configuration");
        Self {
            folder,
            config,
            fake_url,
            fake,
            org: OrgId::generate(),
            agent: AgentId::generate(),
            integration: IntegrationId::generate(),
            inbound,
        }
    }

    async fn new(label: &str, inbound: Inbound) -> Self {
        let mut harness = Self::empty(label, inbound).await;
        harness.init_channel();
        let store = harness.open_store();
        store
            .set_integration_connection_state(harness.org, harness.integration, "disconnected")
            .expect("marks channel disconnected");
        drop(store);
        harness
    }

    async fn personal(label: &str, inbound: Inbound, owner: &str) -> Self {
        let mut harness = Self::empty(label, inbound).await;
        let store = harness.open_store();
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Fictional Personal Org".to_owned(),
                slug: "fictional-personal-org".to_owned(),
                config_json: String::new(),
            })
            .expect("creates org")
            .id;
        let channel = store
            .create_org_integration(
                org,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": INSTANCE}),
                None,
            )
            .expect("creates personal channel");
        harness.org = org;
        harness.agent = channel.agent_id;
        harness.integration = channel.id.parse().expect("integration id");
        drop(store);
        harness
    }

    fn init_channel(&mut self) {
        let store = Store::open(&self.config).expect("opens the seeding store");
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Fictional Contacts Org".to_owned(),
                slug: "fictional-contacts-org".to_owned(),
                config_json: String::new(),
            })
            .expect("creates org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Fictional Attendant".to_owned(),
                    slug: "fictional-attendant".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates agent")
            .id;
        let integration: IntegrationId = store
            .create_integration_with_config(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": INSTANCE}),
                None,
            )
            .expect("creates integration")
            .id
            .parse()
            .expect("integration id");
        self.org = org;
        self.agent = agent;
        self.integration = integration;
    }

    fn open_store(&self) -> Store {
        Store::open(&self.config).expect("opens the database")
    }

    async fn start(self, seed: Seed) -> Running {
        let store = Arc::new(self.open_store());
        match seed {
            Seed::Auto => {}
            Seed::Synced => {
                let now = store.now();
                let reservation = store
                    .contacts()
                    .reserve_sync(self.org, self.integration, now, 60_000)
                    .expect("reserves sync")
                    .expect("sync reservation");
                store
                    .contacts()
                    .finish_sync(
                        self.org,
                        self.integration,
                        &reservation,
                        poph_store::SyncCompletion {
                            ok: true,
                            total: 0,
                            hidden: 0,
                            error_code: None,
                        },
                        now,
                    )
                    .expect("marks synced");
            }
            Seed::Paused => {
                store
                    .contacts()
                    .set_paused(self.org, self.integration, true, store.now())
                    .expect("pauses channel");
            }
        }
        let evolution_client = EvolutionClient::new(
            ConfigEvolution::new(
                self.fake_url.clone(),
                INSTANCE,
                Secret::new(EVOLUTION_KEY.to_owned()),
            )
            .expect("fake Evolution configuration")
            .with_retries(0)
            .with_retry_delay(Duration::ZERO),
        )
        .expect("fake Evolution client");
        let runtime =
            EvolutionRuntime::new(self.fake_url.clone(), Secret::new(EVOLUTION_KEY.to_owned()))
                .expect("Evolution runtime");
        let channel = EvolutionChannel {
            org: self.org,
            instance: INSTANCE.to_owned(),
            integration: self.integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client: Some(evolution_client),
            attachment_limit: poph_evolution::ATTACHMENT_CAP,
        };
        let state = ServerState::new(Arc::clone(&store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(vec![channel])
            .with_evolution_runtime(runtime);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind server");
        let address = listener.local_addr().expect("server address");
        let (disable, signal) = oneshot::channel();
        let (finished_tx, finished) = oneshot::channel();
        let serving_state = state.clone();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, serving_state, async {
                let _ = signal.await;
            })
            .await;
            let _ = finished_tx.send(());
        });
        let base = format!("http://{address}");
        let client = Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("HTTP client");
        for _ in 0..500 {
            if let Ok(response) = client.get(format!("{base}/healthz")).send().await
                && response.status().is_success()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        for _ in 0..500 {
            if state.inbound_reconciled() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        if self.inbound == Inbound::Websocket {
            let connected = wait_until(|| self.fake.read(|data| data.handshaked > 0), 5_000).await;
            assert!(connected, "websocket did not connect");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Running {
            harness: self,
            base,
            client,
            store,
            state,
            disable: Some(disable),
            finished: Some(finished),
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Running {
    harness: Harness,
    base: String,
    client: Client,
    store: Arc<Store>,
    state: ServerState,
    disable: Option<oneshot::Sender<()>>,
    finished: Option<oneshot::Receiver<()>>,
}

impl Running {
    async fn stop(mut self) -> Harness {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(finished) = self.finished.take() {
            let _ = finished.await;
        }
        let Running {
            harness,
            store,
            state,
            ..
        } = self;
        drop(state);
        drop(store);
        harness
    }

    fn org(&self) -> OrgId {
        self.harness.org
    }

    fn integration(&self) -> IntegrationId {
        self.harness.integration
    }

    fn webhook_url(&self) -> String {
        format!(
            "{}/webhook/evolution/{}/{}",
            self.base,
            self.org(),
            INSTANCE
        )
    }

    async fn send_raw_webhook(&self, secret: Option<&str>, body: Value) -> Response {
        let mut request = self.client.post(self.webhook_url());
        if let Some(secret) = secret {
            request = request.header(SECRET_HEADER, secret);
        }
        let response = match request.json(&body).send().await {
            Ok(response) => response,
            Err(error) => panic!("webhook request failed: {error}"),
        };
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let parsed = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response {
            status,
            body: parsed,
            raw,
        }
    }

    async fn webhook(&self, body: Value) -> Response {
        self.send_raw_webhook(Some(WEBHOOK_SECRET), body).await
    }

    async fn message_webhook(&self, id: &str, text: &str) -> Response {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|value| value.as_millis() as i64)
            .unwrap_or(1_700_000_000_000);
        self.webhook(json!({
            "event": "messages.upsert",
            "instance": INSTANCE,
            "data": {
                "key": {
                    "id": id,
                    "remoteJid": "5511999990000@s.whatsapp.net",
                    "fromMe": false,
                },
                "message": {"conversation": text},
                "messageTimestamp": now,
                "pushName": "Fictional Sender",
            }
        }))
        .await
    }

    async fn state_webhook(&self, state: &str) -> Response {
        self.webhook(json!({
            "event": "connection.update",
            "instance": INSTANCE,
            "data": {"state": state},
        }))
        .await
    }

    fn find_calls(&self) -> usize {
        self.harness.fake.find_calls()
    }

    fn paths(&self) -> Vec<String> {
        self.harness.fake.paths()
    }

    fn clear_calls(&self) {
        self.harness.fake.clear_calls();
    }

    fn sync_state(&self) -> poph_store::ContactSyncState {
        self.store
            .contacts()
            .sync_state(self.org(), self.integration())
            .expect("sync state")
    }

    fn channel_list(&self, query: Option<&str>) -> poph_store::ContactList {
        self.store
            .contacts()
            .list(
                self.org(),
                &ContactAccess::wide("fictional-owner"),
                &ContactListFilter {
                    integration_id: Some(self.integration()),
                    query: query.map(str::to_owned),
                    offset: 0,
                    limit: 200,
                },
            )
            .expect("channel list")
    }

    fn contact_total(&self) -> u64 {
        self.channel_list(None).total
    }

    fn request_sync(&self) {
        let now = self.store.now();
        self.store
            .contacts()
            .request_sync(self.org(), self.integration(), now)
            .expect("requests sync");
        self.state.wake_contact_sync();
    }

    fn raw_count(&self, sql: &str) -> i64 {
        let conn = Connection::open(self.store.harness_path()).expect("opens raw database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("busy timeout");
        conn.query_row(sql, [], |row| row.get(0))
            .expect("raw count")
    }

    fn channel_row(&self, external_key: &str) -> Option<ChannelRow> {
        let conn = Connection::open(self.store.harness_path()).expect("opens raw database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("busy timeout");
        conn.query_row(
            "SELECT external_key, phone, alias, address_book_name, display_name, profile_name,
                    line_phone, details_json
               FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![
                self.org().to_string(),
                self.integration().to_string(),
                external_key
            ],
            |row| {
                Ok(ChannelRow {
                    external_key: row.get(0)?,
                    phone: row.get(1)?,
                    alias: row.get(2)?,
                    address_book_name: row.get(3)?,
                    display_name: row.get(4)?,
                    profile_name: row.get(5)?,
                    line_phone: row.get(6)?,
                    details_json: row.get(7)?,
                })
            },
        )
        .ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChannelRow {
    external_key: String,
    phone: Option<String>,
    alias: Option<String>,
    address_book_name: Option<String>,
    display_name: String,
    profile_name: Option<String>,
    line_phone: Option<String>,
    details_json: String,
}

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

async fn wait_until<F: FnMut() -> bool>(mut condition: F, timeout_ms: u64) -> bool {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn phone_for(index: usize) -> String {
    format!("5511900{index:05}")
}

fn snapshot_contacts(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| {
            let phone = phone_for(index);
            json!({
                "remoteJid": format!("{phone}@s.whatsapp.net"),
                "pushName": format!("Fictional Profile {index:05}"),
            })
        })
        .collect()
}

fn upsert_contacts(pairs: &[(String, String)]) -> Value {
    let data: Vec<Value> = pairs
        .iter()
        .map(|(phone, name)| {
            json!({
                "id": format!("{phone}@s.whatsapp.net"),
                "name": name,
            })
        })
        .collect();
    json!({
        "event": "contacts.upsert",
        "instance": INSTANCE,
        "data": data,
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_and_websocket_contacts_events_produce_the_same_contact() {
    let pairs = vec![
        ("5511990000001".to_owned(), "Fictional Alice".to_owned()),
        ("5511990000002".to_owned(), "Fictional Bruno".to_owned()),
    ];
    let payload = upsert_contacts(&pairs);

    let webhook = Harness::new("contacts-event-webhook", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let response = webhook.webhook(payload.clone()).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["effect"], json!("contacts"));
    let webhook_row = webhook
        .channel_row("5511990000001")
        .expect("webhook contact stored");

    let socket = Harness::new("contacts-event-socket", Inbound::Websocket)
        .await
        .start(Seed::Synced)
        .await;
    socket.harness.fake.emit("contacts.upsert", payload);
    let stored = wait_until(
        || {
            socket
                .channel_row("5511990000001")
                .is_some_and(|row| row.address_book_name.as_deref() == Some("Fictional Alice"))
        },
        5_000,
    )
    .await;
    assert!(stored, "websocket contact was not stored");
    let socket_row = socket.channel_row("5511990000001").expect("socket contact");
    assert_eq!(webhook_row, socket_row);
    assert_eq!(socket_row.display_name, "Fictional Alice");
    assert_eq!(socket_row.phone.as_deref(), Some("5511990000001"));
    assert_eq!(
        socket
            .channel_row("5511990000002")
            .map(|row| row.display_name),
        Some("Fictional Bruno".to_owned())
    );
    webhook.stop().await;
    socket.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_secret_with_large_body_is_refused_without_reading_it() {
    let running = Harness::new("wrong-secret-body", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let address = running
        .base
        .strip_prefix("http://")
        .expect("http base")
        .to_owned();
    let mut stream = TcpStream::connect(&address)
        .await
        .expect("connects to the server");
    let request = format!(
        "POST /webhook/evolution/{}/{} HTTP/1.1\r\nHost: {}\r\nX-Evolution-Webhook-Secret: wrong\r\nContent-Type: application/json\r\nContent-Length: 50000000\r\nConnection: close\r\n\r\n",
        running.org(),
        INSTANCE,
        address
    );
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    stream
        .write_all(request.as_bytes())
        .await
        .expect("writes headers without body");
    let mut buffer = vec![0u8; 512];
    let read = timeout(Duration::from_secs(3), stream.read(&mut buffer)).await;
    let read = read
        .expect("server answered without reading the body")
        .expect("response bytes");
    let text = String::from_utf8_lossy(&buffer[..read]);
    assert!(text.starts_with("HTTP/1.1 401"), "{text}");
    assert_eq!(running.find_calls(), 0);
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_body_limit_is_eight_megabytes() {
    let running = Harness::new("body-limit", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let accepted_body = json!({
        "event": "send.message",
        "instance": INSTANCE,
        "data": "x".repeat(2 * 1024 * 1024),
    });
    let accepted = running.webhook(accepted_body).await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.raw);

    let oversized_body = json!({
        "event": "send.message",
        "instance": INSTANCE,
        "data": "x".repeat(CONTACT_EVENT_BODY_CAP),
    });
    let refused = running.webhook(oversized_body).await;
    assert_eq!(
        refused.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        refused.raw
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn paused_channel_does_not_sync_until_manual_request() {
    let running = Harness::new("paused", Inbound::Webhook)
        .await
        .start(Seed::Paused)
        .await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(running.find_calls(), 0, "paused channel must not sync");
    let state = running.sync_state();
    assert!(state.paused, "{state:?}");
    let now = running.store.now();
    running
        .store
        .contacts()
        .request_sync(running.org(), running.integration(), now)
        .expect("requests sync");
    running.state.wake_contact_sync();
    let finished = wait_until(
        || {
            let state = running.sync_state();
            state.state == "ok" && !state.paused
        },
        5_000,
    )
    .await;
    assert!(finished, "manual request did not run");
    assert_eq!(running.find_calls(), 1);
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_makes_no_evolution_call_beyond_the_search() {
    let harness = Harness::new("only-search", Inbound::Webhook).await;
    harness.fake.set_contacts(snapshot_contacts(3));
    let running = harness.start(Seed::Synced).await;
    running.clear_calls();
    let now = running.store.now();
    running
        .store
        .contacts()
        .request_sync(running.org(), running.integration(), now)
        .expect("requests sync");
    running.state.wake_contact_sync();
    let finished = wait_until(
        || !running.paths().is_empty() && running.sync_state().state == "ok",
        5_000,
    )
    .await;
    assert!(finished, "sync did not finish");
    assert_eq!(
        running.paths(),
        vec!["POST /chat/findContacts/loja".to_owned()]
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_load_of_ten_thousand_contacts_keeps_message_latency_under_one_second() {
    let harness = Harness::new("load", Inbound::Webhook).await;
    harness.fake.set_contacts(snapshot_contacts(10_000));
    let running = harness.start(Seed::Auto).await;
    let started_load = wait_until(
        || {
            let count = running.raw_count("SELECT COUNT(*) FROM channel_contacts");
            count > 0 && count < 10_000
        },
        5_000,
    )
    .await;
    assert!(started_load, "sync did not show partial progress");
    let mut worst = Duration::ZERO;
    for index in 0..3 {
        let started = Instant::now();
        let response = running
            .message_webhook(&format!("MSG-LOAD-{index}"), "hello during contact load")
            .await;
        let elapsed = started.elapsed();
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
        worst = worst.max(elapsed);
    }
    assert!(
        worst <= Duration::from_secs(1),
        "message delayed {worst:?} during contact load"
    );
    let finished = wait_until(
        || {
            running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 10_001
        },
        20_000,
    )
    .await;
    assert!(
        finished,
        "sync did not finish: {:?} count={}",
        running.sync_state(),
        running.raw_count("SELECT COUNT(*) FROM channel_contacts")
    );
    assert_eq!(running.sync_state().total, 10_000);
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        10_001
    );
    assert!(running.channel_row("5511999990000").is_some());
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_in_the_middle_of_a_sync_resumes_and_finishes() {
    let harness = Harness::new("restart", Inbound::Webhook).await;
    harness.fake.set_contacts(snapshot_contacts(10_000));
    let running = harness.start(Seed::Auto).await;
    let partial = wait_until(
        || {
            let count = running.raw_count("SELECT COUNT(*) FROM channel_contacts");
            count > 0 && count < 10_000
        },
        5_000,
    )
    .await;
    assert!(partial, "sync never showed partial progress");
    let harness = running.stop().await;
    let partial_after_stop = {
        let store = harness.open_store();
        let state = store
            .contacts()
            .sync_state(harness.org, harness.integration)
            .expect("sync state");
        let count: i64 = Connection::open(store.harness_path())
            .expect("opens raw database")
            .query_row("SELECT COUNT(*) FROM channel_contacts", [], |row| {
                row.get(0)
            })
            .expect("counts");
        assert_eq!(state.state, "error", "{state:?}");
        assert!(
            state.lease_until.is_none(),
            "the stopped sync released its reservation"
        );
        count
    };
    assert!(partial_after_stop > 0 && partial_after_stop < 10_000);
    let running = harness.start(Seed::Auto).await;
    let finished = wait_until(
        || {
            running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 10_000
        },
        20_000,
    )
    .await;
    assert!(
        finished,
        "restarted sync did not finish: {:?}",
        running.sync_state()
    );
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        10_000
    );
    running.stop().await;
}

fn seed_saved_contact(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    key: &str,
    saved: &str,
    line_phone: Option<&str>,
) {
    let observed = ContactObservation {
        external_key: key.to_owned(),
        phone: Some(key.to_owned()),
        alias: None,
        address_book_name: AddressBookName::Set(saved.to_owned()),
        business_name: None,
        profile_name: Some("Old Fictional Profile".to_owned()),
        details: None,
        source: ObservationSource::AddressBookEvent,
        line_phone: line_phone.map(str::to_owned),
        observed_at: store.now(),
    };
    store
        .contacts()
        .apply_observations(org, integration, &[observed])
        .expect("applies saved contact");
}

async fn restored_saved_name(
    label: &str,
    line_phone: Option<&str>,
    phone: Option<&str>,
    disconnected: bool,
    push_name: &str,
) -> (Running, String) {
    let source = Harness::new(&format!("{label}-source"), Inbound::Webhook).await;
    let key = "5511990000123";
    let snapshot: OrgSnapshot = {
        let store = source.open_store();
        if let Some(phone) = phone {
            store
                .set_integration_phone(source.org, source.integration, phone)
                .expect("stores connected phone");
        }
        store
            .set_integration_connection_state(
                source.org,
                source.integration,
                if disconnected {
                    "disconnected"
                } else {
                    "connected"
                },
            )
            .expect("stores connection state");
        seed_saved_contact(
            &store,
            source.org,
            source.integration,
            key,
            "Saved Fictional Name",
            line_phone,
        );
        store
            .org_snapshot(source.org, true)
            .expect("exports snapshot")
    };
    let org = source.org;
    let agent = source.agent;
    let integration = source.integration;
    drop(source);
    let mut dest = Harness::empty(&format!("{label}-dest"), Inbound::Webhook).await;
    dest.org = org;
    dest.agent = agent;
    dest.integration = integration;
    {
        let store = dest.open_store();
        store
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("imports snapshot");
    }
    dest.fake.set_contacts(vec![json!({
        "remoteJid": format!("{key}@s.whatsapp.net"),
        "pushName": push_name,
    })]);
    let running = dest.start(Seed::Auto).await;
    (running, key.to_owned())
}

async fn assert_saved_name_survives_search(running: &Running, key: &str, expected_saved: &str) {
    let finished = wait_until(|| running.sync_state().state == "ok", 5_000).await;
    assert!(
        finished,
        "first search did not finish: {:?}",
        running.sync_state()
    );
    let row = running.channel_row(key).expect("restored contact");
    assert_eq!(row.address_book_name.as_deref(), Some(expected_saved));
    assert_eq!(row.display_name, expected_saved);
    assert_eq!(running.find_calls(), 1);
    running.request_sync();
    let repeated = wait_until(
        || running.find_calls() >= 2 && running.sync_state().state == "ok",
        5_000,
    )
    .await;
    assert!(repeated, "repeated search did not finish");
    let row = running.channel_row(key).expect("restored contact");
    assert_eq!(row.address_book_name.as_deref(), Some(expected_saved));
    assert_eq!(row.display_name, expected_saved);
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_restore_and_search_without_line_number_preserve_saved_name() {
    let (running, key) = restored_saved_name(
        "restore-no-line",
        None,
        None,
        false,
        "Profile After Restore",
    )
    .await;
    assert_saved_name_survives_search(&running, &key, "Saved Fictional Name").await;
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn backup_restore_and_search_with_disconnected_channel_preserve_saved_name() {
    let (running, key) = restored_saved_name(
        "restore-disconnected",
        Some("5511000000099"),
        Some("5511000000099"),
        true,
        "",
    )
    .await;
    assert_saved_name_survives_search(&running, &key, "Saved Fictional Name").await;
    let row = running.channel_row(&key).expect("restored contact");
    assert_eq!(row.profile_name.as_deref(), Some("Old Fictional Profile"));
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restored_paused_channel_does_not_sync_automatically() {
    let source = Harness::new("paused-restore-source", Inbound::Webhook).await;
    let snapshot = {
        let store = source.open_store();
        store
            .contacts()
            .set_paused(source.org, source.integration, true, store.now())
            .expect("pauses source channel");
        store
            .org_snapshot(source.org, true)
            .expect("exports snapshot")
    };
    let org = source.org;
    let agent = source.agent;
    let integration = source.integration;
    drop(source);
    let mut dest = Harness::empty("paused-restore-dest", Inbound::Webhook).await;
    dest.org = org;
    dest.agent = agent;
    dest.integration = integration;
    {
        let store = dest.open_store();
        store
            .import_snapshot(snapshot, ImportTarget::Origin)
            .expect("imports snapshot");
    }
    let running = dest.start(Seed::Auto).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(running.find_calls(), 0, "restored paused channel synced");
    let state = running.sync_state();
    assert!(state.paused, "{state:?}");
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_event_with_ten_thousand_contacts_under_load() {
    let running = Harness::new("contacts-event-load", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let pairs: Vec<(String, String)> = (0..10_000)
        .map(|index| (phone_for(index), format!("Fictional Person {index:05}")))
        .collect();
    let payload = upsert_contacts(&pairs);
    let contacts_response = running.webhook(payload);
    let messages = async {
        let mut responses = Vec::new();
        for index in 0..3 {
            responses.push(
                running
                    .message_webhook(&format!("MSG-EVENT-{index}"), "hello during event load")
                    .await,
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        responses
    };
    let (response, responses) = tokio::join!(contacts_response, messages);
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    for message in responses {
        assert_eq!(message.status, StatusCode::OK, "{}", message.raw);
    }
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        10_001
    );
    assert_eq!(running.contact_total(), 10_001);
    assert!(running.channel_row("5511999990000").is_some());
    let last = running
        .channel_row(&phone_for(9_999))
        .expect("last contact");
    assert_eq!(last.display_name, "Fictional Person 09999");
    assert_eq!(
        last.address_book_name.as_deref(),
        Some("Fictional Person 09999")
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_write_failure_returns_503_and_resend_completes_without_duplicates() {
    let running = Harness::new("event-failure", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let pairs: Vec<(String, String)> = (0..5)
        .map(|index| (phone_for(index), format!("Resent Contact {index:05}")))
        .collect();
    let payload = upsert_contacts(&pairs);
    {
        let conn = Connection::open(running.store.harness_path()).expect("opens database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("busy timeout");
        conn.execute_batch("ALTER TABLE channel_contacts RENAME TO channel_contacts_offline")
            .expect("hides contacts table");
    }
    let failed = running.webhook(payload.clone()).await;
    assert_eq!(
        failed.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        failed.raw
    );
    {
        let conn = Connection::open(running.store.harness_path()).expect("opens database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("busy timeout");
        conn.execute_batch("ALTER TABLE channel_contacts_offline RENAME TO channel_contacts")
            .expect("restores contacts table");
    }
    let resent = running.webhook(payload.clone()).await;
    assert_eq!(resent.status, StatusCode::OK, "{}", resent.raw);
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        5
    );
    let resent_again = running.webhook(payload).await;
    assert_eq!(resent_again.status, StatusCode::OK, "{}", resent_again.raw);
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        5
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn number_change_replaces_old_line_and_ignores_records_before_cut() {
    const OLD_LINE: &str = "5511000000099";
    const NEW_LINE: &str = "5511000000022";
    const NEW_CONTACT: &str = "5511990000555";
    let harness = Harness::new("number-change", Inbound::Webhook).await;
    {
        let store = harness.open_store();
        store
            .set_integration_phone(harness.org, harness.integration, OLD_LINE)
            .expect("sets old line");
    }
    harness.fake.set_contacts(snapshot_contacts(3));
    let running = harness.start(Seed::Auto).await;
    let first = wait_until(
        || {
            running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 3
        },
        5_000,
    )
    .await;
    assert!(first, "{:?}", running.sync_state());
    assert_eq!(
        running.raw_count(&format!(
            "SELECT COUNT(*) FROM channel_contacts WHERE line_phone = '{OLD_LINE}'"
        )),
        3
    );
    running
        .store
        .set_integration_phone(running.org(), running.integration(), NEW_LINE)
        .expect("changes line");
    running.harness.fake.set_contacts(vec![json!({
        "remoteJid": format!("{NEW_CONTACT}@s.whatsapp.net"),
        "pushName": "New Line Contact",
    })]);
    running.clear_calls();
    running.request_sync();
    let second = wait_until(
        || {
            running.find_calls() >= 1
                && running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 1
        },
        5_000,
    )
    .await;
    assert!(
        second,
        "{:?} count={} calls={}",
        running.sync_state(),
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        running.find_calls()
    );
    let state = running.sync_state();
    assert!(state.ignore_before.is_some(), "{state:?}");
    let row = running.channel_row(NEW_CONTACT).expect("new line contact");
    assert_eq!(row.display_name, "New Line Contact");
    assert_eq!(row.line_phone.as_deref(), Some(NEW_LINE));
    assert_eq!(
        running.raw_count(&format!(
            "SELECT COUNT(*) FROM channel_contacts WHERE external_key <> '{NEW_CONTACT}'"
        )),
        0
    );
    let future = running.store.now() + 3_600_000;
    running
        .store
        .contacts()
        .set_ignore_before(
            running.org(),
            running.integration(),
            future,
            running.store.now(),
        )
        .expect("sets future cut");
    let late = running
        .webhook(upsert_contacts(&[(
            "5511990000777".to_owned(),
            "Ignored By Cut".to_owned(),
        )]))
        .await;
    assert_eq!(late.status, StatusCode::OK, "{}", late.raw);
    assert!(running.channel_row("5511990000777").is_none());
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        1
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_change_clears_list_and_requires_manual_sync() {
    let harness = Harness::personal("owner-change", Inbound::Webhook, OWNER_ACTOR).await;
    harness.fake.set_contacts(snapshot_contacts(2));
    let running = harness.start(Seed::Auto).await;
    let first = wait_until(
        || {
            running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 2
        },
        5_000,
    )
    .await;
    assert!(first, "{:?}", running.sync_state());
    let channel = running
        .store
        .channel_integration(running.org(), running.integration())
        .expect("channel query")
        .expect("channel exists");
    let admin = running
        .store
        .get_integration(running.org(), channel.agent_id, running.integration())
        .expect("reads integration");
    running
        .store
        .change_integration_agent(
            running.org(),
            running.integration(),
            poph_store::IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bob".to_owned())),
                department: None,
                expected_version: admin.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes owner");
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        0
    );
    let state = running.sync_state();
    assert!(state.paused, "{state:?}");
    assert_eq!(state.state, "paused");
    running.clear_calls();
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(running.find_calls(), 0, "owner change must pause sync");
    running.request_sync();
    let resumed = wait_until(
        || {
            running.find_calls() == 1
                && running.sync_state().state == "ok"
                && !running.sync_state().paused
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 2
        },
        5_000,
    )
    .await;
    assert!(resumed, "{:?}", running.sync_state());
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn channel_deleted_during_load_stops_without_restoring_rows() {
    let harness = Harness::new("delete-during-load", Inbound::Webhook).await;
    harness.fake.set_contacts(snapshot_contacts(10_000));
    let (entered, release) = harness.fake.gate_find();
    let running = harness.start(Seed::Auto).await;
    let waiting = timeout(Duration::from_secs(5), entered.notified()).await;
    assert!(waiting.is_ok(), "sync never reached the Evolution call");
    running
        .store
        .delete_integration(running.org(), running.harness.agent, running.integration())
        .expect("deletes integration");
    release.notify_one();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        0
    );
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contact_sync"),
        0
    );
    assert_eq!(running.find_calls(), 1);
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn evolution_offline_keeps_list_and_retries_with_backoff() {
    let harness = Harness::new("offline", Inbound::Webhook).await;
    harness.fake.set_contacts(snapshot_contacts(2));
    let running = harness.start(Seed::Auto).await;
    let first = wait_until(
        || {
            running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 2
        },
        5_000,
    )
    .await;
    assert!(first, "{:?}", running.sync_state());
    running.harness.fake.set_fail_find(true);
    running.clear_calls();
    let started = Instant::now();
    running.request_sync();
    let failed = wait_until(|| running.sync_state().state == "error", 5_000).await;
    assert!(failed, "{:?}", running.sync_state());
    let state = running.sync_state();
    assert_eq!(state.error_code.as_deref(), Some("evolution_response"));
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        2
    );
    let retried = wait_until(|| running.find_calls() >= 2, 5_000).await;
    assert!(retried, "failed sync did not retry");
    let wait_for_retry = started.elapsed();
    assert!(
        wait_for_retry >= Duration::from_millis(900),
        "retry happened too soon: {wait_for_retry:?}"
    );
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        2
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn five_consecutive_connections_produce_one_search() {
    let harness = Harness::new("connections", Inbound::Webhook).await;
    harness.fake.set_owner_jid(Some("5511888000001"));
    harness.fake.set_contacts(snapshot_contacts(2));
    let running = harness.start(Seed::Synced).await;
    running.clear_calls();
    for _ in 0..5 {
        let response = running.state_webhook("connected").await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    }
    let synced = wait_until(
        || {
            running.find_calls() >= 1
                && running.sync_state().state == "ok"
                && running.raw_count("SELECT COUNT(*) FROM channel_contacts") == 2
        },
        5_000,
    )
    .await;
    assert!(synced, "{:?}", running.sync_state());
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(
        running.find_calls(),
        1,
        "connections triggered extra searches"
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_events_coalesce_by_contact_and_newest_name_wins() {
    let running = Harness::new("coalesce", Inbound::Websocket)
        .await
        .start(Seed::Synced)
        .await;
    let first = upsert_contacts(&[(
        "5511990000321".to_owned(),
        "Older Fictional Name".to_owned(),
    )]);
    let second = upsert_contacts(&[(
        "5511990000321".to_owned(),
        "Newer Fictional Name".to_owned(),
    )]);
    running.harness.fake.emit("contacts.upsert", first);
    tokio::time::sleep(Duration::from_millis(5)).await;
    running.harness.fake.emit("contacts.upsert", second);
    let stored = wait_until(
        || {
            running
                .channel_row("5511990000321")
                .is_some_and(|row| row.address_book_name.as_deref() == Some("Newer Fictional Name"))
        },
        5_000,
    )
    .await;
    assert!(stored, "coalesced contact was not stored");
    assert_eq!(
        running.raw_count("SELECT COUNT(*) FROM channel_contacts"),
        1
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_pending_events_are_flushed_on_graceful_shutdown() {
    let running = Harness::new("socket-shutdown", Inbound::Websocket)
        .await
        .start(Seed::Synced)
        .await;
    running.harness.fake.emit(
        "contacts.upsert",
        upsert_contacts(&[(
            "5511990000456".to_owned(),
            "Shutdown Fictional Contact".to_owned(),
        )]),
    );
    let received = wait_until(
        || {
            running.state.contact_sync().pending_len() > 0
                || running.channel_row("5511990000456").is_some()
        },
        5_000,
    )
    .await;
    assert!(received, "websocket event was not received");
    let harness = running.stop().await;
    let store = harness.open_store();
    let name: Option<String> = Connection::open(store.harness_path())
        .expect("opens raw database")
        .query_row(
            "SELECT address_book_name FROM channel_contacts WHERE external_key = ?1",
            ["5511990000456"],
            |row| row.get(0),
        )
        .ok();
    assert_eq!(name.as_deref(), Some("Shutdown Fictional Contact"));
}

#[tokio::test(flavor = "multi_thread")]
async fn captured_logs_carry_no_contact_name_or_phone() {
    let logs = captured_logs();
    let running = Harness::new("logs", Inbound::Webhook)
        .await
        .start(Seed::Synced)
        .await;
    let unique_phone = "5511977799999";
    let unique_name = "ZetaSecretName";
    running.harness.fake.set_contacts(vec![json!({
        "remoteJid": format!("{unique_phone}@s.whatsapp.net"),
        "pushName": unique_name,
        "name": unique_name,
    })]);
    running.request_sync();
    let synced = wait_until(|| running.sync_state().state == "ok", 5_000).await;
    assert!(synced, "{:?}", running.sync_state());
    let event = upsert_contacts(&[("5511977788888".to_owned(), "OtherSecretName".to_owned())]);
    let response = running.webhook(event).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    running.harness.fake.set_fail_find(true);
    running.request_sync();
    let failed = wait_until(|| running.sync_state().state == "error", 5_000).await;
    assert!(failed, "{:?}", running.sync_state());
    tokio::time::sleep(Duration::from_millis(50)).await;
    let text = String::from_utf8_lossy(&logs.lock().unwrap()).into_owned();
    let integration = running.integration().to_string();
    let finished_line = text
        .lines()
        .find(|line| line.contains("contact sync finished") && line.contains(&integration))
        .expect("the sync log line was captured");
    assert!(finished_line.contains(&integration));
    for forbidden in [
        unique_phone,
        unique_name,
        "5511977788888",
        "OtherSecretName",
    ] {
        assert!(!text.contains(forbidden), "log leaked `{forbidden}`");
    }
    assert!(text.contains("contact sync failed"));
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn webhook_registration_subscribes_contacts_and_reapplies_to_connected_channels() {
    let mut harness = Harness::new("webhook-register", Inbound::Webhook).await;
    harness
        .config
        .evolution
        .as_mut()
        .expect("evolution config")
        .webhook_base_url = Some("http://harness.test".to_owned());
    harness
        .fake
        .with(|data| data.connection_state = "open".to_owned());
    let running = harness.start(Seed::Synced).await;
    let calls = running.harness.fake.webhook_calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].0, INSTANCE);
    let events: Vec<&str> = calls[0].1["webhook"]["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(events.contains(&"CONTACTS_UPSERT"), "{events:?}");
    let paths = running.paths();
    assert!(
        !paths
            .iter()
            .any(|path| path.contains(" /instance/connect/")),
        "{paths:?}"
    );
    running.stop().await;
}
