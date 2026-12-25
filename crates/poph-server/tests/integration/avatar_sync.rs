use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Json;
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, ReactionKey};
use poph_files::avatar;
use poph_files::blob::sha256_hex;
use poph_server::ServerState;
use poph_server::avatar_sync;
use poph_server::avatar_sync::AvatarRequest;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::{
    AddressBookName, AvatarAges, AvatarImage, AvatarKey, AvatarKind, AvatarSource,
    ContactObservation, NewAgent, NewConversation, NewOrg, ObservationSource, Store,
};
use poph_types::config::HarnessConfig;
use poph_types::{AgentId, BaseMetrics, ConversationId, IntegrationId, OrgId, Registry, Secret};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const T0: i64 = 1_797_288_000_000;
const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const PEER: &str = "5511000000000";
const PEER_OTHER: &str = "5511000000001";
const ACCOUNT_PHONE: &str = "5511000000001";
const LID: &str = "100000000000001@lid";
const GROUP: &str = "120363000000000000@g.us";
const CDN_HOST: &str = "pps.whatsapp.net";
const SIGNATURE: &str = "signature-fixture-ava04";
const EVO_KEY: &str = "chave-evo-ava04-ficticia";
const WEBHOOK_SECRET: &str = "segredo-webhook-ava04";
const INSTANCE: &str = "loja";

fn logs() -> Arc<Mutex<Vec<u8>>> {
    crate::common::logs::captured_info()
}

fn log_text() -> String {
    String::from_utf8_lossy(&logs().lock().unwrap()).into_owned()
}

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-evolution/tests/fixtures/avatars")
        .join(name);
    fs::read(path).expect("avatar fixture")
}

fn stored_url(path: &str, oe_seconds: u64) -> String {
    format!("https://{CDN_HOST}{path}?oe={oe_seconds:x}&sig={SIGNATURE}")
}

fn future_oe(env: &Env, days: i64) -> u64 {
    u64::try_from(env.now() / 1000 + days * 86_400).unwrap_or(0)
}

fn cdn_path(target: &str) -> &str {
    target.split('?').next().unwrap_or(target)
}

#[derive(Clone, Debug)]
struct EvoCall {
    path: String,
    body: Value,
}

#[derive(Clone)]
struct EvoReply {
    status: u16,
    body: Value,
    delay_ms: u64,
}

impl EvoReply {
    fn ok(body: Value) -> Self {
        Self {
            status: 200,
            body,
            delay_ms: 0,
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            body: json!({"message": "failed"}),
            delay_ms: 0,
        }
    }

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

type EvoHandler = Arc<dyn Fn(&str) -> EvoReply + Send + Sync>;

#[derive(Clone)]
struct FakeEvolution {
    base: String,
    calls: Arc<Mutex<Vec<EvoCall>>>,
    find: Arc<Mutex<EvoHandler>>,
    profile: Arc<Mutex<EvoHandler>>,
    connection: Arc<Mutex<EvoHandler>>,
}

impl FakeEvolution {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral evolution port");
        let address = listener.local_addr().expect("evolution address");
        let fake = Self {
            base: format!("http://{address}"),
            calls: Arc::new(Mutex::new(Vec::new())),
            find: Arc::new(Mutex::new(Arc::new(|_| EvoReply::ok(json!([]))))),
            profile: Arc::new(Mutex::new(Arc::new(|_| {
                EvoReply::ok(json!({"profilePictureUrl": null}))
            }))),
            connection: Arc::new(Mutex::new(Arc::new(|_| {
                EvoReply::ok(json!({"instance": {"state": "open"}}))
            }))),
        };
        let router = Router::new()
            .fallback(handle_evolution)
            .with_state(fake.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        fake
    }

    fn set_find<F>(&self, handler: F)
    where
        F: Fn(&str) -> EvoReply + Send + Sync + 'static,
    {
        *self.find.lock().unwrap() = Arc::new(handler);
    }

    fn set_profile<F>(&self, handler: F)
    where
        F: Fn(&str) -> EvoReply + Send + Sync + 'static,
    {
        *self.profile.lock().unwrap() = Arc::new(handler);
    }

    fn set_connection<F>(&self, handler: F)
    where
        F: Fn(&str) -> EvoReply + Send + Sync + 'static,
    {
        *self.connection.lock().unwrap() = Arc::new(handler);
    }

    fn find_requests(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| {
                call.path.starts_with("/chat/findContacts/")
                    && call.body["where"]["remoteJid"].is_string()
            })
            .map(|call| {
                call.body["where"]["remoteJid"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    fn profile_requests(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.path.starts_with("/chat/fetchProfilePictureUrl/"))
            .map(|call| call.body["number"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

async fn handle_evolution(State(evo): State<FakeEvolution>, request: Request) -> Response {
    let path = request.uri().path().to_owned();
    let bytes = to_bytes(request.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let body: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    evo.calls.lock().unwrap().push(EvoCall {
        path: path.clone(),
        body: body.clone(),
    });
    let reply = if path.starts_with("/chat/findContacts/") {
        let jid = body["where"]["remoteJid"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let handler = evo.find.lock().unwrap().clone();
        handler(&jid)
    } else if path.starts_with("/chat/fetchProfilePictureUrl/") {
        let jid = body["number"].as_str().unwrap_or_default().to_owned();
        let handler = evo.profile.lock().unwrap().clone();
        handler(&jid)
    } else if path.starts_with("/instance/connectionState/") {
        let handler = evo.connection.lock().unwrap().clone();
        handler("")
    } else if path == "/instance/fetchInstances" {
        EvoReply::ok(json!([]))
    } else if path.starts_with("/chat/findMessages/") {
        EvoReply::ok(json!({"messages": {"records": []}}))
    } else if path.starts_with("/chat/getBase64FromMediaMessage/") {
        EvoReply::ok(json!({"base64": "aGk=", "mimetype": "image/png"}))
    } else {
        EvoReply::ok(json!({}))
    };
    if reply.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
    }
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(reply.body)).into_response()
}

#[derive(Clone)]
struct CdnReply {
    status: u16,
    body: Vec<u8>,
    delay_ms: u64,
}

impl CdnReply {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            delay_ms: 0,
        }
    }

    fn status(status: u16) -> Self {
        Self {
            status,
            body: Vec::new(),
            delay_ms: 0,
        }
    }

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

type CdnHandler = Arc<dyn Fn(&str) -> CdnReply + Send + Sync>;

#[derive(Clone)]
struct FakeCdn {
    base: String,
    calls: Arc<Mutex<Vec<String>>>,
    handler: Arc<Mutex<CdnHandler>>,
}

impl FakeCdn {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral cdn port");
        let address = listener.local_addr().expect("cdn address");
        let fake = Self {
            base: format!("http://{address}"),
            calls: Arc::new(Mutex::new(Vec::new())),
            handler: Arc::new(Mutex::new(Arc::new(|_| CdnReply::status(404)))),
        };
        let router = Router::new().fallback(handle_cdn).with_state(fake.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        fake
    }

    fn set_handler<F>(&self, handler: F)
    where
        F: Fn(&str) -> CdnReply + Send + Sync + 'static,
    {
        *self.handler.lock().unwrap() = Arc::new(handler);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn path_calls(&self) -> Vec<String> {
        self.calls()
            .iter()
            .map(|call| cdn_path(call).to_owned())
            .collect()
    }
}

async fn handle_cdn(State(cdn): State<FakeCdn>, uri: axum::http::Uri) -> Response {
    let target = uri
        .path_and_query()
        .map(|value| value.as_str().to_owned())
        .unwrap_or_default();
    cdn.calls.lock().unwrap().push(target.clone());
    let reply = {
        let handler = cdn.handler.lock().unwrap().clone();
        handler(&target)
    };
    if reply.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
    }
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = Response::new(Body::from(reply.body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        axum::http::HeaderValue::from_static("image/jpeg"),
    );
    response
}

struct Env {
    folder: PathBuf,
    clock: Arc<AtomicI64>,
    config: HarnessConfig,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    evo: FakeEvolution,
    cdn: FakeCdn,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

static NEXT_ENV: AtomicUsize = AtomicUsize::new(0);

impl Env {
    async fn new(label: &str) -> Self {
        logs();
        let index = NEXT_ENV.fetch_add(1, Ordering::SeqCst);
        let folder = std::env::temp_dir().join(format!(
            "poph-avatar-sync-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let evo = FakeEvolution::start().await;
        let cdn = FakeCdn::start().await;
        let clock = Arc::new(AtomicI64::new(T0));
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.validate().expect("valid configuration");
        let clock_for_store = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the store")
                .with_clock(Arc::new(move || clock_for_store.load(Ordering::SeqCst))),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{index}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Ana".to_owned(),
                    slug: format!("agent-{label}-{index}"),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let admin = store
            .create_integration_with_config(
                org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"phone": ACCOUNT_PHONE}),
                None,
            )
            .expect("creates the integration");
        let integration: IntegrationId = admin.id.parse().expect("integration id");
        store
            .set_integration_connection_state(org, integration, "connected")
            .expect("connects the integration");
        Self {
            folder,
            clock,
            config,
            store,
            org,
            agent,
            integration,
            evo,
            cdn,
        }
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn conversation(&self, peer: &str) -> ConversationId {
        self.conversation_in(peer, "whatsapp", Some(self.integration))
    }

    fn conversation_in(
        &self,
        peer: &str,
        channel: &str,
        integration: Option<IntegrationId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: integration,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn build_state(&self) -> ServerState {
        self.build_state_with(|_| {})
    }

    fn build_state_with(&self, mutate: impl FnOnce(&mut HarnessConfig)) -> ServerState {
        let mut config = self.config.clone();
        mutate(&mut config);
        config.validate().expect("valid configuration");
        let client = EvolutionClient::new(
            ConfigEvolution::new(
                self.evo.base.clone(),
                INSTANCE.to_owned(),
                Secret::new(EVO_KEY.to_owned()),
            )
            .expect("evolution config"),
        )
        .expect("evolution client");
        let channels = vec![EvolutionChannel {
            org: self.org,
            instance: INSTANCE.to_owned(),
            integration: self.integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }];
        let runtime = EvolutionRuntime::new(self.evo.base.clone(), Secret::new(EVO_KEY.to_owned()))
            .expect("evolution runtime");
        ServerState::new(Arc::clone(&self.store), config)
            .expect("server state")
            .with_evolution_channels(channels)
            .with_evolution_runtime(runtime)
            .with_avatar_cdn_base(self.cdn.base.clone())
    }
}

struct WorkerGuard(JoinHandle<()>);

impl WorkerGuard {
    fn start(state: &ServerState) -> Self {
        Self(avatar_sync::start(state).expect("starts avatar worker"))
    }

    fn start_with_interval(state: &ServerState, interval: Duration) -> Self {
        Self(avatar_sync::start_with_interval(state, interval).expect("starts avatar worker"))
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct HttpServer {
    base: String,
    shutdown: Option<oneshot::Sender<()>>,
    join: JoinHandle<()>,
}

impl HttpServer {
    async fn start_router(state: ServerState) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral server port");
        let address = listener.local_addr().expect("server address");
        let (shutdown, signal) = oneshot::channel();
        let join = tokio::spawn(async move {
            let _ = axum::serve(listener, poph_server::router(state))
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            base: format!("http://{address}"),
            shutdown: Some(shutdown),
            join,
        }
    }

    async fn start_serve(state: ServerState) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral server port");
        let address = listener.local_addr().expect("server address");
        let (shutdown, signal) = oneshot::channel();
        let join = tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });
        Self {
            base: format!("http://{address}"),
            shutdown: Some(shutdown),
            join,
        }
    }

    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(response) = reqwest::Client::new()
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && response.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("server did not start");
    }

    async fn post_webhook(&self, org: OrgId, body: Value) -> (StatusCode, Value) {
        let response = reqwest::Client::new()
            .post(format!("{}/webhook/evolution/{org}/{INSTANCE}", self.base))
            .header("X-Evolution-Webhook-Secret", WEBHOOK_SECRET)
            .json(&body)
            .send()
            .await
            .expect("webhook request");
        let status = response.status();
        let body = response.json().await.unwrap_or(Value::Null);
        (status, body)
    }

    async fn stop(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.join).await;
        self.join.abort();
    }
}

fn inbound_text(remote_jid: &str, alt: Option<&str>, id: &str, text: &str, from_me: bool) -> Value {
    let mut key = json!({"id": id, "remoteJid": remote_jid, "fromMe": from_me});
    if let Some(alt) = alt {
        key["remoteJidAlt"] = json!(alt);
    }
    json!({
        "event": "messages.upsert",
        "instance": INSTANCE,
        "apikey": EVO_KEY,
        "data": {
            "key": key,
            "pushName": "Fixture Contact Name",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1797288000
        }
    })
}

#[derive(Debug, Clone)]
struct AvatarRow {
    state: String,
    sha256: Option<String>,
    version: Option<String>,
    source: Option<String>,
    failures: i64,
    next_attempt_at: Option<i64>,
    valid_until: Option<i64>,
    fetched_at: Option<i64>,
    lease_until: Option<i64>,
    refresh_after: Option<i64>,
}

fn avatar_row(env: &Env, kind: &str, identity: &str) -> Option<AvatarRow> {
    let connection = rusqlite::Connection::open(env.store.harness_path()).expect("opens database");
    connection
        .query_row(
            "SELECT state, sha256, version, source, failures, next_attempt_at,
                    valid_until, fetched_at, lease_until, refresh_after
               FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3
                AND identity_key = ?4",
            params![
                env.org.to_string(),
                env.integration.to_string(),
                kind,
                identity
            ],
            |row| {
                Ok(AvatarRow {
                    state: row.get(0)?,
                    sha256: row.get(1)?,
                    version: row.get(2)?,
                    source: row.get(3)?,
                    failures: row.get(4)?,
                    next_attempt_at: row.get(5)?,
                    valid_until: row.get(6)?,
                    fetched_at: row.get(7)?,
                    lease_until: row.get(8)?,
                    refresh_after: row.get(9)?,
                })
            },
        )
        .optional()
        .expect("reads avatar row")
}

fn avatar_count(env: &Env) -> i64 {
    let connection = rusqlite::Connection::open(env.store.harness_path()).expect("opens database");
    connection
        .query_row(
            "SELECT COUNT(*) FROM contact_avatars WHERE org_id = ?1",
            params![env.org.to_string()],
            |row| row.get(0),
        )
        .expect("counts avatars")
}

fn served_version(env: &Env, conversation: ConversationId) -> Option<String> {
    let stored = env
        .store
        .conversations()
        .get(env.org, conversation)
        .expect("conversation");
    let versions = env
        .store
        .avatars()
        .versions_for(env.org, &[stored])
        .expect("versions");
    versions
        .get(&conversation)
        .and_then(|versions| versions.contact.clone())
}

fn avatar_file(env: &Env, sha256: &str) -> PathBuf {
    env.folder
        .join("data")
        .join("avatars")
        .join(env.org.to_string())
        .join(sha256)
}

async fn wait_for(label: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {label}");
}

fn contact_jid(phone: &str) -> String {
    format!("{phone}@s.whatsapp.net")
}

fn store_contact(env: &Env, phone: &str, name: &str) {
    env.store
        .contacts()
        .apply_observations(
            env.org,
            env.integration,
            &[ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some(name.to_owned()),
                details: None,
                source: ObservationSource::Snapshot,
                line_phone: None,
                observed_at: env.now(),
            }],
        )
        .expect("stores channel contact");
}

fn ready_image(sha256: &str) -> AvatarImage<'_> {
    AvatarImage {
        sha256,
        mime: "image/jpeg",
        size_bytes: 1,
        width: 1,
        height: 1,
        source: AvatarSource::Stored,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_hundred_messages_and_hundred_requests_stay_within_soft_window() {
    let env = Env::new("soft-window").await;
    let url = stored_url("/stable", future_oe(&env, 10));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let server = HttpServer::start_router(state.clone()).await;
    let _worker = WorkerGuard::start(&state);
    for index in 0..200 {
        let event = inbound_text(
            &contact_jid(PEER),
            None,
            &format!("MSG-SOFT-{index}"),
            "hello",
            false,
        );
        let (status, _) = server.post_webhook(env.org, event).await;
        assert_eq!(status, StatusCode::OK);
    }
    wait_for("initial ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    for index in 1..=100 {
        env.set_now(T0 + i64::from(index) * 2 * HOUR);
        assert!(
            state
                .avatar_sync
                .request(env.org, env.integration, AvatarKind::Contact, PEER)
        );
    }
    assert!(env.now() < T0 + 14 * DAY);
    wait_for("all requests settled", || {
        state.metrics.avatars.refresh_skipped.value() >= 299
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(env.cdn.calls().len(), 1);
    assert_eq!(state.metrics.avatars.refresh_ready.value(), 1);
    assert!(state.metrics.evolution_calls.value() <= 2);
    assert_eq!(state.metrics.avatars.cdn_downloads.value(), 1);
    assert_eq!(state.metrics.avatars.queue_drops.value(), 0);
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.fetched_at, Some(T0));
    assert_eq!(row.valid_until, Some(T0 + 20 * DAY));
    assert_eq!(row.refresh_after, Some(T0 + 14 * DAY));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_url_valid_uses_stored_url_and_counts_operations() {
    let env = Env::new("stored-valid").await;
    env.conversation(PEER);
    let url = stored_url("/a", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("ready", || state.metrics.avatars.refresh_ready.value() == 1).await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(env.cdn.calls().len(), 1);
    assert!(env.cdn.calls()[0].starts_with("/a?oe="));
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.state, "ready");
    assert_eq!(row.source.as_deref(), Some("stored"));
    let jpeg_sha = sha256_hex(&jpeg);
    assert_eq!(row.sha256.as_deref(), Some(jpeg_sha.as_str()));
    assert_eq!(
        row.version.as_deref(),
        Some(jpeg_sha[..16].to_owned().as_str())
    );
    assert_eq!(row.valid_until, Some(T0 + 20 * DAY));
    assert_eq!(row.refresh_after, Some(T0 + 14 * DAY));
    assert_eq!(row.failures, 0);
    assert_eq!(state.metrics.evolution_calls.value(), 1);
    assert_eq!(
        state
            .metrics
            .evolution_operations
            .find_contact_picture
            .value(),
        1
    );
    assert_eq!(
        state
            .metrics
            .evolution_operations
            .profile_picture_url
            .value(),
        0
    );
    assert_eq!(state.metrics.avatars.cdn_downloads.value(), 1);
    assert_eq!(
        state.metrics.avatars.stored_bytes.value(),
        i64::try_from(jpeg.len()).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_url_past_oe_is_never_downloaded_and_live_url_is_used() {
    let env = Env::new("stale-oe").await;
    env.conversation(PEER);
    let stale = stored_url("/stale", future_oe(&env, -1));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": stale.clone()}]))
    });
    let live = stored_url("/live", future_oe(&env, 5));
    let live_for_profile = live.clone();
    env.evo
        .set_profile(move |_| EvoReply::ok(json!({"profilePictureUrl": live_for_profile.clone()})));
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("ready", || state.metrics.avatars.refresh_ready.value() == 1).await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert_eq!(env.evo.profile_requests(), [contact_jid(PEER)]);
    assert_eq!(env.cdn.path_calls(), ["/live"]);
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.source.as_deref(), Some("live"));
    assert_eq!(row.state, "ready");
    assert_eq!(
        state
            .metrics
            .evolution_operations
            .find_contact_picture
            .value(),
        1
    );
    assert_eq!(
        state
            .metrics
            .evolution_operations
            .profile_picture_url
            .value(),
        1
    );
    assert_eq!(state.metrics.avatars.cdn_downloads.value(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_url_cdn_expired_falls_back_live_once_and_retries_once() {
    let jpeg = fixture("tiny.jpg");
    for status in [403u16, 404, 410] {
        let env = Env::new(&format!("cdn-{status}")).await;
        env.conversation(PEER);
        let stored = stored_url("/old", future_oe(&env, 5));
        env.evo.set_find(move |jid| {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": stored.clone()}]))
        });
        let live = stored_url("/new", future_oe(&env, 5));
        env.evo
            .set_profile(move |_| EvoReply::ok(json!({"profilePictureUrl": live.clone()})));
        let cdn_jpeg = jpeg.clone();
        env.cdn.set_handler(move |target| {
            if target.starts_with("/old?") {
                CdnReply::status(status)
            } else {
                CdnReply::ok(cdn_jpeg.clone())
            }
        });
        let state = env.build_state();
        let _worker = WorkerGuard::start(&state);
        assert!(
            state
                .avatar_sync
                .request(env.org, env.integration, AvatarKind::Contact, PEER)
        );
        wait_for("ready", || state.metrics.avatars.refresh_ready.value() == 1).await;
        assert_eq!(env.evo.find_requests().len(), 1);
        assert_eq!(env.evo.profile_requests(), [contact_jid(PEER)]);
        assert_eq!(env.cdn.path_calls(), ["/old", "/new"]);
        let row = avatar_row(&env, "contact", PEER).expect("row");
        assert_eq!(row.state, "ready");
        assert_eq!(row.source.as_deref(), Some("live"));
        assert_eq!(state.metrics.avatars.cdn_downloads.value(), 2);
        assert_eq!(
            state
                .metrics
                .evolution_operations
                .find_contact_picture
                .value(),
            1
        );
        assert_eq!(
            state
                .metrics
                .evolution_operations
                .profile_picture_url
                .value(),
            1
        );
        assert_eq!(state.metrics.avatars.refresh_failed.value(), 0);
    }

    let env = Env::new("cdn-expired-no-loop").await;
    env.conversation(PEER);
    let stored = stored_url("/old", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": stored.clone()}]))
    });
    let live = stored_url("/new", future_oe(&env, 5));
    env.evo
        .set_profile(move |_| EvoReply::ok(json!({"profilePictureUrl": live.clone()})));
    env.cdn.set_handler(|target| {
        if target.starts_with("/old?") {
            CdnReply::status(403)
        } else {
            CdnReply::status(404)
        }
    });
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("failed", || {
        state.metrics.avatars.refresh_failed.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 1);
    assert_eq!(env.evo.profile_requests(), [contact_jid(PEER)]);
    assert_eq!(env.cdn.path_calls(), ["/old", "/new"]);
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.state, "failed");
    assert_eq!(row.failures, 1);
    assert_eq!(row.next_attempt_at, Some(T0 + 15 * MINUTE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_stored_url_is_not_reused_across_refresh_cycles_and_same_bytes_extend() {
    let env = Env::new("stale-cycle").await;
    env.conversation(PEER);
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);

    let url0 = stored_url("/day0", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url0.clone()}]))
    });
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day0 ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    let day0 = avatar_row(&env, "contact", PEER).expect("day0 row");
    let version = day0.version.clone().expect("version");
    assert_eq!(day0.source.as_deref(), Some("stored"));
    assert_eq!(env.cdn.path_calls(), ["/day0"]);

    env.set_now(T0 + 14 * DAY);
    let url14 = stored_url("/day14", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url14.clone()}]))
    });
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day14 same", || {
        state.metrics.avatars.refresh_same.value() == 1
    })
    .await;
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(env.cdn.path_calls(), ["/day0", "/day14"]);
    let day14 = avatar_row(&env, "contact", PEER).expect("day14 row");
    assert_eq!(day14.version.as_deref(), Some(version.as_str()));
    assert_eq!(day14.source.as_deref(), Some("stored"));
    assert_eq!(day14.fetched_at, Some(T0 + 14 * DAY));
    assert_eq!(day14.valid_until, Some(T0 + 34 * DAY));
    assert_eq!(day14.refresh_after, Some(T0 + 28 * DAY));

    env.set_now(T0 + 28 * DAY);
    let stale_oe = u64::try_from(T0 / 1000 + 19 * 86_400).unwrap();
    let stale_url = stored_url("/day14", stale_oe);
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": stale_url.clone()}]))
    });
    let live = stored_url("/live", future_oe(&env, 5));
    env.evo
        .set_profile(move |_| EvoReply::ok(json!({"profilePictureUrl": live.clone()})));
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day28 same", || {
        state.metrics.avatars.refresh_same.value() == 2
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 3);
    assert_eq!(env.evo.profile_requests(), [contact_jid(PEER)]);
    assert_eq!(env.cdn.path_calls(), ["/day0", "/day14", "/live"]);
    let day28 = avatar_row(&env, "contact", PEER).expect("day28 row");
    assert_eq!(day28.version.as_deref(), Some(version.as_str()));
    assert_eq!(day28.source.as_deref(), Some("live"));
    assert_eq!(day28.fetched_at, Some(T0 + 28 * DAY));
    assert_eq!(day28.valid_until, Some(T0 + 48 * DAY));
    assert_eq!(day28.refresh_after, Some(T0 + 42 * DAY));
    assert_eq!(day28.failures, 0);
    assert_eq!(state.metrics.avatars.cdn_downloads.value(), 3);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hard_expiry_at_day_twenty_is_not_extended_by_stored_url_failures() {
    let env = Env::new("hard-expiry").await;
    let conversation = env.conversation(PEER);
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let url = stored_url("/day0", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day0 ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    let version = avatar_row(&env, "contact", PEER)
        .expect("day0 row")
        .version
        .expect("version");

    env.set_now(T0 + 20 * DAY - HOUR);
    env.evo.set_find(|_| EvoReply::status(500));
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day19.9 failed", || {
        state.metrics.avatars.refresh_failed.value() == 1
    })
    .await;
    assert_eq!(
        served_version(&env, conversation).as_deref(),
        Some(version.as_str())
    );

    env.set_now(T0 + 20 * DAY);
    assert!(served_version(&env, conversation).is_none());
    let future = stored_url("/future", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": future.clone()}]))
    });
    env.cdn.set_handler(|_| CdnReply::status(500));
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day20 failed", || {
        state.metrics.avatars.refresh_failed.value() == 2
    })
    .await;
    let row = avatar_row(&env, "contact", PEER).expect("day20 row");
    assert_eq!(row.state, "failed");
    assert_eq!(row.fetched_at, Some(T0));
    assert_eq!(row.valid_until, Some(T0 + 20 * DAY));
    assert_eq!(row.version.as_deref(), Some(version.as_str()));
    assert!(served_version(&env, conversation).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn null_picture_is_absent_without_download_or_retry_for_three_days() {
    let env = Env::new("absent").await;
    env.conversation(PEER);
    env.cdn.set_handler(|_| CdnReply::ok(fixture("tiny.jpg")));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("absent", || {
        state.metrics.avatars.refresh_absent.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert_eq!(env.evo.profile_requests(), [contact_jid(PEER)]);
    assert!(env.cdn.calls().is_empty());
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.state, "absent");
    assert_eq!(row.sha256, None);
    assert_eq!(row.valid_until, Some(T0 + 3 * DAY));
    assert_eq!(state.metrics.avatars.refresh_failed.value(), 0);

    env.set_now(T0 + DAY);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day1 skipped", || {
        state.metrics.avatars.refresh_skipped.value() >= 1
    })
    .await;
    env.set_now(T0 + 2 * DAY);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day2 skipped", || {
        state.metrics.avatars.refresh_skipped.value() >= 2
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 1);
    assert_eq!(env.evo.profile_requests().len(), 1);
    assert!(env.cdn.calls().is_empty());

    let url = stored_url("/after-absent", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    env.set_now(T0 + 3 * DAY);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("day3 ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 2);
    assert_eq!(env.cdn.calls().len(), 1);
    assert_eq!(
        avatar_row(&env, "contact", PEER).expect("day3 row").state,
        "ready"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn evolution_failures_back_off_preserve_image_and_reset_on_success() {
    let env = Env::new("backoff").await;
    let conversation = env.conversation(PEER);
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let url = stored_url("/ok", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("ready", || state.metrics.avatars.refresh_ready.value() == 1).await;
    let original = avatar_row(&env, "contact", PEER).expect("ready row");
    let original_sha = original.sha256.clone().expect("sha");
    let version = original.version.clone().expect("version");
    assert_eq!(env.cdn.calls().len(), 1);

    env.set_now(T0 + 14 * DAY);
    env.evo.set_find(|_| EvoReply::status(500));
    let delays = [15 * MINUTE, HOUR, 6 * HOUR, 24 * HOUR, 24 * HOUR];
    for (attempt, delay) in delays.into_iter().enumerate() {
        let failure_time = env.now();
        assert!(
            state
                .avatar_sync
                .request(env.org, env.integration, AvatarKind::Contact, PEER)
        );
        let expected_failures = u64::try_from(attempt + 1).unwrap();
        wait_for("failure", || {
            state.metrics.avatars.refresh_failed.value() == expected_failures
        })
        .await;
        let row = avatar_row(&env, "contact", PEER).expect("failed row");
        assert_eq!(row.state, "failed");
        assert_eq!(row.failures, i64::try_from(attempt + 1).unwrap());
        assert_eq!(row.next_attempt_at, Some(failure_time + delay));
        assert_eq!(row.sha256.as_deref(), Some(original_sha.as_str()));
        assert_eq!(row.version.as_deref(), Some(version.as_str()));
        assert_eq!(row.valid_until, Some(T0 + 20 * DAY));
        assert_eq!(
            served_version(&env, conversation).as_deref(),
            Some(version.as_str())
        );
        assert_eq!(env.cdn.calls().len(), 1);
        env.set_now(failure_time + delay);
    }
    assert_eq!(env.evo.find_requests().len(), 6);
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(state.metrics.avatars.refresh_failed.value(), 5);

    let success_time = env.now();
    let reset_url = stored_url("/reset", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": reset_url.clone()}]))
    });
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("reset success", || {
        state.metrics.avatars.refresh_same.value() == 1
    })
    .await;
    let reset = avatar_row(&env, "contact", PEER).expect("reset row");
    assert_eq!(reset.state, "ready");
    assert_eq!(reset.failures, 0);
    assert_eq!(reset.next_attempt_at, None);
    assert_eq!(reset.fetched_at, Some(success_time));
    assert_eq!(reset.valid_until, Some(success_time + 20 * DAY));
    assert_eq!(reset.refresh_after, Some(success_time + 14 * DAY));
    assert_eq!(reset.version.as_deref(), Some(version.as_str()));
    assert_eq!(env.cdn.calls().len(), 2);

    let next_failure_time = success_time + 14 * DAY;
    env.set_now(next_failure_time);
    env.evo.set_find(|_| EvoReply::status(500));
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("failure after reset", || {
        state.metrics.avatars.refresh_failed.value() == 6
    })
    .await;
    let after_reset = avatar_row(&env, "contact", PEER).expect("failure row");
    assert_eq!(after_reset.state, "failed");
    assert_eq!(after_reset.failures, 1);
    assert_eq!(
        after_reset.next_attempt_at,
        Some(next_failure_time + 15 * MINUTE)
    );
    assert_eq!(
        served_version(&env, conversation).as_deref(),
        Some(version.as_str())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn evolution_timeout_records_failure_with_backoff() {
    let env = Env::new("timeout").await;
    env.conversation(PEER);
    env.evo
        .set_find(|_| EvoReply::ok(json!([])).with_delay(9000));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("timeout failure", || {
        state.metrics.avatars.refresh_failed.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert!(env.evo.profile_requests().is_empty());
    assert!(env.cdn.calls().is_empty());
    let row = avatar_row(&env, "contact", PEER).expect("failed row");
    assert_eq!(row.state, "failed");
    assert_eq!(row.failures, 1);
    assert_eq!(row.next_attempt_at, Some(T0 + 15 * MINUTE));
}

async fn assert_zero_calls(label: &str, setup: impl FnOnce(&Env)) {
    let env = Env::new(label).await;
    setup(&env);
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for(label, || state.metrics.avatars.refresh_skipped.value() >= 1).await;
    assert!(env.evo.find_requests().is_empty(), "{label}: find");
    assert!(env.evo.profile_requests().is_empty(), "{label}: profile");
    assert!(env.cdn.calls().is_empty(), "{label}: cdn");
    assert_eq!(state.metrics.evolution_calls.value(), 0, "{label}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_conversation_non_whatsapp_and_bad_integration_make_no_calls() {
    assert_zero_calls("no-conversation", |_| {}).await;
    assert_zero_calls("non-whatsapp-conversation", |env| {
        env.conversation_in(PEER, "test", Some(env.integration));
    })
    .await;
    assert_zero_calls("deleted-integration", |env| {
        env.conversation(PEER);
        env.store
            .delete_integration(env.org, env.agent, env.integration)
            .expect("deletes integration");
    })
    .await;
    assert_zero_calls("disconnected", |env| {
        env.conversation(PEER);
        env.store
            .set_integration_connection_state(env.org, env.integration, "disconnected")
            .expect("sets state");
    })
    .await;
    assert_zero_calls("awaiting-scan", |env| {
        env.conversation(PEER);
        env.store
            .set_integration_connection_state(env.org, env.integration, "awaiting_scan")
            .expect("sets state");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn empty_connection_state_counts_as_usable() {
    let env = Env::new("empty-state").await;
    env.conversation(PEER);
    env.store
        .set_integration_connection_state(env.org, env.integration, "")
        .expect("clears state");
    let url = stored_url("/empty-state", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("ready with empty state", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert_eq!(
        avatar_row(&env, "contact", PEER).expect("row").state,
        "ready"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn per_integration_rate_limit_skips_and_refills() {
    let env = Env::new("rate-limit").await;
    env.conversation(PEER);
    env.conversation(PEER_OTHER);
    env.conversation(LID);
    let url = stored_url("/rate", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state_with(|config| {
        config.avatars.per_integration_per_minute = 2;
    });
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("first ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER_OTHER)
    );
    wait_for("second ready", || {
        state.metrics.avatars.refresh_ready.value() == 2
    })
    .await;
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, LID)
    );
    wait_for("rate limit skip", || {
        state.metrics.avatars.refresh_skipped.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 2);
    assert!(avatar_row(&env, "contact", LID).is_none());
    env.set_now(T0 + 11 * MINUTE);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, LID)
    );
    wait_for("third ready", || {
        state.metrics.avatars.refresh_ready.value() == 3
    })
    .await;
    assert_eq!(env.evo.find_requests().len(), 3);
    assert_eq!(
        avatar_row(&env, "contact", LID).expect("row").state,
        "ready"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn non_whatsapp_integration_makes_no_calls() {
    let env = Env::new("not-whatsapp-integration").await;
    let site = env
        .store
        .create_integration(env.org, env.agent, "site".to_owned(), "active".to_owned())
        .expect("creates site integration");
    let site_id: IntegrationId = site.id.parse().expect("integration id");
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, site_id, AvatarKind::Contact, PEER)
    );
    wait_for("not whatsapp skip", || {
        state.metrics.avatars.refresh_skipped.value() >= 1
    })
    .await;
    assert!(env.evo.find_requests().is_empty());
    assert_eq!(state.metrics.evolution_calls.value(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lid_and_group_peers_query_the_full_jids() {
    for (label, peer) in [("lid", LID), ("group", GROUP)] {
        let env = Env::new(label).await;
        env.conversation(peer);
        let url = stored_url("/peer", future_oe(&env, 5));
        env.evo.set_find(move |jid| {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
        });
        let jpeg = fixture("tiny.jpg");
        let cdn_jpeg = jpeg.clone();
        env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
        let state = env.build_state();
        let _worker = WorkerGuard::start(&state);
        assert!(
            state
                .avatar_sync
                .request(env.org, env.integration, AvatarKind::Contact, peer)
        );
        wait_for(label, || state.metrics.avatars.refresh_ready.value() == 1).await;
        assert_eq!(env.evo.find_requests(), [peer.to_owned()]);
        assert!(env.evo.profile_requests().is_empty());
        assert_eq!(env.cdn.calls().len(), 1);
        assert_eq!(
            avatar_row(&env, "contact", peer).expect("row").state,
            "ready"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn phone_peer_with_lid_alias_queries_peer_then_alias() {
    let env = Env::new("lid-alias").await;
    let peer_jid = contact_jid(PEER);
    env.evo.set_find(move |jid| {
        if jid == LID {
            EvoReply::ok(json!([{
                "remoteJid": jid,
                "profilePicUrl": stored_url("/alias", future_oe_days(5)),
            }]))
        } else {
            EvoReply::ok(json!([]))
        }
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let server = HttpServer::start_serve(state.clone()).await;
    server.wait_until_up().await;
    let event = inbound_text(LID, Some(&peer_jid), "MSG-AVA-ALIAS", "hello", false);
    let (status, _) = server.post_webhook(env.org, event).await;
    assert_eq!(status, StatusCode::OK);
    wait_for("alias ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [peer_jid, LID.to_owned()]);
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(env.cdn.calls().len(), 1);
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.state, "ready");
    assert_eq!(row.source.as_deref(), Some("stored"));
    let conversations = env
        .store
        .conversations()
        .list(env.org, None, poph_store::Page::default())
        .expect("conversations");
    assert!(
        conversations
            .iter()
            .any(|conversation| conversation.external_peer.as_deref() == Some(PEER))
    );
    server.stop().await;
}

fn future_oe_days(days: i64) -> u64 {
    u64::try_from(T0 / 1000 + days * 86_400).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn device_message_triggers_contact_and_account_avatar_requests() {
    let env = Env::new("device-account").await;
    env.store.matrix().enable(env.org).expect("enables matrix");
    let account_jid = contact_jid(ACCOUNT_PHONE);
    let account_jid_for_find = account_jid.clone();
    let peer_jid = contact_jid(PEER);
    env.evo.set_find(move |jid| {
        if jid == account_jid_for_find {
            EvoReply::ok(json!([{
                "remoteJid": jid,
                "profilePicUrl": stored_url("/account", future_oe_days(5)),
            }]))
        } else {
            EvoReply::ok(json!([]))
        }
    });
    env.evo
        .set_profile(|_| EvoReply::ok(json!({"profilePictureUrl": null})));
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let server = HttpServer::start_serve(state.clone()).await;
    server.wait_until_up().await;
    let event = inbound_text(&peer_jid, None, "MSG-AVA-DEVICE", "typed", true);
    let (status, body) = server.post_webhook(env.org, event).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device");
    wait_for("account ready and contact absent", || {
        state.metrics.avatars.refresh_ready.value() == 1
            && state.metrics.avatars.refresh_absent.value() == 1
    })
    .await;
    let account = avatar_row(&env, "account", ACCOUNT_PHONE).expect("account row");
    assert_eq!(account.state, "ready");
    assert_eq!(account.source.as_deref(), Some("stored"));
    assert_eq!(account.sha256.as_deref(), Some(sha256_hex(&jpeg).as_str()));
    let contact = avatar_row(&env, "contact", PEER).expect("contact row");
    assert_eq!(contact.state, "absent");
    let find = env.evo.find_requests();
    assert!(find.contains(&account_jid));
    assert!(find.contains(&peer_jid));
    server.stop().await;
}

#[tokio::test]
async fn queue_overflow_drops_and_counts_dropped_requests() {
    let env = Env::new("overflow").await;
    let state = env.build_state();
    for index in 0..avatar_sync::AVATAR_QUEUE_CAPACITY {
        let key = format!("5511000{index:06}");
        assert!(
            state
                .avatar_sync
                .request(env.org, env.integration, AvatarKind::Contact, key),
            "accepted request {index}"
        );
    }
    assert_eq!(state.metrics.avatars.queue_drops.value(), 0);
    assert!(!state.avatar_sync.request(
        env.org,
        env.integration,
        AvatarKind::Contact,
        format!("5511000{:06}", avatar_sync::AVATAR_QUEUE_CAPACITY)
    ));
    assert_eq!(state.metrics.avatars.queue_drops.value(), 1);
    assert!(!state.avatar_sync.request(
        env.org,
        env.integration,
        AvatarKind::Contact,
        format!("5511000{:06}", avatar_sync::AVATAR_QUEUE_CAPACITY + 1)
    ));
    assert_eq!(state.metrics.avatars.queue_drops.value(), 2);
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 0);
    assert!(env.evo.find_requests().is_empty());
    assert_eq!(avatar_sync::AVATAR_QUEUE_CAPACITY, 512);
    assert_eq!(avatar_sync::AVATAR_RECENT_WINDOW_MS, 10 * MINUTE);
}

#[tokio::test]
async fn recent_key_skips_without_reading_the_database() {
    let env = Env::new("recent-db").await;
    let state = env.build_state();
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    let reads_before = env.store.reads_done();
    assert!(
        !state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    assert_eq!(env.store.reads_done(), reads_before);
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);
    env.set_now(T0 + 10 * MINUTE);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    assert_eq!(env.store.reads_done(), reads_before);
}

#[tokio::test]
async fn batch_request_api_is_capped_at_fifty() {
    let env = Env::new("batch").await;
    let state = env.build_state();
    let batch: Vec<AvatarRequest> = (0..60)
        .map(|index| {
            AvatarRequest::new(
                env.org,
                env.integration,
                AvatarKind::Contact,
                format!("5511000{index:06}"),
            )
        })
        .collect();
    assert_eq!(state.avatar_sync.request_batch(&batch), 50);
    let fresh: Vec<AvatarRequest> = (100..160)
        .map(|index| {
            AvatarRequest::new(
                env.org,
                env.integration,
                AvatarKind::Contact,
                format!("5511000{index:06}"),
            )
        })
        .collect();
    assert_eq!(state.avatar_sync.request_many(fresh), 50);
    assert_eq!(avatar_sync::AVATAR_REQUEST_BATCH_LIMIT, 50);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_concurrent_requests_for_new_key_produce_single_refresh() {
    let env = Env::new("concurrent").await;
    env.conversation(PEER);
    let url = stored_url("/once", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    let mut tasks = Vec::new();
    for _ in 0..50 {
        let state = state.clone();
        let org = env.org;
        let integration = env.integration;
        tasks.push(tokio::spawn(async move {
            state
                .avatar_sync
                .request(org, integration, AvatarKind::Contact, PEER)
        }));
    }
    let mut accepted = 0;
    for task in tasks {
        if task.await.expect("request task") {
            accepted += 1;
        }
    }
    assert_eq!(accepted, 1);
    wait_for("single ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert!(env.evo.profile_requests().is_empty());
    assert_eq!(env.cdn.calls().len(), 1);
    assert_eq!(state.metrics.avatars.refresh_ready.value(), 1);
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 49);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lease_survives_restart_and_resumes_without_double_calls() {
    let env = Env::new("lease-restart").await;
    env.conversation(PEER);
    let url = stored_url("/lease", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let key = AvatarKey::contact(env.integration, PEER);
    assert!(env.store.avatars().claim(env.org, &key, T0).expect("claim"));
    let first = env.build_state();
    let first_worker = WorkerGuard::start(&first);
    assert!(
        first
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("lease skip", || {
        first.metrics.avatars.refresh_skipped.value() >= 1
    })
    .await;
    assert!(env.evo.find_requests().is_empty());
    assert!(env.cdn.calls().is_empty());
    assert_eq!(first.metrics.avatars.refresh_ready.value(), 0);
    drop(first_worker);
    drop(first);

    env.set_now(T0 + 61 * SECOND);
    let second = env.build_state();
    let _second_worker = WorkerGuard::start(&second);
    assert!(
        second
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("resumed ready", || {
        second.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert_eq!(env.cdn.calls().len(), 1);
    let row = avatar_row(&env, "contact", PEER).expect("row");
    assert_eq!(row.state, "ready");
    assert_eq!(row.lease_until, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hourly_sweep_hook_removes_expired_rows_and_orphan_files() {
    let env = Env::new("sweep").await;
    env.conversation(PEER);
    env.conversation(PEER_OTHER);
    let jpeg = fixture("tiny.jpg");
    let png = fixture("tiny.png");
    let url = stored_url("/shared", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let cdn_jpeg = jpeg.clone();
    let cdn_png = png.clone();
    env.cdn.set_handler(move |target| {
        if target.starts_with("/shared?") {
            CdnReply::ok(cdn_jpeg.clone())
        } else {
            CdnReply::ok(cdn_png.clone())
        }
    });
    let state = env.build_state();
    let worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("first ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    env.set_now(T0 + 2 * DAY);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER_OTHER)
    );
    wait_for("second ready", || {
        state.metrics.avatars.refresh_ready.value() == 2
    })
    .await;
    let shared_sha = avatar_row(&env, "contact", PEER)
        .expect("peer row")
        .sha256
        .expect("sha");
    let other_row = avatar_row(&env, "contact", PEER_OTHER).expect("other row");
    assert_eq!(other_row.sha256.as_deref(), Some(shared_sha.as_str()));
    let shared_file = avatar_file(&env, &shared_sha);
    assert!(shared_file.exists());
    let avatars = env.folder.join("data").join("avatars");
    let orphan = avatar::write(&avatars, env.org, &png).expect("writes orphan");
    let orphan_path = orphan.path.clone();
    let orphan_file = fs::OpenOptions::new()
        .write(true)
        .open(&orphan_path)
        .expect("opens orphan");
    orphan_file
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(3600))
        .expect("sets old mtime");
    drop(orphan_file);
    assert!(orphan_path.exists());
    drop(worker);

    env.set_now(T0 + 28 * DAY);
    let second_state = env.build_state();
    let _sweep_worker = WorkerGuard::start_with_interval(&second_state, Duration::from_millis(30));
    wait_for("sweep", || {
        avatar_row(&env, "contact", PEER).is_none() && !orphan_path.exists()
    })
    .await;
    assert!(avatar_row(&env, "contact", PEER_OTHER).is_some());
    assert!(shared_file.exists());
    assert!(!orphan_path.exists());
    assert_eq!(
        avatar_sync::AVATAR_SWEEP_INTERVAL,
        Duration::from_secs(3600)
    );
    assert_eq!(
        second_state.metrics.avatars.stored_bytes.value(),
        i64::try_from(jpeg.len()).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quota_evicts_lru_and_removes_only_unreferenced_files() {
    let env = Env::new("quota").await;
    env.conversation(PEER);
    env.conversation(PEER_OTHER);
    env.conversation(GROUP);
    env.conversation(LID);
    let jpeg = fixture("tiny.jpg");
    let png = fixture("tiny.png");
    let jpeg_sha = sha256_hex(&jpeg);
    let png_sha = sha256_hex(&png);
    let url_a = stored_url("/a", future_oe(&env, 5));
    let url_b = stored_url("/b", future_oe(&env, 5));
    let peer_other_jid = contact_jid(PEER_OTHER);
    env.evo.set_find(move |jid| {
        if jid == contact_jid(PEER) || jid == peer_other_jid {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url_a.clone()}]))
        } else if jid == LID {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url_b.clone()}]))
        } else {
            EvoReply::ok(json!([]))
        }
    });
    env.evo
        .set_profile(|_| EvoReply::ok(json!({"profilePictureUrl": null})));
    let cdn_jpeg = jpeg.clone();
    let cdn_png = png.clone();
    env.cdn.set_handler(move |target| {
        if target.starts_with("/a?") {
            CdnReply::ok(cdn_jpeg.clone())
        } else if target.starts_with("/b?") {
            CdnReply::ok(cdn_png.clone())
        } else {
            CdnReply::status(404)
        }
    });
    let state = env.build_state_with(|config| {
        config.avatars.per_org_entries = 2;
    });
    let _worker = WorkerGuard::start(&state);

    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("peer ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    env.set_now(T0 + SECOND);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER_OTHER)
    );
    wait_for("other ready", || {
        state.metrics.avatars.refresh_ready.value() == 2
    })
    .await;
    assert!(avatar_file(&env, &jpeg_sha).exists());

    env.set_now(T0 + 2 * SECOND);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, GROUP)
    );
    wait_for("absent eviction", || {
        state.metrics.avatars.refresh_absent.value() == 1
            && state.metrics.avatars.evictions.value() == 1
    })
    .await;
    assert!(avatar_row(&env, "contact", PEER).is_none());
    assert!(avatar_row(&env, "contact", PEER_OTHER).is_some());
    assert_eq!(
        avatar_row(&env, "contact", GROUP).expect("group row").state,
        "absent"
    );
    assert!(avatar_file(&env, &jpeg_sha).exists());
    assert_eq!(state.metrics.avatars.evictions.value(), 1);

    env.set_now(T0 + 3 * SECOND);
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, LID)
    );
    wait_for("ready eviction", || {
        state.metrics.avatars.refresh_ready.value() == 3
            && state.metrics.avatars.evictions.value() == 2
    })
    .await;
    assert!(avatar_row(&env, "contact", PEER_OTHER).is_none());
    assert_eq!(
        avatar_row(&env, "contact", LID)
            .expect("lid row")
            .sha256
            .as_deref(),
        Some(png_sha.as_str())
    );
    assert!(!avatar_file(&env, &jpeg_sha).exists());
    assert!(avatar_file(&env, &png_sha).exists());
    assert_eq!(
        state.metrics.avatars.stored_bytes.value(),
        i64::try_from(png.len()).unwrap()
    );
    assert_eq!(avatar_count(&env), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn evolution_operation_metrics_count_each_operation_and_retry_attempts() {
    let env = Env::new("operation-metrics").await;
    let registry = Registry::new();
    let metrics = BaseMetrics::register(&registry).expect("metrics");
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            env.evo.base.clone(),
            INSTANCE.to_owned(),
            Secret::new(EVO_KEY.to_owned()),
        )
        .expect("config")
        .with_metrics(metrics.clone()),
    )
    .expect("client");
    let phone_jid = contact_jid(PEER);
    client.create_instance().await.expect("create");
    client
        .create_instance_with_number(Some(PEER))
        .await
        .expect("create with number");
    client.apply_instance_settings().await.expect("settings");
    assert_eq!(client.owner_phone().await, None);
    client.list_instances().await.expect("list");
    client.connect(None).await.expect("connect");
    assert_eq!(
        client.connection_state().await.expect("connection state"),
        "open"
    );
    client.disconnect().await.expect("disconnect");
    client.delete().await.expect("delete");
    client
        .set_webhook("https://example.test/hook", &["MESSAGES_UPSERT"], &[])
        .await
        .expect("set webhook");
    assert_eq!(client.send_text(PEER, "hi").await.expect("send text"), None);
    client
        .send_reaction(
            &ReactionKey {
                id: "MSG-1".to_owned(),
                remote_jid: phone_jid.clone(),
                from_me: false,
            },
            None,
            "ok",
        )
        .await
        .expect("reaction");
    client
        .find_reactions(&phone_jid, 1, 2, 1)
        .await
        .expect("find reactions");
    assert_eq!(
        client
            .send_attachment(PEER, b"hi", "text/plain", "a.txt", None)
            .await
            .expect("attachment"),
        None
    );
    client.send_presence(PEER, true).await.expect("presence");
    let downloaded = client
        .download_attachment(
            "MSG-1",
            &json!({"key": {"id": "MSG-1"}, "message": {}}),
            ATTACHMENT_CAP,
        )
        .await
        .expect("download");
    assert_eq!(downloaded.bytes, b"hi");
    assert_eq!(
        client
            .find_contact_picture(&phone_jid)
            .await
            .expect("find picture"),
        None
    );
    assert_eq!(
        client
            .profile_picture_url(&phone_jid)
            .await
            .expect("profile picture"),
        None
    );
    let operations = &metrics.evolution_operations;
    assert_eq!(metrics.evolution_calls.value(), 18);
    assert_eq!(metrics.evolution_errors.value(), 0);
    assert_eq!(operations.create_instance.value(), 1);
    assert_eq!(operations.create_instance_with_number.value(), 1);
    assert_eq!(operations.apply_instance_settings.value(), 1);
    assert_eq!(operations.owner_phone.value(), 1);
    assert_eq!(operations.connect.value(), 1);
    assert_eq!(operations.connection_state.value(), 1);
    assert_eq!(operations.list_instances.value(), 1);
    assert_eq!(operations.disconnect.value(), 1);
    assert_eq!(operations.delete_instance.value(), 1);
    assert_eq!(operations.set_webhook.value(), 1);
    assert_eq!(operations.send_text.value(), 1);
    assert_eq!(operations.send_reaction.value(), 1);
    assert_eq!(operations.find_reactions.value(), 1);
    assert_eq!(operations.send_attachment.value(), 1);
    assert_eq!(operations.send_presence.value(), 1);
    assert_eq!(operations.download_attachment.value(), 1);
    assert_eq!(operations.find_contact_picture.value(), 1);
    assert_eq!(operations.profile_picture_url.value(), 1);

    let retry_registry = Registry::new();
    let retry_metrics = BaseMetrics::register(&retry_registry).expect("metrics");
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_connection = Arc::clone(&attempts);
    env.evo.set_connection(move |_| {
        if attempts_for_connection.fetch_add(1, Ordering::SeqCst) == 0 {
            EvoReply::status(500)
        } else {
            EvoReply::ok(json!({"instance": {"state": "open"}}))
        }
    });
    let retry_client = EvolutionClient::new(
        ConfigEvolution::new(
            env.evo.base.clone(),
            INSTANCE.to_owned(),
            Secret::new(EVO_KEY.to_owned()),
        )
        .expect("config")
        .with_metrics(retry_metrics.clone()),
    )
    .expect("client");
    assert_eq!(
        retry_client
            .connection_state()
            .await
            .expect("retry connection"),
        "open"
    );
    assert_eq!(retry_metrics.evolution_calls.value(), 2);
    assert_eq!(retry_metrics.evolution_errors.value(), 1);
    assert_eq!(
        retry_metrics.evolution_operations.connection_state.value(),
        2
    );
    assert_eq!(
        retry_metrics
            .evolution_operations
            .find_contact_picture
            .value(),
        0
    );
    env.evo.set_find(|_| EvoReply::status(500));
    retry_client
        .find_contact_picture(&phone_jid)
        .await
        .expect_err("http 500");
    assert_eq!(retry_metrics.evolution_calls.value(), 3);
    assert_eq!(retry_metrics.evolution_errors.value(), 2);
    assert_eq!(
        retry_metrics
            .evolution_operations
            .find_contact_picture
            .value(),
        1
    );
    assert_eq!(
        retry_metrics
            .evolution_operations
            .profile_picture_url
            .value(),
        0
    );
}

#[tokio::test]
async fn require_https_false_logs_the_startup_warning() {
    let env = Env::new("startup-warning").await;
    let _state = env.build_state_with(|config| {
        config.avatars.require_https = false;
    });
    let text = log_text();
    assert!(
        text.contains("avatars.require_https is false: avatar downloads may use plain HTTP"),
        "missing warning in logs: {text}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn webhook_returns_before_external_calls_and_keeps_latency() {
    let env = Env::new("latency").await;
    let slow_url = stored_url("/slow", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": slow_url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn
        .set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()).with_delay(5000));
    let state = env.build_state();
    let server = HttpServer::start_router(state.clone()).await;
    let peer_jid = contact_jid(PEER);
    let first = inbound_text(&peer_jid, None, "MSG-LAT-BASE", "hello", false);
    let (status, _) = server.post_webhook(env.org, first).await;
    assert_eq!(status, StatusCode::OK);
    assert!(env.evo.find_requests().is_empty());
    assert!(env.evo.profile_requests().is_empty());
    assert!(env.cdn.calls().is_empty());
    let _worker = WorkerGuard::start(&state);
    wait_for("slow cdn started", || env.cdn.calls().len() == 1).await;
    let mut timings = Vec::with_capacity(100);
    for index in 0..100 {
        let started = Instant::now();
        let event = inbound_text(&peer_jid, None, &format!("MSG-LAT-{index}"), "hello", false);
        let (status, _) = server.post_webhook(env.org, event).await;
        assert_eq!(status, StatusCode::OK);
        timings.push(started.elapsed());
    }
    timings.sort();
    let p95 = timings[94];
    eprintln!("webhook p95 latency: {p95:?}");
    assert!(p95 < Duration::from_millis(200), "p95 {p95:?}");
    assert_eq!(env.evo.find_requests().len(), 1);
    assert_eq!(env.cdn.calls().len(), 1);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn contact_without_conversation_fetches_avatar_through_the_list_queue() {
    let env = Env::new("contact-without-conversation").await;
    store_contact(&env, PEER, "List Contact");
    let url = stored_url("/list-contact", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    assert!(
        state
            .avatar_sync
            .request_list(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    wait_for("contact avatar ready", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    assert_eq!(env.evo.find_requests(), [contact_jid(PEER)]);
    assert_eq!(env.cdn.calls().len(), 1);
    let row = avatar_row(&env, "contact", PEER).expect("contact row");
    assert_eq!(row.state, "ready");
    assert_eq!(row.source.as_deref(), Some("stored"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sweep_keeps_avatars_of_existing_contacts_and_removes_missing_ones() {
    let env = Env::new("sweep-contacts").await;
    env.conversation(PEER);
    store_contact(&env, PEER_OTHER, "Existing Contact");
    let missing = "5511000000009";
    let state = env.build_state();
    let ages = AvatarAges::default();
    let sha_conversation = "a".repeat(64);
    let sha_contact = "b".repeat(64);
    let sha_missing = "c".repeat(64);
    env.store
        .avatars()
        .record_ready(
            env.org,
            &AvatarKey::contact(env.integration, PEER),
            &ready_image(&sha_conversation),
            ages,
            T0,
        )
        .expect("conversation avatar");
    env.store
        .avatars()
        .record_ready(
            env.org,
            &AvatarKey::contact(env.integration, PEER_OTHER),
            &ready_image(&sha_contact),
            ages,
            T0,
        )
        .expect("contact avatar");
    env.store
        .avatars()
        .record_ready(
            env.org,
            &AvatarKey::contact(env.integration, missing),
            &ready_image(&sha_missing),
            ages,
            T0,
        )
        .expect("missing avatar");
    env.set_now(T0 + DAY);
    let report = avatar_sync::sweep_once(&state).expect("sweep");
    assert_eq!(report.entries.without_conversation, 1);
    assert_eq!(report.entries.vanished_integrations, 0);
    assert!(avatar_row(&env, "contact", PEER).is_some());
    assert!(avatar_row(&env, "contact", PEER_OTHER).is_some());
    assert!(avatar_row(&env, "contact", missing).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn conversation_requests_are_processed_before_list_requests() {
    let env = Env::new("queue-priority").await;
    env.conversation(PEER);
    store_contact(&env, PEER_OTHER, "List Contact");
    let url = stored_url("/priority", future_oe(&env, 5));
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let jpeg = fixture("tiny.jpg");
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state_with(|config| {
        config.avatars.concurrency = 1;
    });
    assert!(state.avatar_sync.request_list(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER_OTHER
    ));
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Contact, PEER)
    );
    let _worker = WorkerGuard::start(&state);
    wait_for("both avatars ready", || {
        avatar_row(&env, "contact", PEER).is_some_and(|row| row.state == "ready")
            && avatar_row(&env, "contact", PEER_OTHER).is_some_and(|row| row.state == "ready")
    })
    .await;
    assert_eq!(
        env.evo.find_requests(),
        [contact_jid(PEER), contact_jid(PEER_OTHER)]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn logs_never_carry_identifiers_urls_signatures_names_or_hashes() {
    let env = Env::new("logs-leak").await;
    let jpeg = fixture("tiny.jpg");
    let png = fixture("tiny.png");
    let jpeg_sha = sha256_hex(&jpeg);
    let png_sha = sha256_hex(&png);
    let canary_name = "CANARY-FIXTURE-NAME-AVA04";
    let stored = stored_url("/leak", future_oe(&env, 5));
    let secret_signature = "SECRET-FIXTURE-SIGNATURE-AVA04";
    let failure_url = format!("https://{CDN_HOST}/secret-path?oe=0&sig={secret_signature}");
    env.evo.set_find(move |jid| {
        if jid == contact_jid(PEER) {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": stored.clone()}]))
        } else {
            EvoReply {
                status: 500,
                body: json!({
                    "message": format!(
                        "failed for {jid} at {failure_url} using {canary_name} {SIGNATURE}"
                    )
                }),
                delay_ms: 0,
            }
        }
    });
    env.evo
        .set_profile(|_| EvoReply::ok(json!({"profilePictureUrl": null})));
    let cdn_jpeg = jpeg.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_jpeg.clone()));
    let state = env.build_state();
    let server = HttpServer::start_serve(state.clone()).await;
    server.wait_until_up().await;
    let mut first = inbound_text(&contact_jid(PEER), None, "MSG-LEAK-1", "hello", false);
    first["data"]["pushName"] = json!(canary_name);
    let (status, _) = server.post_webhook(env.org, first).await;
    assert_eq!(status, StatusCode::OK);
    wait_for("ready", || state.metrics.avatars.refresh_ready.value() == 1).await;
    let second = inbound_text(&contact_jid(PEER_OTHER), None, "MSG-LEAK-2", "hello", false);
    let (status, _) = server.post_webhook(env.org, second).await;
    assert_eq!(status, StatusCode::OK);
    wait_for("failed", || {
        state.metrics.avatars.refresh_failed.value() == 1
    })
    .await;
    assert!(
        state
            .avatar_sync
            .request(env.org, env.integration, AvatarKind::Account, "")
    );
    wait_for("account failed", || {
        state.metrics.avatars.refresh_failed.value() == 2
    })
    .await;
    server.stop().await;
    let text = log_text();
    for forbidden in [
        PEER,
        PEER_OTHER,
        LID,
        GROUP,
        "whatsapp.net",
        SIGNATURE,
        secret_signature,
        canary_name,
        jpeg_sha.as_str(),
        png_sha.as_str(),
        "secret-path",
    ] {
        assert!(!text.contains(forbidden), "log leaked {forbidden}: {text}");
    }
    assert!(text.contains("avatar refresh finished"));
    assert_eq!(
        avatar_row(&env, "contact", PEER).expect("row").state,
        "ready"
    );
    assert_eq!(
        avatar_row(&env, "contact", PEER_OTHER).expect("row").state,
        "failed"
    );
}
