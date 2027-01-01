use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_files::avatar;
use poph_server::ServerState;
use poph_server::avatar_sync;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::{
    AddressBookName, AvatarAges, AvatarImage, AvatarKey, AvatarSource, ContactAccess,
    ContactListFilter, ContactObservation, IntegrationOwner, NewAgent, NewOrg, ObservationSource,
    Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, HarnessConfig, IntegrationId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const T0: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const EVO_KEY: &str = "chave-evo-ctt10-ficticia";
const WEBHOOK_SECRET: &str = "segredo-webhook-ctt10";
const CDN_HOST: &str = "pps.whatsapp.net";
const SIGNATURE: &str = "signature-ctt10";
const OWN_PHONE: &str = "5511000000001";

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-evolution/tests/fixtures/avatars")
        .join(name);
    fs::read(path).expect("avatar fixture")
}

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Signer {
    key: EncodingKey,
    kid: String,
    public: String,
}

impl Signer {
    fn new(kid: &str) -> Self {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).expect("keypair");
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519 pair");
        Self {
            key: EncodingKey::from_ed_der(document.as_ref()),
            kid: kid.to_owned(),
            public: URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
        }
    }

    fn jwks_document(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "keys": [{
                "kty": "OKP",
                "crv": "Ed25519",
                "alg": "EdDSA",
                "kid": self.kid,
                "x": self.public,
            }]
        }))
        .expect("jwks")
    }

    fn token(&self, subject: &str, tenant: &str, roles: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": tenant,
            "roles": roles,
            "scope": [],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
        });
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn external_config(jwks_file: PathBuf) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("manager".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
            ("owner".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

#[derive(Clone)]
struct Call {
    path: String,
    body: Value,
}

#[derive(Clone)]
struct Reply {
    status: u16,
    body: Value,
    delay_ms: u64,
}

impl Reply {
    fn ok(body: Value) -> Self {
        Self {
            status: 200,
            body,
            delay_ms: 0,
        }
    }

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

type EvoHandler = Arc<dyn Fn(&str, &Value) -> Reply + Send + Sync>;

#[derive(Clone)]
struct FakeEvolution {
    base: String,
    calls: Arc<Mutex<Vec<Call>>>,
    handler: Arc<Mutex<EvoHandler>>,
}

impl FakeEvolution {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral evolution port");
        let address = listener.local_addr().expect("address");
        let fake = Self {
            base: format!("http://{address}"),
            calls: Arc::new(Mutex::new(Vec::new())),
            handler: Arc::new(Mutex::new(Arc::new(|_, _| Reply::ok(json!({}))))),
        };
        let router = Router::new()
            .fallback(handle_evolution)
            .with_state(fake.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        fake
    }

    fn set_handler(&self, handler: impl Fn(&str, &Value) -> Reply + Send + Sync + 'static) {
        *self.handler.lock().unwrap() = Arc::new(handler);
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn status_calls(&self) -> usize {
        self.calls()
            .iter()
            .filter(|call| call.path.starts_with("/chat/fetchProfile/"))
            .count()
    }

    fn profile_instances(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter(|call| call.path.starts_with("/chat/fetchProfile/"))
            .map(|call| call.path.rsplit('/').next().unwrap_or_default().to_owned())
            .collect()
    }

    fn find_requests(&self) -> Vec<String> {
        self.calls()
            .iter()
            .filter(|call| call.path.contains("findContacts"))
            .filter_map(|call| call.body["where"]["remoteJid"].as_str().map(str::to_owned))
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
    evo.calls.lock().unwrap().push(Call {
        path: path.clone(),
        body: body.clone(),
    });
    let reply = {
        let handler = evo.handler.lock().unwrap().clone();
        handler(&path, &body)
    };
    if reply.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
    }
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, axum::Json(reply.body)).into_response()
}

#[derive(Clone)]
struct FakeCdn {
    base: String,
    calls: Arc<Mutex<Vec<String>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl FakeCdn {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral cdn port");
        let address = listener.local_addr().expect("address");
        let fake = Self {
            base: format!("http://{address}"),
            calls: Arc::new(Mutex::new(Vec::new())),
            bytes: Arc::new(Mutex::new(fixture("tiny.jpg"))),
        };
        let router = Router::new().fallback(handle_cdn).with_state(fake.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        fake
    }

    fn set_bytes(&self, bytes: Vec<u8>) {
        *self.bytes.lock().unwrap() = bytes;
    }
}

async fn handle_cdn(State(cdn): State<FakeCdn>, uri: axum::http::Uri) -> Response {
    cdn.calls.lock().unwrap().push(
        uri.path_and_query()
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default(),
    );
    let bytes = cdn.bytes.lock().unwrap().clone();
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    response.headers_mut().insert(
        CONTENT_TYPE,
        axum::http::HeaderValue::from_static("image/jpeg"),
    );
    response
}

#[derive(Clone)]
struct ChannelSpec {
    integration: IntegrationId,
    instance: String,
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    clock: Arc<AtomicI64>,
    signer: Signer,
    config: HarnessConfig,
    evo: FakeEvolution,
    cdn: FakeCdn,
    org: OrgId,
    agent: AgentId,
}

static NEXT_SCENARIO: AtomicUsize = AtomicUsize::new(0);

impl Scenario {
    async fn new(label: &str) -> Self {
        let index = NEXT_SCENARIO.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "poph-contact-profile-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.validate().expect("valid config");
        let clock = Arc::new(AtomicI64::new(T0));
        let clock_for_store = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens store")
                .with_clock(Arc::new(move || clock_for_store.load(Ordering::SeqCst))),
        );
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {label}"),
                    slug: format!("org-{label}-{index}"),
                    config_json: String::new(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Ana".to_owned(),
                    slug: format!("agent-{label}-{index}"),
                    ..NewAgent::default()
                },
            )
            .expect("agent")
            .id;
        let evo = FakeEvolution::start().await;
        let cdn = FakeCdn::start().await;
        Self {
            dir,
            store,
            clock,
            signer,
            config,
            evo,
            cdn,
            org,
            agent,
        }
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn org_token(&self, label: &str) -> String {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(self.org), label, &hash)
            .expect("creates token");
        format!("poph_{}_{secret}", created.id)
    }

    fn channel(&self, owner: IntegrationOwner, instance: &str, phone: Option<&str>) -> ChannelSpec {
        let mut configuration = json!({ "evolution_instance_name": instance });
        if let Some(phone) = phone {
            configuration["phone"] = json!(phone);
        }
        let admin = self
            .store
            .create_org_integration(
                self.org,
                owner,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("channel");
        let integration: IntegrationId = admin.id.parse().expect("id");
        self.store
            .set_integration_connection_state(self.org, integration, "connected")
            .expect("connected");
        ChannelSpec {
            integration,
            instance: instance.to_owned(),
        }
    }

    fn agent_channel(&self, agent: AgentId, instance: &str, phone: Option<&str>) -> ChannelSpec {
        self.channel(IntegrationOwner::Agent(agent), instance, phone)
    }

    fn apply(
        &self,
        integration: IntegrationId,
        source: ObservationSource,
        phone: &str,
        name: &str,
        observed_at: i64,
    ) {
        self.store
            .contacts()
            .apply_observations(
                self.org,
                integration,
                &[ContactObservation {
                    external_key: phone.to_owned(),
                    phone: Some(phone.to_owned()),
                    alias: None,
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(name.to_owned()),
                    details: None,
                    source,
                    line_phone: None,
                    observed_at,
                }],
            )
            .expect("observation");
    }

    fn state(&self, channels: &[ChannelSpec]) -> ServerState {
        self.state_with(channels, |_| {})
    }

    fn state_with(
        &self,
        channels: &[ChannelSpec],
        mutate: impl FnOnce(&mut HarnessConfig),
    ) -> ServerState {
        let mut config = self.config.clone();
        mutate(&mut config);
        config.validate().expect("valid config");
        let declared: Vec<EvolutionChannel> = channels
            .iter()
            .map(|channel| {
                let client = EvolutionClient::new(
                    ConfigEvolution::new(
                        self.evo.base.clone(),
                        channel.instance.clone(),
                        Secret::new(EVO_KEY.to_owned()),
                    )
                    .expect("evolution config"),
                )
                .expect("client");
                EvolutionChannel {
                    org: self.org,
                    instance: channel.instance.clone(),
                    integration: channel.integration,
                    secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
                    client: Some(client),
                    attachment_limit: ATTACHMENT_CAP,
                }
            })
            .collect();
        let runtime = EvolutionRuntime::new(self.evo.base.clone(), Secret::new(EVO_KEY.to_owned()))
            .expect("runtime");
        ServerState::new(Arc::clone(&self.store), config)
            .expect("state")
            .with_evolution_channels(declared)
            .with_evolution_runtime(runtime)
            .with_avatar_cdn_base(self.cdn.base.clone())
    }

    fn channel_contact_id(&self, integration: IntegrationId, key: &str) -> String {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT id FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            params![self.org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("channel contact id")
    }

    fn org_contact_id(&self, integration: IntegrationId, key: &str) -> String {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT org_contact_id FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            params![self.org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("org contact id")
    }

    fn details_row(&self, integration: IntegrationId, key: &str) -> (String, Option<i64>) {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT details_json, details_at FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            params![self.org.to_string(), integration.to_string(), key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("details row")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Server {
    base: String,
    stop: Option<oneshot::Sender<()>>,
    join: JoinHandle<()>,
}

impl Server {
    async fn start(state: ServerState) -> Self {
        let app = poph_server::router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let (stop, signal) = oneshot::channel();
        let join = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            base,
            stop: Some(stop),
            join,
        }
    }

    async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.join.await;
    }
}

fn client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("client")
}

async fn call_json(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = client()
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json)
}

async fn call_bytes(
    base: &str,
    path: &str,
    token: &str,
    if_none_match: Option<&str>,
) -> (StatusCode, reqwest::header::HeaderMap, Vec<u8>) {
    let mut request = client().get(format!("{base}{path}")).bearer_auth(token);
    if let Some(value) = if_none_match {
        request = request.header("if-none-match", value);
    }
    let response = request.send().await.expect("request");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.expect("bytes").to_vec();
    (status, headers, bytes)
}

fn refresh_path(org: OrgId, contact_id: &str) -> String {
    format!("/admin/v1/orgs/{org}/contacts/{contact_id}/refresh")
}

fn avatar_path(org: OrgId, contact_id: &str) -> String {
    format!("/admin/v1/orgs/{org}/contacts/{contact_id}/avatar")
}

fn list_path(org: OrgId, query: &str) -> String {
    format!("/admin/v1/orgs/{org}/contacts?{query}")
}

fn detail_path(org: OrgId, contact_id: &str) -> String {
    format!("/admin/v1/orgs/{org}/contacts/{contact_id}")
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

fn future_oe(now: i64, days: i64) -> u64 {
    u64::try_from(now / 1000 + days * 86_400).unwrap_or(0)
}

fn contact_jid(phone: &str) -> String {
    format!("{phone}@s.whatsapp.net")
}

fn stored_url(now: i64, path: &str) -> String {
    format!(
        "https://{CDN_HOST}{path}?oe={:x}&sig={SIGNATURE}",
        future_oe(now, 5)
    )
}

fn profile_handler(
    profile: Value,
    delay_ms: u64,
) -> impl Fn(&str, &Value) -> Reply + Send + Sync + 'static {
    move |path, _| {
        if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(profile.clone()).with_delay(delay_ms)
        } else {
            Reply::ok(json!({}))
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_fetches_profile_sanitizes_details_and_caches_for_thirty_days() {
    let c = Scenario::new("refresh").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000101";
    c.apply(
        channel.integration,
        ObservationSource::Message,
        phone,
        "Profile Ana",
        T0,
    );
    let contact_id = c.org_contact_id(channel.integration, phone);
    let temporary_url = "https://cdn.example.test/temporary.jpg";
    c.evo.set_handler(profile_handler(
        json!({
            "wuid": "5511990000101@s.whatsapp.net",
            "name": "Example Shop",
            "numberExists": true,
            "picture": temporary_url,
            "status": "Available in fictional tests",
            "isBusiness": true,
            "email": "hello@example.test",
            "description": "<b>A fictional shop</b> <script>alert(1)</script>",
            "website": "https://example.test",
            "unknownField": "drop me"
        }),
        0,
    ));
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);

    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &contact_id),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], json!(contact_id));
    assert_eq!(body["name"], json!("Example Shop"));
    assert_eq!(body["details"]["version"], json!(1));
    assert_eq!(
        body["details"]["about"],
        json!("Available in fictional tests")
    );
    assert_eq!(
        body["details"]["business"]["email"],
        json!("hello@example.test")
    );
    assert_eq!(
        body["details"]["business"]["description"],
        json!("A fictional shop")
    );
    assert_eq!(
        body["details"]["business"]["website"],
        json!(["https://example.test"])
    );
    assert_eq!(body["details_at"], json!(T0));
    let serialized = body["details"].to_string();
    assert!(!serialized.contains("temporary"));
    assert!(!serialized.contains("profilePicUrl"));
    assert!(!serialized.contains("unknownField"));
    assert!(!serialized.contains("<"));
    assert_eq!(c.evo.status_calls(), 1);
    assert_eq!(c.evo.profile_instances(), vec!["loja"]);

    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.evo.status_calls(), 1);

    let (status, body) = call_json(
        &server.base,
        Method::GET,
        &detail_path(c.org, &contact_id),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["details"]["about"],
        json!("Available in fictional tests")
    );
    assert_eq!(c.evo.status_calls(), 1);

    c.set_now(T0 + 29 * DAY);
    let (status, _) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(c.evo.status_calls(), 1);

    c.set_now(T0 + 30 * DAY);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.evo.status_calls(), 2);
    assert_eq!(body["details_at"], json!(T0 + 30 * DAY));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_handles_empty_long_and_hostile_profiles() {
    let c = Scenario::new("profile-shapes").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let empty_phone = "5511990000102";
    let long_phone = "5511990000103";
    c.apply(
        channel.integration,
        ObservationSource::Message,
        empty_phone,
        "Empty Contact",
        T0,
    );
    c.apply(
        channel.integration,
        ObservationSource::Message,
        long_phone,
        "Long Contact",
        T0,
    );
    let empty_id = c.org_contact_id(channel.integration, empty_phone);
    let long_id = c.org_contact_id(channel.integration, long_phone);
    c.evo.set_handler(move |path, body| {
        if !path.starts_with("/chat/fetchProfile/") {
            return Reply::ok(json!({}));
        }
        let text = body.to_string();
        if text.contains(long_phone) {
            Reply::ok(json!({
                "wuid": format!("{long_phone}@s.whatsapp.net"),
                "name": "Long Contact",
                "numberExists": true,
                "picture": null,
                "status": format!("<p>{}</p>", "a".repeat(1200)),
                "isBusiness": true,
                "description": format!("<div>{}</div>", "b".repeat(1500)),
                "email": "e".repeat(400),
                "website": "https://one.example.test"
            }))
        } else {
            Reply::ok(json!({
                "wuid": format!("{empty_phone}@s.whatsapp.net"),
                "name": null,
                "numberExists": true,
                "picture": null,
                "status": null,
                "isBusiness": false,
                "email": null,
                "description": null,
                "website": null
            }))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);

    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &empty_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["details"].is_null());
    let (stored, stored_at) = c.details_row(channel.integration, empty_phone);
    assert_eq!(stored, "{\"version\":1}");
    assert_eq!(stored_at, Some(T0));
    let (status, _) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &empty_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(c.evo.status_calls(), 1);

    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &long_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let details = &body["details"];
    assert_eq!(
        details["about"].as_str().expect("about").chars().count(),
        700
    );
    assert_eq!(
        details["business"]["description"]
            .as_str()
            .expect("description")
            .chars()
            .count(),
        1000
    );
    assert_eq!(
        details["business"]["email"]
            .as_str()
            .expect("email")
            .chars()
            .count(),
        254
    );
    assert_eq!(
        details["business"]["website"],
        json!(["https://one.example.test"])
    );
    assert!(serde_json::to_vec(details).expect("bytes").len() <= 8 * 1024);
    let serialized = details.to_string();
    assert!(!serialized.contains("<p>"));
    assert!(!serialized.contains("<div>"));
    assert!(!serialized.contains("<i>"));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refresh_enforces_six_per_minute_and_uses_latest_connected_channel() {
    let c = Scenario::new("limits-channel").await;
    let support = c.agent_channel(c.agent, "support-line", Some(OWN_PHONE));
    let sales = c.agent_channel(c.agent, "sales-line", Some(OWN_PHONE));
    let mut contacts = Vec::new();
    for index in 0..7 {
        let phone = format!("55119900002{index:02}");
        c.apply(
            support.integration,
            ObservationSource::Message,
            &phone,
            &format!("Contact {index}"),
            T0 + index as i64,
        );
        contacts.push(phone);
    }
    let shared_phone = "5511990000300";
    c.apply(
        support.integration,
        ObservationSource::Message,
        shared_phone,
        "Shared Support",
        T0 + 1_000,
    );
    c.apply(
        sales.integration,
        ObservationSource::Message,
        shared_phone,
        "Shared Sales",
        T0 + 2_000,
    );
    let org_shared = c.org_contact_id(sales.integration, shared_phone);
    c.evo.set_handler(|path, body| {
        if !path.starts_with("/chat/fetchProfile/") {
            return Reply::ok(json!({}));
        }
        let about = if path.contains("sales-line") {
            "Sales profile"
        } else if path.contains("support-line") {
            "Support profile"
        } else {
            "Contact profile"
        };
        let number = body["number"].as_str().unwrap_or("x");
        Reply::ok(json!({
            "wuid": format!("{number}@s.whatsapp.net"),
            "name": "Fictional Contact",
            "numberExists": true,
            "picture": null,
            "status": about,
            "isBusiness": true,
            "email": format!("{number}@example.test"),
            "description": null,
            "website": null
        }))
    });
    let state = c.state(&[support.clone(), sales.clone()]);
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);

    for (index, phone) in contacts.iter().enumerate() {
        let contact_id = c.org_contact_id(support.integration, phone);
        let (status, body) = call_json(
            &server.base,
            Method::POST,
            &refresh_path(c.org, &contact_id),
            &manager,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{index}: {body}");
    }
    assert_eq!(c.evo.status_calls(), 6);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &c.org_contact_id(support.integration, &contacts[6])),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.evo.status_calls(), 6);

    c.set_now(T0 + MINUTE);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &c.org_contact_id(support.integration, &contacts[6])),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(c.evo.status_calls(), 7);

    c.set_now(T0 + 2 * MINUTE);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &org_shared),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["details"]["about"], json!("Sales profile"));

    c.store
        .set_integration_connection_state(c.org, sales.integration, "disconnected")
        .expect("disconnect");
    c.set_now(T0 + 2 * MINUTE + 31 * DAY);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &org_shared),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["details"]["about"], json!("Support profile"));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_identical_refreshes_make_one_profile_call() {
    let c = Scenario::new("single-flight").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000401";
    c.apply(
        channel.integration,
        ObservationSource::Message,
        phone,
        "Concurrent Ana",
        T0,
    );
    let contact_id = c.org_contact_id(channel.integration, phone);
    c.evo.set_handler(profile_handler(
        json!({
            "wuid": "5511990000401@s.whatsapp.net",
            "name": "Concurrent Ana",
            "numberExists": true,
            "picture": null,
            "status": "Concurrent note",
            "isBusiness": true,
            "email": "concurrent@example.test"
        }),
        200,
    ));
    let state = c.state(&[channel]);
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let path = refresh_path(c.org, &contact_id);
    let first = call_json(&server.base, Method::POST, &path, &manager, None);
    let second = call_json(&server.base, Method::POST, &path, &manager, None);
    let ((first_status, first_body), (second_status, second_body)) = tokio::join!(first, second);
    assert_eq!(first_status, StatusCode::OK, "{first_body}");
    assert_eq!(second_status, StatusCode::OK, "{second_body}");
    assert_eq!(first_body["details"]["about"], json!("Concurrent note"));
    assert_eq!(second_body["details"]["about"], json!("Concurrent note"));
    assert_eq!(c.evo.status_calls(), 1);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn personal_line_contact_is_hidden_from_other_roles_and_owner_sees_avatar() {
    let c = Scenario::new("personal").await;
    let personal = c.channel(
        IntegrationOwner::Member("user:alice".to_owned()),
        "alice-line",
        Some(OWN_PHONE),
    );
    let company = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let personal_phone = "5511990000501";
    let company_phone = "5511990000502";
    c.apply(
        personal.integration,
        ObservationSource::Snapshot,
        personal_phone,
        "Personal Eve",
        T0,
    );
    c.apply(
        company.integration,
        ObservationSource::Message,
        company_phone,
        "Company Bob",
        T0,
    );
    let personal_contact = c.channel_contact_id(personal.integration, personal_phone);
    let company_contact = c.channel_contact_id(company.integration, company_phone);
    let jpeg = fixture("tiny.jpg");
    let folder = c.config.avatars_folder();
    let written = avatar::write(&folder, c.org, &jpeg).expect("avatar write");
    let key = AvatarKey::contact(personal.integration, personal_phone);
    c.store
        .avatars()
        .record_ready(
            c.org,
            &key,
            &AvatarImage {
                sha256: &written.sha256,
                mime: "image/jpeg",
                size_bytes: jpeg.len() as u64,
                width: 1,
                height: 1,
                source: AvatarSource::Stored,
            },
            AvatarAges::default(),
            T0,
        )
        .expect("ready avatar");
    c.evo.set_handler(profile_handler(
        json!({
            "wuid": format!("{personal_phone}@s.whatsapp.net"),
            "name": "Personal Eve",
            "numberExists": true,
            "picture": null,
            "status": "Personal note",
            "isBusiness": true,
            "email": "eve@example.test"
        }),
        0,
    ));
    let personal_integration = personal.integration;
    let state = c.state(&[personal.clone(), company]);
    let server = Server::start(state).await;
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let admin_token = c.org_token("console");

    let (status, _) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &personal_contact),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers, bytes) = call_bytes(
        &server.base,
        &avatar_path(c.org, &personal_contact),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, jpeg);
    assert!(headers.get(CONTENT_TYPE).is_some());

    for (label, token) in [
        ("bob", bob.as_str()),
        ("manager", manager.as_str()),
        ("admin", admin_token.as_str()),
    ] {
        let (status, body) = call_json(
            &server.base,
            Method::POST,
            &refresh_path(c.org, &personal_contact),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label}: {body}");
        assert_eq!(body["code"], json!("not_found"), "{label}: {body}");
        let (status, _, _) = call_bytes(
            &server.base,
            &avatar_path(c.org, &personal_contact),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label}");
        let (status, body) = call_json(
            &server.base,
            Method::GET,
            &detail_path(c.org, &personal_contact),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label}: {body}");
    }

    let (status, body) = call_json(
        &server.base,
        Method::GET,
        &list_path(c.org, &format!("integration_id={}", personal_integration)),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    for token in [bob.as_str(), manager.as_str(), admin_token.as_str()] {
        let (status, _) = call_json(
            &server.base,
            Method::GET,
            &list_path(c.org, &format!("integration_id={}", personal_integration)),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    let (status, _) = call_json(
        &server.base,
        Method::GET,
        &detail_path(c.org, &company_contact),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);
    let (status, _) = call_json(
        &server.base,
        Method::POST,
        &refresh_path(c.org, &company_contact),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_requests_avatars_only_for_visible_rows_and_contact_route_serves_cached_bytes() {
    let c = Scenario::new("list-avatar").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let first_phone = "5511990000601";
    let second_phone = "5511990000602";
    c.apply(
        channel.integration,
        ObservationSource::Message,
        first_phone,
        "Aaa Contact",
        T0,
    );
    c.apply(
        channel.integration,
        ObservationSource::Message,
        second_phone,
        "Bbb Contact",
        T0 + 1,
    );
    let first_id = c.channel_contact_id(channel.integration, first_phone);
    let first_org_id = c.org_contact_id(channel.integration, first_phone);
    let second_id = c.channel_contact_id(channel.integration, second_phone);
    let jpeg = fixture("tiny.jpg");
    let url = stored_url(T0, "/list-avatar");
    let first_result_url = url.clone();
    let second_result_url = url.clone();
    c.cdn.set_bytes(jpeg.clone());
    c.evo.set_handler(move |path, body| {
        if path.contains("findContacts") {
            let jid = body["where"]["remoteJid"].as_str().unwrap_or_default();
            let picture = if jid == contact_jid(first_phone) {
                first_result_url.clone()
            } else if jid == contact_jid(second_phone) {
                second_result_url.clone()
            } else {
                return Reply::ok(json!([]));
            };
            Reply::ok(json!([{
                "remoteJid": jid,
                "profilePicUrl": picture
            }]))
        } else {
            Reply::ok(json!({}))
        }
    });
    c.set_now(T0);
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state.clone()).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);

    let (status, body) = call_json(
        &server.base,
        Method::GET,
        &list_path(
            c.org,
            &format!("integration_id={}&limit=1", channel.integration),
        ),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().expect("items").len(), 1);
    assert_eq!(body["items"][0]["id"], json!(first_id));
    assert!(c.evo.find_requests().is_empty());

    let worker = avatar_sync::start(&state).expect("starts avatar worker");
    wait_for("first contact avatar", || {
        c.store
            .avatars()
            .lookup(
                c.org,
                &AvatarKey::contact(channel.integration, first_phone),
                T0,
            )
            .expect("lookup")
            .entry
            .is_some()
    })
    .await;
    assert_eq!(c.evo.find_requests(), vec![contact_jid(first_phone)]);

    let (status, body) = call_json(
        &server.base,
        Method::GET,
        &detail_path(c.org, &first_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let version = body["avatar_version"].as_str().expect("version");
    assert!(!body.to_string().contains(CDN_HOST));

    let (status, headers, bytes) =
        call_bytes(&server.base, &avatar_path(c.org, &first_id), &manager, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, jpeg);
    assert_eq!(
        headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("image/jpeg")
    );
    assert_eq!(
        headers.get("etag").and_then(|v| v.to_str().ok()),
        Some(format!("\"{version}\"").as_str())
    );
    assert!(
        !headers
            .get("location")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .contains(CDN_HOST)
    );

    let (status, _, bytes) = call_bytes(
        &server.base,
        &avatar_path(c.org, &first_id),
        &manager,
        Some(&format!("\"{version}\"")),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(bytes.is_empty());

    let (status, _, _) = call_bytes(
        &server.base,
        &avatar_path(c.org, &first_org_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = call_bytes(
        &server.base,
        &avatar_path(c.org, &second_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    worker.abort();
    server.stop().await;
}

fn active_contact_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/active-contact")
}

fn active_contact_body(phone: &str, integration: IntegrationId) -> Value {
    json!({
        "target": { "kind": "phone", "phone": phone },
        "integration_id": integration.to_string(),
        "destination": { "kind": "personal" }
    })
}

fn number_check_reply(body: &Value) -> Reply {
    let numbers = body["numbers"].as_array().cloned().unwrap_or_default();
    let rows: Vec<Value> = numbers
        .iter()
        .filter_map(Value::as_str)
        .map(|number| {
            let digits: String = number.chars().filter(char::is_ascii_digit).collect();
            let jid = contact_jid(&digits);
            json!({ "jid": jid, "exists": true, "number": digits })
        })
        .collect();
    Reply::ok(Value::Array(rows))
}

fn contact_display_name(c: &Scenario, integration: IntegrationId, phone: &str) -> Option<String> {
    let list = c
        .store
        .contacts()
        .list(
            c.org,
            &ContactAccess::wide("user:manager1"),
            &ContactListFilter {
                integration_id: Some(integration),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .ok()?;
    list.items
        .into_iter()
        .find(|item| item.phone.as_deref() == Some(phone))
        .map(|item| item.name)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_contact_open_refreshes_profile_in_background_without_holding_response() {
    let c = Scenario::new("active-profile").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000801";
    let jid = contact_jid(phone);
    c.evo.set_handler(move |path, body| {
        if path.starts_with("/chat/whatsappNumbers/") {
            number_check_reply(body)
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(json!({
                "wuid": jid,
                "name": "Background Shop",
                "numberExists": true,
                "status": "Fictional profile",
                "email": "background@example.test"
            }))
            .with_delay(1400)
        } else {
            Reply::ok(json!([]))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);

    let started = Instant::now();
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body(phone, channel.integration)),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(
        elapsed < Duration::from_millis(900),
        "active contact waited for the profile: {elapsed:?}"
    );

    wait_for("background profile applied", || {
        contact_display_name(&c, channel.integration, phone).as_deref() == Some("Background Shop")
    })
    .await;
    assert_eq!(c.evo.status_calls(), 1);

    let (status, repeated) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body(phone, channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        c.evo.status_calls(),
        1,
        "a fresh profile is reused on a repeated open"
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_contact_open_keeps_saved_name_when_profile_names_arrive() {
    let c = Scenario::new("active-saved").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000802";
    let jid = contact_jid(phone);
    c.store
        .contacts()
        .apply_observations(
            c.org,
            channel.integration,
            &[ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Set("Saved Person".to_owned()),
                business_name: None,
                profile_name: None,
                details: None,
                source: ObservationSource::AddressBookEvent,
                line_phone: None,
                observed_at: T0,
            }],
        )
        .expect("applies the saved name");
    c.evo.set_handler(move |path, body| {
        if path.starts_with("/chat/whatsappNumbers/") {
            number_check_reply(body)
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(json!({
                "wuid": jid,
                "name": "Fictional Business",
                "numberExists": true,
                "status": "Fictional profile"
            }))
        } else {
            Reply::ok(json!([]))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body(phone, channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    wait_for("profile fetched", || c.evo.status_calls() >= 1).await;
    wait_for("saved name still shown", || {
        contact_display_name(&c, channel.integration, phone).as_deref() == Some("Saved Person")
    })
    .await;
    let contact_id = c.org_contact_id(channel.integration, phone);
    let (status, detail) = call_json(
        &server.base,
        Method::GET,
        &detail_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["name"], json!("Saved Person"));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_contact_profile_failure_and_rate_limit_keep_the_response_successful() {
    let c = Scenario::new("active-profile-failure").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    c.evo.set_handler(move |path, body| {
        if path.starts_with("/chat/whatsappNumbers/") {
            number_check_reply(body)
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply {
                status: 500,
                body: json!({ "error": "unavailable" }),
                delay_ms: 0,
            }
        } else {
            Reply::ok(json!([]))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body("+5511990000803", channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    wait_for("failed profile attempt", || c.evo.status_calls() >= 1).await;
    assert_eq!(c.evo.status_calls(), 1);
    assert_eq!(
        c.store
            .conversations()
            .list_filter(
                c.org,
                &poph_store::FilterConversations::default(),
                poph_store::Page::default(),
            )
            .expect("lists")
            .len(),
        1
    );
    for offset in 0_i64..5 {
        let phone = format!("+55119900008{}", 6 + offset);
        let (status, body) = call_json(
            &server.base,
            Method::POST,
            &active_contact_path(c.org),
            &manager,
            Some(active_contact_body(&phone, channel.integration)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    wait_for("profile attempts", || c.evo.status_calls() >= 6).await;
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body("+5511990000812", channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        c.evo.status_calls(),
        6,
        "the profile limit skips the next fetch without failing the request"
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_contact_photo_is_cached_before_the_customer_replies() {
    let c = Scenario::new("active-photo").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000804";
    let jid = contact_jid(phone);
    let jpeg = fixture("tiny.jpg");
    c.cdn.set_bytes(jpeg.clone());
    let handler_url = stored_url(T0, "/active-contact");
    c.evo.set_handler(move |path, body| {
        if path.starts_with("/chat/whatsappNumbers/") {
            number_check_reply(body)
        } else if path.contains("findContacts") {
            let remote = body["where"]["remoteJid"].as_str().unwrap_or_default();
            if remote == jid {
                Reply::ok(json!([{
                    "remoteJid": jid,
                    "profilePicUrl": handler_url
                }]))
            } else {
                Reply::ok(json!([]))
            }
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(json!({
                "wuid": jid,
                "name": null,
                "numberExists": true,
                "status": null
            }))
        } else {
            Reply::ok(json!([]))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let worker = avatar_sync::start(&state).expect("starts avatar worker");
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &manager,
        Some(active_contact_body(phone, channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let contact_id = c.org_contact_id(channel.integration, phone);
    wait_for("contact avatar cached", || {
        c.store
            .avatars()
            .lookup(c.org, &AvatarKey::contact(channel.integration, phone), T0)
            .expect("lookup")
            .entry
            .is_some()
    })
    .await;
    let (status, headers, bytes) = call_bytes(
        &server.base,
        &avatar_path(c.org, &contact_id),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, jpeg);
    assert_eq!(
        headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("image/jpeg")
    );
    worker.abort();
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_contact_profile_update_on_personal_line_reaches_only_the_owner() {
    let c = Scenario::new("active-personal-events").await;
    let channel = c.channel(
        IntegrationOwner::Member("user:alice".to_owned()),
        "alice-active",
        Some(OWN_PHONE),
    );
    let phone = "5511990000805";
    let jid = contact_jid(phone);
    c.evo.set_handler(move |path, body| {
        if path.starts_with("/chat/whatsappNumbers/") {
            number_check_reply(body)
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(json!({
                "wuid": jid,
                "name": "Private Shop",
                "numberExists": true,
                "status": "Fictional profile"
            }))
        } else {
            Reply::ok(json!([]))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let (status, body) = call_json(
        &server.base,
        Method::POST,
        &active_contact_path(c.org),
        &alice,
        Some(active_contact_body(phone, channel.integration)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    wait_for("personal profile applied", || {
        c.store
            .contacts()
            .sync_state(c.org, channel.integration)
            .map(|state| state.total > 0 || state.hidden > 0)
            .unwrap_or(false)
            || c.store
                .contacts()
                .list(
                    c.org,
                    &ContactAccess::wide("user:alice"),
                    &ContactListFilter {
                        integration_id: Some(channel.integration),
                        limit: 50,
                        ..ContactListFilter::default()
                    },
                )
                .map(|list| list.total > 0)
                .unwrap_or(false)
    })
    .await;
    wait_for("personal contacts.changed event", || {
        c.store
            .org_events()
            .list_visible_since_as(
                c.org,
                Some("user:alice"),
                Some("user:alice"),
                Some("user:alice"),
                None,
                500,
            )
            .map(|events| {
                events
                    .iter()
                    .any(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
            })
            .unwrap_or(false)
    })
    .await;
    let owner_events = c
        .store
        .org_events()
        .list_visible_since_as(
            c.org,
            Some("user:alice"),
            Some("user:alice"),
            Some("user:alice"),
            None,
            500,
        )
        .expect("owner events");
    assert!(
        owner_events
            .iter()
            .any(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
    );
    for (viewer, actor) in [(Some("user:bob"), "user:bob"), (None, "user:manager1")] {
        let events = c
            .store
            .org_events()
            .list_visible_since_as(c.org, viewer, Some(actor), Some(actor), None, 500)
            .expect("other events");
        assert!(
            events
                .iter()
                .all(|event| event.kind != poph_store::EVENT_CONTACTS_CHANGED),
            "personal contact event reached {actor}: {events:?}"
        );
    }
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_evolution_does_not_block_contact_list_or_avatar_listing() {
    let c = Scenario::new("slow").await;
    let channel = c.agent_channel(c.agent, "loja", Some(OWN_PHONE));
    let phone = "5511990000701";
    c.apply(
        channel.integration,
        ObservationSource::Message,
        phone,
        "Slow Contact",
        T0,
    );
    let contact_id = c.org_contact_id(channel.integration, phone);
    c.evo.set_handler(move |path, body| {
        if path.contains("findContacts") {
            let jid = body["where"]["remoteJid"].as_str().unwrap_or_default();
            Reply::ok(json!([{
                "remoteJid": jid,
                "profilePicUrl": stored_url(T0, "/slow")
            }]))
            .with_delay(800)
        } else if path.starts_with("/chat/fetchProfile/") {
            Reply::ok(json!({
                "wuid": format!("{phone}@s.whatsapp.net"),
                "name": "Slow Contact",
                "numberExists": true,
                "picture": null,
                "status": "Slow note",
                "isBusiness": true,
                "email": "slow@example.test"
            }))
            .with_delay(800)
        } else {
            Reply::ok(json!({}))
        }
    });
    let state = c.state(std::slice::from_ref(&channel));
    let server = Server::start(state).await;
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let refresh = tokio::spawn({
        let base = server.base.clone();
        let path = refresh_path(c.org, &contact_id);
        let token = manager.clone();
        async move { call_json(&base, Method::POST, &path, &token, None).await }
    });
    tokio::time::sleep(Duration::from_millis(120)).await;
    let started = Instant::now();
    let (status, body) = call_json(
        &server.base,
        Method::GET,
        &list_path(c.org, &format!("integration_id={}", channel.integration)),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "contact list waited for Evolution: {:?}",
        started.elapsed()
    );
    let (refresh_status, refresh_body) = refresh.await.expect("refresh task");
    assert_eq!(refresh_status, StatusCode::OK, "{refresh_body}");
    assert_eq!(refresh_body["details"]["about"], json!("Slow note"));
    server.stop().await;
}
