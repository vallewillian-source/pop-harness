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
use poph_files::blob::sha256_hex;
use poph_server::ServerState;
use poph_server::avatar_sync;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::{
    AvatarAges, AvatarImage, AvatarKey, AvatarKind, AvatarSource, EVENT_CONVERSATION_AVATAR,
    NewAgent, NewConversation, NewDepartment, NewOrg, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{
    AgentId, ConversationId, DepartmentId, HarnessConfig, IntegrationId, OrgId, Secret,
};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const T0: i64 = 1_797_288_000_000;
const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const PEER: &str = "5511000000000";
const PEER_MISSING: &str = "5511000000010";
const PEER_ABSENT: &str = "5511000000011";
const PEER_EXPIRED: &str = "5511000000012";
const PEER_FAILED: &str = "5511000000013";
const PEER_WEBP: &str = "5511000000014";
const PEER_SITE: &str = "5511000000015";
const PEER_HIDDEN: &str = "5511000000016";
const PEER_FOREIGN: &str = "5511000000017";
const PEER_SECOND: &str = "5511000000018";
const PEER_THIRD: &str = "5511000000019";
const PEER_FOURTH: &str = "5511000000020";
const ACCOUNT_PHONE: &str = "5511000000001";
const PHONE_B: &str = "5511000000002";
const PHONE_SITE: &str = "5511000000003";
const PHONE_FOREIGN: &str = "5511000000004";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const CDN_HOST: &str = "pps.whatsapp.net";
const SIGNATURE: &str = "signature-fixture-ava05";
const EVO_KEY: &str = "fictitious-evo-key-ava05";
const WEBHOOK_SECRET: &str = "webhook-secret-ava05";
const INSTANCE: &str = "loja";
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                   img-src 'self' data: blob: https:; media-src 'self' blob:; \
                   font-src 'self' data:; connect-src 'self'; \
                   worker-src 'self'; manifest-src 'self'; \
                   frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-evolution/tests/fixtures/avatars")
        .join(name);
    fs::read(path).expect("avatar fixture")
}

fn mime_of(name: &str) -> &'static str {
    match name {
        "tiny.png" => "image/png",
        "tiny.webp" => "image/webp",
        _ => "image/jpeg",
    }
}

fn stored_url_for(env: &Env, path: &str, days: i64) -> String {
    let oe = u64::try_from(env.now() / 1000 + days * 86_400).unwrap_or(0);
    format!("https://{CDN_HOST}{path}?oe={oe:x}&sig={SIGNATURE}")
}

fn contact_jid(phone: &str) -> String {
    format!("{phone}@s.whatsapp.net")
}

fn avatar_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/avatar")
}

fn conversations_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/conversations?limit=200")
}

fn conversation_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}")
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
            "sid": "sid-ava05",
            "amr": ["pwd"],
            "jti": "jti-ava05",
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
        ]),
        ..ExternalAuthConfig::default()
    }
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

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

type EvoHandler = Arc<dyn Fn(&str) -> EvoReply + Send + Sync>;

#[derive(Clone)]
struct FakeEvolution {
    base: String,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    find: Arc<Mutex<EvoHandler>>,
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

    fn find_requests(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|call| call.0.starts_with("/chat/findContacts/"))
            .map(|call| {
                call.1["where"]["remoteJid"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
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
    evo.calls.lock().unwrap().push((path.clone(), body.clone()));
    let reply = if path.starts_with("/chat/findContacts/") {
        let jid = body["where"]["remoteJid"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let handler = evo.find.lock().unwrap().clone();
        handler(&jid)
    } else if path.starts_with("/chat/fetchProfilePictureUrl/") {
        EvoReply::ok(json!({"profilePictureUrl": null}))
    } else if path.starts_with("/instance/connectionState/") {
        EvoReply::ok(json!({"instance": {"state": "open"}}))
    } else if path == "/instance/fetchInstances" {
        EvoReply::ok(json!([]))
    } else {
        EvoReply::ok(json!({}))
    };
    if reply.delay_ms > 0 {
        tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
    }
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, axum::Json(reply.body)).into_response()
}

#[derive(Clone)]
struct CdnReply {
    status: u16,
    body: Vec<u8>,
}

impl CdnReply {
    fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            body: body.into(),
        }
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
            handler: Arc::new(Mutex::new(Arc::new(|_| CdnReply {
                status: 404,
                body: Vec::new(),
            }))),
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
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut response = Response::new(Body::from(reply.body));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        axum::http::HeaderValue::from_static("image/jpeg"),
    );
    response
}

static NEXT_ENV: AtomicUsize = AtomicUsize::new(0);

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
    signer: Signer,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Env {
    async fn new(label: &str) -> Self {
        let index = NEXT_ENV.fetch_add(1, Ordering::SeqCst);
        let folder = std::env::temp_dir().join(format!(
            "poph-conversation-avatars-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let evo = FakeEvolution::start().await;
        let cdn = FakeCdn::start().await;
        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.validate().expect("valid configuration");
        let clock = Arc::new(AtomicI64::new(T0));
        let clock_for_store = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the store")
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
        let integration = create_integration(&store, org, agent, "whatsapp", ACCOUNT_PHONE);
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
            signer,
        }
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn external(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn org_token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("secret-{label}");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(secret.as_bytes(), &salt)
            .expect("argon2 hash")
            .to_string();
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn set_personal(&self, conversation: ConversationId, owner: &str) {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens database");
        connection
            .execute(
                "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
                params![owner, conversation.to_string()],
            )
            .expect("sets the personal owner");
    }

    fn new_org(&self, slug: &str, tenant: &str) -> (OrgId, AgentId) {
        let org = self
            .store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                Some(tenant.to_owned()),
            )
            .expect("creates the second org")
            .id;
        let agent = self
            .store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: format!("agent-{slug}"),
                    ..Default::default()
                },
            )
            .expect("creates the second agent")
            .id;
        (org, agent)
    }

    fn department(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn member(&self, org: OrgId, department: DepartmentId, actor: &str) {
        let connection = rusqlite::Connection::open(self.store.harness_path()).expect("opens");
        connection
            .execute(
                "INSERT INTO department_memberships (org_id, department_id, actor_id)
                 VALUES (?1, ?2, ?3)",
                params![org.to_string(), department.to_string(), actor],
            )
            .expect("adds the member");
    }

    fn integration(&self, org: OrgId, agent: AgentId, kind: &str, phone: &str) -> IntegrationId {
        create_integration(&self.store, org, agent, kind, phone)
    }

    fn conversation(&self, peer: &str) -> ConversationId {
        self.conversation_in(
            self.org,
            self.agent,
            Some(self.integration),
            "whatsapp",
            Some(peer),
            None,
        )
    }

    fn site_conversation(&self, reference: &str) -> ConversationId {
        self.store
            .site_chat()
            .create(self.org, self.agent, reference.to_owned())
            .expect("creates the site conversation")
            .0
    }

    fn conversation_with(
        &self,
        integration: Option<IntegrationId>,
        channel: &str,
        peer: Option<&str>,
        department: Option<DepartmentId>,
    ) -> ConversationId {
        self.conversation_in(self.org, self.agent, integration, channel, peer, department)
    }

    fn conversation_in(
        &self,
        org: OrgId,
        agent: AgentId,
        integration: Option<IntegrationId>,
        channel: &str,
        peer: Option<&str>,
        department: Option<DepartmentId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: integration,
                    channel: channel.to_owned(),
                    external_peer: peer.map(str::to_owned),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn record_ready(
        &self,
        org: OrgId,
        integration: IntegrationId,
        kind: AvatarKind,
        identity: &str,
        fixture_name: &str,
        at: i64,
    ) -> (String, Vec<u8>) {
        let bytes = fixture(fixture_name);
        let written = avatar::write(&self.config.avatars_folder(), org, &bytes).expect("writes");
        let sha = written.sha256;
        let image = AvatarImage {
            sha256: &sha,
            mime: mime_of(fixture_name),
            size_bytes: bytes.len() as u64,
            width: 1,
            height: 1,
            source: AvatarSource::Stored,
        };
        let key = match kind {
            AvatarKind::Contact => AvatarKey::contact(integration, identity.to_owned()),
            AvatarKind::Account => AvatarKey::account(integration, identity.to_owned()),
        };
        self.store
            .avatars()
            .record_ready(org, &key, &image, AvatarAges::default(), at)
            .expect("records the avatar");
        (sha[..16].to_owned(), bytes)
    }

    fn record_absent(
        &self,
        org: OrgId,
        integration: IntegrationId,
        kind: AvatarKind,
        identity: &str,
        at: i64,
    ) {
        let key = match kind {
            AvatarKind::Contact => AvatarKey::contact(integration, identity.to_owned()),
            AvatarKind::Account => AvatarKey::account(integration, identity.to_owned()),
        };
        self.store
            .avatars()
            .record_absent(org, &key, AvatarAges::default(), at)
            .expect("records absent");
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

fn create_integration(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    kind: &str,
    phone: &str,
) -> IntegrationId {
    let admin = store
        .create_integration_with_config(
            org,
            agent,
            kind.to_owned(),
            "active".to_owned(),
            json!({"phone": phone}),
            None,
        )
        .expect("creates the integration");
    let integration: IntegrationId = admin.id.parse().expect("integration id");
    store
        .set_integration_connection_state(org, integration, "connected")
        .expect("connects the integration");
    integration
}

struct WorkerGuard(JoinHandle<()>);

impl WorkerGuard {
    fn start(state: &ServerState) -> Self {
        Self(avatar_sync::start(state).expect("starts avatar worker"))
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
    async fn start(state: ServerState) -> Self {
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

    async fn get(&self, path: &str, token: &str) -> reqwest::Response {
        self.get_with(path, token, &[]).await
    }

    async fn get_with(
        &self,
        path: &str,
        token: &str,
        headers: &[(&str, &str)],
    ) -> reqwest::Response {
        let mut request = Client::new().get(format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.send().await.expect("HTTP request")
    }

    async fn stop(mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), &mut self.join).await;
        self.join.abort();
    }
}

fn requested_at(
    env: &Env,
    org: OrgId,
    integration: IntegrationId,
    kind: &str,
    identity: &str,
) -> Option<i64> {
    let connection = rusqlite::Connection::open(env.store.harness_path()).expect("opens");
    connection
        .query_row(
            "SELECT requested_at FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3 AND identity_key = ?4",
            params![org.to_string(), integration.to_string(), kind, identity],
            |row| row.get(0),
        )
        .optional()
        .expect("reads requested_at")
}

fn set_requested_at(
    env: &Env,
    org: OrgId,
    integration: IntegrationId,
    kind: &str,
    identity: &str,
    value: i64,
) {
    let connection = rusqlite::Connection::open(env.store.harness_path()).expect("opens");
    connection
        .execute(
            "UPDATE contact_avatars SET requested_at = ?5
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3 AND identity_key = ?4",
            params![
                org.to_string(),
                integration.to_string(),
                kind,
                identity,
                value
            ],
        )
        .expect("updates requested_at");
}

struct AvatarRow {
    state: String,
    version: Option<String>,
    fetched_at: Option<i64>,
    valid_until: Option<i64>,
}

fn avatar_row(
    env: &Env,
    org: OrgId,
    integration: IntegrationId,
    kind: &str,
    identity: &str,
) -> Option<AvatarRow> {
    let connection = rusqlite::Connection::open(env.store.harness_path()).expect("opens");
    connection
        .query_row(
            "SELECT state, version, fetched_at, valid_until FROM contact_avatars
              WHERE org_id = ?1 AND integration_id = ?2 AND kind = ?3 AND identity_key = ?4",
            params![org.to_string(), integration.to_string(), kind, identity],
            |row| {
                Ok(AvatarRow {
                    state: row.get(0)?,
                    version: row.get(1)?,
                    fetched_at: row.get(2)?,
                    valid_until: row.get(3)?,
                })
            },
        )
        .optional()
        .expect("reads avatar row")
}

async fn wait_for(label: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {label}");
}

fn header(response: &reqwest::Response, name: &str) -> String {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

async fn error_code(response: reqwest::Response) -> String {
    let body: Value = response.json().await.expect("error body");
    body["code"].as_str().unwrap_or("").to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_and_detail_expose_avatar_versions_for_whatsapp_only() {
    let env = Env::new("fields").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let integration_b = env.integration(env.org, env.agent, "whatsapp", PHONE_B);
    let wa_ready = env.conversation(PEER);
    let wa_missing = env.conversation(PEER_MISSING);
    let wa_absent = env.conversation_in(
        env.org,
        env.agent,
        Some(integration_b),
        "whatsapp",
        Some(PEER_ABSENT),
        None,
    );
    let wa_expired = env.conversation_in(
        env.org,
        env.agent,
        Some(integration_b),
        "whatsapp",
        Some(PEER_EXPIRED),
        None,
    );
    let wa_failed = env.conversation_in(
        env.org,
        env.agent,
        Some(integration_b),
        "whatsapp",
        Some(PEER_FAILED),
        None,
    );
    let site = env.site_conversation("site-reference");
    let internal = env.conversation_with(None, "internal", None, None);
    let test = env.conversation_with(None, "test", None, None);
    let (contact_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let (account_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Account,
        ACCOUNT_PHONE,
        "tiny.png",
        T0,
    );
    let (failed_contact_version, _) = env.record_ready(
        env.org,
        integration_b,
        AvatarKind::Contact,
        PEER_FAILED,
        "tiny.jpg",
        T0,
    );
    env.store
        .avatars()
        .record_failed(
            env.org,
            &AvatarKey::contact(integration_b, PEER_FAILED),
            "failed_cdn_status",
            T0,
        )
        .expect("records failure");
    env.record_absent(env.org, integration_b, AvatarKind::Contact, PEER_ABSENT, T0);
    env.record_absent(env.org, integration_b, AvatarKind::Account, PHONE_B, T0);
    env.record_ready(
        env.org,
        integration_b,
        AvatarKind::Contact,
        PEER_EXPIRED,
        "tiny.jpg",
        T0 - 21 * DAY,
    );
    env.record_ready(
        env.org,
        integration_b,
        AvatarKind::Account,
        PHONE_B,
        "tiny.jpg",
        T0 - 21 * DAY,
    );
    let state = env.build_state();
    let server = HttpServer::start(state).await;

    let response = server.get(&conversations_path(env.org), &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("list body");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 7);
    let by_id: BTreeMap<&str, &Value> = items
        .iter()
        .map(|item| (item["id"].as_str().expect("id"), item))
        .collect();
    assert!(!by_id.contains_key(internal.to_string().as_str()));

    let expected: Vec<(ConversationId, Option<&str>, Option<&str>)> = vec![
        (
            wa_ready,
            Some(contact_version.as_str()),
            Some(account_version.as_str()),
        ),
        (wa_missing, None, Some(account_version.as_str())),
        (wa_absent, None, None),
        (wa_expired, None, None),
        (wa_failed, Some(failed_contact_version.as_str()), None),
        (site, None, None),
        (test, None, None),
        (internal, None, None),
    ];
    for (id, contact, account) in expected.iter().filter(|(id, _, _)| *id != internal) {
        let item = by_id
            .get(id.to_string().as_str())
            .expect("conversation in list");
        assert!(
            item.as_object()
                .expect("object")
                .contains_key("avatar_version"),
            "avatar_version present"
        );
        assert!(
            item.as_object()
                .expect("object")
                .contains_key("account_avatar_version"),
            "account_avatar_version present"
        );
        assert_eq!(item["avatar_version"].as_str(), *contact, "list {id}");
        assert_eq!(
            item["account_avatar_version"].as_str(),
            *account,
            "list {id}"
        );
    }

    for (id, contact, account) in &expected {
        let response = server.get(&conversation_path(env.org, *id), &token).await;
        assert_eq!(response.status(), StatusCode::OK);
        let detail: Value = response.json().await.expect("detail body");
        assert_eq!(detail["avatar_version"].as_str(), *contact, "detail {id}");
        assert_eq!(
            detail["account_avatar_version"].as_str(),
            *account,
            "detail {id}"
        );
    }
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_serves_bytes_with_r9_headers_and_conditional_304() {
    let env = Env::new("headers").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let conversation = env.conversation(PEER);
    let webp_conversation = env.conversation(PEER_WEBP);
    let missing_conversation = env.conversation(PEER_MISSING);
    let non_whatsapp = env.conversation_with(None, "test", None, None);
    let (contact_version, jpeg) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let (account_version, png) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Account,
        ACCOUNT_PHONE,
        "tiny.png",
        T0,
    );
    let (webp_version, webp) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER_WEBP,
        "tiny.webp",
        T0,
    );
    let state = env.build_state();
    let server = HttpServer::start(state).await;

    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "content-type"), "image/jpeg");
    assert_eq!(header(&response, "cache-control"), "private, max-age=86400");
    assert_eq!(header(&response, "etag"), format!("\"{contact_version}\""));
    assert_eq!(header(&response, "vary"), "Authorization");
    assert_eq!(header(&response, "x-content-type-options"), "nosniff");
    assert_eq!(
        header(&response, "content-security-policy"),
        "default-src 'none'; sandbox"
    );
    assert_eq!(
        header(&response, "cross-origin-resource-policy"),
        "same-origin"
    );
    assert_eq!(
        header(&response, "content-disposition"),
        "inline; filename=\"avatar\""
    );
    let body = response.bytes().await.expect("avatar body");
    assert_eq!(&body[..], &jpeg[..]);

    for query in [
        format!("?kind=contact&v={contact_version}"),
        "?v=other".to_owned(),
        "?kind=contact".to_owned(),
    ] {
        let response = server
            .get(
                &format!("{}{query}", avatar_path(env.org, conversation)),
                &token,
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{query}");
        assert_eq!(header(&response, "etag"), format!("\"{contact_version}\""));
        let body = response.bytes().await.expect("avatar body");
        assert_eq!(&body[..], &jpeg[..]);
    }

    let quoted = format!("\"{contact_version}\"");
    for condition in [quoted.as_str(), &format!("W/{quoted}"), "*"] {
        let response = server
            .get_with(
                &avatar_path(env.org, conversation),
                &token,
                &[("If-None-Match", condition)],
            )
            .await;
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED, "{condition}");
    }
    let response = server
        .get_with(
            &avatar_path(env.org, conversation),
            &token,
            &[("If-None-Match", "\"stale-version\"")],
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = respond_discard(response).await;

    let response = server
        .get_with(
            &avatar_path(env.org, conversation),
            &token,
            &[("If-None-Match", &quoted)],
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(header(&response, "etag"), quoted);
    assert_eq!(header(&response, "vary"), "Authorization");
    assert_eq!(header(&response, "cache-control"), "private, max-age=86400");
    assert!(response.bytes().await.expect("empty body").is_empty());

    let response = server
        .get(
            &format!("{}?kind=account", avatar_path(env.org, conversation)),
            &token,
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "content-type"), "image/png");
    assert_eq!(header(&response, "etag"), format!("\"{account_version}\""));
    let body = response.bytes().await.expect("account body");
    assert_eq!(&body[..], &png[..]);

    let response = server
        .get(&avatar_path(env.org, webp_conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "content-type"), "image/webp");
    assert_eq!(header(&response, "etag"), format!("\"{webp_version}\""));
    let body = response.bytes().await.expect("webp body");
    assert_eq!(&body[..], &webp[..]);

    let response = server
        .get(
            &format!("{}?kind=owner", avatar_path(env.org, conversation)),
            &token,
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(error_code(response).await, "validation_error");

    let response = server
        .get(&avatar_path(env.org, missing_conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "avatar_unavailable");

    let response = server
        .get(&avatar_path(env.org, non_whatsapp), &token)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "not_found");

    let response = server
        .get(&avatar_path(env.org, ConversationId::generate()), &token)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "not_found");

    let response = server
        .get(
            &format!("/admin/v1/orgs/{}/conversations/not-an-id/avatar", env.org),
            &token,
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    set_requested_at(&env, env.org, env.integration, "contact", PEER, T0 - DAY);
    env.set_now(T0 + HOUR);
    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = respond_discard(response).await;
    assert_eq!(
        requested_at(&env, env.org, env.integration, "contact", PEER),
        Some(T0 + HOUR)
    );
    set_requested_at(&env, env.org, env.integration, "contact", PEER, T0 - DAY);
    env.set_now(T0 + 2 * HOUR);
    let response = server
        .get_with(
            &avatar_path(env.org, conversation),
            &token,
            &[("If-None-Match", &quoted)],
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(
        requested_at(&env, env.org, env.integration, "contact", PEER),
        Some(T0 + 2 * HOUR)
    );
    server.stop().await;
}

async fn respond_discard(response: reqwest::Response) {
    let _ = response.bytes().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn max_age_is_bounded_by_valid_until_until_day_twenty() {
    let env = Env::new("maxage").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let conversation = env.conversation(PEER);
    let (version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let state = env.build_state();
    let server = HttpServer::start(state).await;
    let valid_until = avatar_row(&env, env.org, env.integration, "contact", PEER)
        .expect("row")
        .valid_until
        .expect("valid_until");

    let expected_max_age = |now: i64| ((valid_until - now) / 1000).clamp(0, 86_400);

    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(&response, "cache-control"),
        format!("private, max-age={}", expected_max_age(T0))
    );
    assert_eq!(header(&response, "cache-control"), "private, max-age=86400");
    let _ = respond_discard(response).await;

    let day_19_9 = T0 + 19 * DAY + 21 * HOUR + 36 * MINUTE;
    env.set_now(day_19_9);
    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(&response, "cache-control"),
        format!("private, max-age={}", expected_max_age(day_19_9))
    );
    assert_eq!(header(&response, "cache-control"), "private, max-age=8640");
    assert_eq!(header(&response, "etag"), format!("\"{version}\""));
    let _ = respond_discard(response).await;
    let list: Value = server
        .get(&conversations_path(env.org), &token)
        .await
        .json()
        .await
        .expect("list");
    assert_eq!(list["items"][0]["avatar_version"], version);
    let detail: Value = server
        .get(&conversation_path(env.org, conversation), &token)
        .await
        .json()
        .await
        .expect("detail");
    assert_eq!(detail["avatar_version"], version);

    let almost = T0 + 20 * DAY - 500;
    env.set_now(almost);
    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header(&response, "cache-control"),
        format!("private, max-age={}", expected_max_age(almost))
    );
    assert_eq!(header(&response, "cache-control"), "private, max-age=0");
    assert_eq!(header(&response, "etag"), format!("\"{version}\""));
    let _ = respond_discard(response).await;

    env.set_now(T0 + 20 * DAY);
    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "avatar_unavailable");
    let list: Value = server
        .get(&conversations_path(env.org), &token)
        .await
        .json()
        .await
        .expect("list");
    assert!(list["items"][0]["avatar_version"].is_null());
    let detail: Value = server
        .get(&conversation_path(env.org, conversation), &token)
        .await
        .json()
        .await
        .expect("detail");
    assert!(detail["avatar_version"].is_null());
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn expired_route_miss_requests_refresh_and_event_updates_version() {
    let env = Env::new("expired-refresh").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let conversation = env.conversation(PEER);
    let (old_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    env.set_now(T0 + 20 * DAY);
    let url = stored_url_for(&env, "/fresh.png", 10);
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}]))
    });
    let fresh_png = fixture("tiny.png");
    let cdn_png = fresh_png.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_png.clone()));
    let state = env.build_state();
    let server = HttpServer::start(state.clone()).await;
    let _worker = WorkerGuard::start(&state);

    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "avatar_unavailable");
    wait_for("day 20 refresh", || {
        state.metrics.avatars.refresh_ready.value() == 1
    })
    .await;
    let new_version = sha256_hex(&fresh_png)[..16].to_owned();
    assert_ne!(new_version, old_version);
    let row = avatar_row(&env, env.org, env.integration, "contact", PEER).expect("row");
    assert_eq!(row.state, "ready");
    assert_eq!(row.version.as_deref(), Some(new_version.as_str()));
    assert_eq!(row.fetched_at, Some(T0 + 20 * DAY));
    assert_eq!(row.valid_until, Some(T0 + 40 * DAY));
    assert_eq!(env.cdn.calls().len(), 1);

    let response = server
        .get(&avatar_path(env.org, conversation), &token)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "etag"), format!("\"{new_version}\""));
    assert_eq!(header(&response, "cache-control"), "private, max-age=86400");
    assert_eq!(header(&response, "content-type"), "image/png");
    let body = response.bytes().await.expect("body");
    assert_eq!(&body[..], &fresh_png[..]);

    let detail: Value = server
        .get(&conversation_path(env.org, conversation), &token)
        .await
        .json()
        .await
        .expect("detail");
    assert_eq!(detail["avatar_version"], new_version);

    let events = env
        .store
        .org_events()
        .list_since(env.org, None, 100)
        .expect("events");
    let avatar_events: Vec<_> = events
        .iter()
        .filter(|event| event.kind == EVENT_CONVERSATION_AVATAR)
        .collect();
    assert_eq!(avatar_events.len(), 2);
    let last = avatar_events.last().expect("last event");
    assert_eq!(last.conversation_id, Some(conversation));
    let payload: Value = serde_json::from_str(&last.payload).expect("payload");
    assert_eq!(payload, json!({"kind": "contact", "version": new_version}));
    for forbidden in [PEER, "@", "http", "Fixture", CDN_HOST] {
        assert!(
            !last.payload.contains(forbidden),
            "payload leaked {forbidden}: {}",
            last.payload
        );
    }
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_missing_items_request_at_most_fifty_and_return_immediately() {
    let env = Env::new("batch-cap").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    for index in 0..50 {
        env.conversation(&format!("55110000{index:05}"));
    }
    let disabled = env.build_state_with(|config| config.avatars.enabled = false);
    let server = HttpServer::start(disabled.clone()).await;
    let response = server.get(&conversations_path(env.org), &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("list");
    assert_eq!(body["items"].as_array().expect("items").len(), 50);
    for item in body["items"].as_array().expect("items") {
        assert!(item["avatar_version"].is_null());
    }
    assert_eq!(disabled.metrics.avatars.refresh_skipped.value(), 50);
    assert_eq!(disabled.metrics.avatars.queue_drops.value(), 0);
    assert_eq!(disabled.metrics.avatars.refresh_ready.value(), 0);
    server.stop().await;

    let env = Env::new("batch-timing").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    for index in 0..50 {
        env.conversation(&format!("55110000{index:05}"));
    }
    let url = stored_url_for(&env, "/delayed.jpg", 10);
    env.evo.set_find(move |jid| {
        EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": url.clone()}])).with_delay(5000)
    });
    let delayed_jpeg = fixture("tiny.jpg");
    env.cdn
        .set_handler(move |_| CdnReply::ok(delayed_jpeg.clone()));
    let state = env.build_state();
    let _worker = WorkerGuard::start(&state);
    let server = HttpServer::start(state.clone()).await;
    let started = Instant::now();
    let response = server.get(&conversations_path(env.org), &token).await;
    let elapsed = started.elapsed();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        elapsed < Duration::from_secs(1),
        "list waited for the refresh: {elapsed:?}"
    );
    let body: Value = response.json().await.expect("list");
    assert_eq!(body["items"].as_array().expect("items").len(), 50);
    for item in body["items"].as_array().expect("items") {
        assert!(item["avatar_version"].is_null());
    }
    wait_for("worker started", || !env.evo.find_requests().is_empty()).await;
    let calls = env.evo.find_requests();
    assert!(calls.len() <= 2, "concurrency bound: {calls:?}");
    assert!(calls.len() <= 50);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_soft_stale_items_request_at_most_fifty_and_are_still_served() {
    let env = Env::new("batch-stale").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let mut expected: Vec<(ConversationId, String)> = Vec::new();
    for index in 0..50 {
        let peer = format!("55110000{index:05}");
        let conversation = env.conversation(&peer);
        let (version, _) = env.record_ready(
            env.org,
            env.integration,
            AvatarKind::Contact,
            &peer,
            "tiny.jpg",
            T0,
        );
        expected.push((conversation, version));
    }
    let (account_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Account,
        ACCOUNT_PHONE,
        "tiny.png",
        T0,
    );
    env.set_now(T0 + 15 * DAY);
    let state = env.build_state_with(|config| config.avatars.enabled = false);
    let server = HttpServer::start(state.clone()).await;
    let response = server.get(&conversations_path(env.org), &token).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("list");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 50);
    let by_id: BTreeMap<&str, &Value> = items
        .iter()
        .map(|item| (item["id"].as_str().expect("id"), item))
        .collect();
    for (conversation, version) in &expected {
        let item = by_id
            .get(conversation.to_string().as_str())
            .expect("conversation");
        assert_eq!(item["avatar_version"].as_str(), Some(version.as_str()));
        assert_eq!(
            item["account_avatar_version"].as_str(),
            Some(account_version.as_str())
        );
    }
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 50);
    assert_eq!(state.metrics.avatars.queue_drops.value(), 0);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn list_and_detail_request_missing_refresh_and_serve_worker_result() {
    let env = Env::new("list-refresh").await;
    let token = env.external(TENANT_A, "admin", &["admin"]);
    let conversation = env.conversation(PEER);
    let contact_jpeg = fixture("tiny.jpg");
    let account_png = fixture("tiny.png");
    let contact_url = stored_url_for(&env, "/contact.jpg", 5);
    let account_url = stored_url_for(&env, "/account.png", 5);
    env.evo.set_find(move |jid| {
        if jid == contact_jid(ACCOUNT_PHONE) {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": account_url.clone()}]))
        } else {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": contact_url.clone()}]))
        }
    });
    let cdn_jpeg = contact_jpeg.clone();
    let cdn_png = account_png.clone();
    env.cdn.set_handler(move |target| {
        if target.starts_with("/account.png") {
            CdnReply::ok(cdn_png.clone())
        } else {
            CdnReply::ok(cdn_jpeg.clone())
        }
    });
    let state = env.build_state();
    let server = HttpServer::start(state.clone()).await;
    let _worker = WorkerGuard::start(&state);

    let list: Value = server
        .get(&conversations_path(env.org), &token)
        .await
        .json()
        .await
        .expect("list");
    assert!(list["items"][0]["avatar_version"].is_null());
    assert!(list["items"][0]["account_avatar_version"].is_null());
    wait_for("initial avatars ready", || {
        state.metrics.avatars.refresh_ready.value() == 2
    })
    .await;
    let contact_version = sha256_hex(&contact_jpeg)[..16].to_owned();
    let account_version = sha256_hex(&account_png)[..16].to_owned();
    let detail: Value = server
        .get(&conversation_path(env.org, conversation), &token)
        .await
        .json()
        .await
        .expect("detail");
    assert_eq!(detail["avatar_version"], contact_version);
    assert_eq!(detail["account_avatar_version"], account_version);
    let list: Value = server
        .get(&conversations_path(env.org), &token)
        .await
        .json()
        .await
        .expect("list");
    assert_eq!(list["items"][0]["avatar_version"], contact_version);
    assert_eq!(list["items"][0]["account_avatar_version"], account_version);

    env.set_now(T0 + 15 * DAY);
    let webp = fixture("tiny.webp");
    let contact_url_v2 = stored_url_for(&env, "/contact-v2.webp", 5);
    let account_url_v2 = stored_url_for(&env, "/account-v2.webp", 5);
    env.evo.set_find(move |jid| {
        if jid == contact_jid(ACCOUNT_PHONE) {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": account_url_v2.clone()}]))
        } else {
            EvoReply::ok(json!([{"remoteJid": jid, "profilePicUrl": contact_url_v2.clone()}]))
        }
    });
    let cdn_webp = webp.clone();
    env.cdn.set_handler(move |_| CdnReply::ok(cdn_webp.clone()));
    let list: Value = server
        .get(&conversations_path(env.org), &token)
        .await
        .json()
        .await
        .expect("soft stale list");
    assert_eq!(list["items"][0]["avatar_version"], contact_version);
    wait_for("day 15 refresh", || {
        state.metrics.avatars.refresh_ready.value() >= 4
    })
    .await;
    let new_version = sha256_hex(&webp)[..16].to_owned();
    let detail: Value = server
        .get(&conversation_path(env.org, conversation), &token)
        .await
        .json()
        .await
        .expect("detail");
    assert_eq!(detail["avatar_version"], new_version);
    assert_eq!(detail["account_avatar_version"], new_version);
    let events = env
        .store
        .org_events()
        .list_since(env.org, None, 100)
        .expect("events");
    let avatar_events: Vec<_> = events
        .iter()
        .filter(|event| event.kind == EVENT_CONVERSATION_AVATAR)
        .collect();
    assert_eq!(avatar_events.len(), 2);
    assert!(avatar_events.iter().any(|event| {
        serde_json::from_str::<Value>(&event.payload)
            .ok()
            .and_then(|payload| payload["version"].as_str().map(str::to_owned))
            .as_deref()
            == Some(new_version.as_str())
    }));
    assert_eq!(
        requested_at(&env, env.org, env.integration, "contact", PEER),
        Some(T0 + 15 * DAY)
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn visibility_and_scope_bound_refresh_and_touch_work() {
    let env = Env::new("visibility").await;
    let first = env.department(env.org, "first");
    let second = env.department(env.org, "second");
    env.member(env.org, first, "user:alice");
    env.member(env.org, second, "user:zoe");
    let integration_b = env.integration(env.org, env.agent, "whatsapp", PHONE_B);
    let site_integration = env.integration(env.org, env.agent, "site", PHONE_SITE);
    let visible_ready = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER),
        Some(first),
    );
    let visible_missing = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER_MISSING),
        Some(first),
    );
    let hidden = env.conversation_in(
        env.org,
        env.agent,
        Some(integration_b),
        "whatsapp",
        Some(PEER_HIDDEN),
        Some(second),
    );
    let site = env.site_conversation("site-reference");
    let (contact_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let (account_version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Account,
        ACCOUNT_PHONE,
        "tiny.png",
        T0,
    );
    env.record_ready(
        env.org,
        integration_b,
        AvatarKind::Contact,
        PEER_HIDDEN,
        "tiny.jpg",
        T0,
    );
    env.record_ready(
        env.org,
        integration_b,
        AvatarKind::Account,
        PHONE_B,
        "tiny.png",
        T0,
    );
    env.record_ready(
        env.org,
        site_integration,
        AvatarKind::Contact,
        PEER_SITE,
        "tiny.jpg",
        T0,
    );
    env.record_ready(
        env.org,
        site_integration,
        AvatarKind::Account,
        PHONE_SITE,
        "tiny.png",
        T0,
    );
    let old = T0 - DAY;
    for (integration, kind, identity) in [
        (env.integration, "contact", PEER),
        (env.integration, "account", ACCOUNT_PHONE),
        (integration_b, "contact", PEER_HIDDEN),
        (integration_b, "account", PHONE_B),
        (site_integration, "contact", PEER_SITE),
        (site_integration, "account", PHONE_SITE),
    ] {
        set_requested_at(&env, env.org, integration, kind, identity, old);
    }
    let foreign_org = env.new_org("foreign-a", TENANT_B);
    let foreign_integration =
        env.integration(foreign_org.0, foreign_org.1, "whatsapp", PHONE_FOREIGN);
    let foreign_conversation = env.conversation_in(
        foreign_org.0,
        foreign_org.1,
        Some(foreign_integration),
        "whatsapp",
        Some(PEER_FOREIGN),
        None,
    );
    env.record_ready(
        foreign_org.0,
        foreign_integration,
        AvatarKind::Contact,
        PEER_FOREIGN,
        "tiny.jpg",
        T0,
    );
    let foreign_integration_conversation = env.conversation_in(
        env.org,
        env.agent,
        Some(foreign_integration),
        "whatsapp",
        Some(PEER_FOREIGN),
        Some(first),
    );
    let non_whatsapp_integration_conversation = env.conversation_in(
        env.org,
        env.agent,
        Some(site_integration),
        "whatsapp",
        Some(PEER_SITE),
        Some(first),
    );
    env.set_now(T0 + HOUR);
    let state = env.build_state_with(|config| config.avatars.enabled = false);
    let server = HttpServer::start(state.clone()).await;
    let alice = env.external(TENANT_A, "alice", &["operator"]);

    let response = server.get(&conversations_path(env.org), &alice).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("list");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 5);
    let by_id: BTreeMap<&str, &Value> = items
        .iter()
        .map(|item| (item["id"].as_str().expect("id"), item))
        .collect();
    assert!(!by_id.contains_key(hidden.to_string().as_str()));
    assert_eq!(
        by_id[foreign_integration_conversation.to_string().as_str()]["avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[foreign_integration_conversation.to_string().as_str()]["account_avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[non_whatsapp_integration_conversation.to_string().as_str()]["avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[non_whatsapp_integration_conversation.to_string().as_str()]["account_avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[visible_ready.to_string().as_str()]["avatar_version"],
        contact_version
    );
    assert_eq!(
        by_id[visible_ready.to_string().as_str()]["account_avatar_version"],
        account_version
    );
    assert_eq!(
        by_id[visible_missing.to_string().as_str()]["avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[visible_missing.to_string().as_str()]["account_avatar_version"],
        account_version
    );
    assert_eq!(
        by_id[site.to_string().as_str()]["avatar_version"],
        Value::Null
    );
    assert_eq!(
        by_id[site.to_string().as_str()]["account_avatar_version"],
        Value::Null
    );
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);
    assert_eq!(
        requested_at(&env, env.org, env.integration, "contact", PEER),
        Some(T0 + HOUR)
    );
    assert_eq!(
        requested_at(&env, env.org, env.integration, "account", ACCOUNT_PHONE),
        Some(T0 + HOUR)
    );
    for (integration, kind, identity) in [
        (integration_b, "contact", PEER_HIDDEN),
        (integration_b, "account", PHONE_B),
        (site_integration, "contact", PEER_SITE),
        (site_integration, "account", PHONE_SITE),
    ] {
        assert_eq!(
            requested_at(&env, env.org, integration, kind, identity),
            Some(old),
            "untouched {kind} {identity}"
        );
    }

    env.set_now(T0 + 2 * HOUR);
    let response = server.get(&avatar_path(env.org, hidden), &alice).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "not_found");
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);
    assert_eq!(
        requested_at(&env, env.org, integration_b, "contact", PEER_HIDDEN),
        Some(old)
    );

    let response = server.get(&avatar_path(env.org, site), &alice).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);
    assert_eq!(
        requested_at(&env, env.org, site_integration, "contact", PEER_SITE),
        Some(old)
    );

    let response = server
        .get(&avatar_path(env.org, foreign_conversation), &alice)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);

    let response = server
        .get(
            &avatar_path(env.org, foreign_integration_conversation),
            &alice,
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "not_found");
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);

    let response = server
        .get(
            &avatar_path(env.org, non_whatsapp_integration_conversation),
            &alice,
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(error_code(response).await, "not_found");
    assert_eq!(state.metrics.avatars.refresh_skipped.value(), 1);
    assert_eq!(
        requested_at(&env, env.org, site_integration, "contact", PEER_SITE),
        Some(old)
    );

    env.set_now(T0 + 3 * HOUR);
    let response = server
        .get(&avatar_path(env.org, visible_ready), &alice)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header(&response, "etag"), format!("\"{contact_version}\""));
    let _ = respond_discard(response).await;
    assert_eq!(
        requested_at(&env, env.org, env.integration, "contact", PEER),
        Some(T0 + 3 * HOUR)
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_follows_conversation_visibility_and_read_level() {
    let env = Env::new("authz").await;
    let first = env.department(env.org, "first");
    let second = env.department(env.org, "second");
    let third = env.department(env.org, "third");
    env.member(env.org, first, "user:alice");
    env.member(env.org, second, "user:zoe");
    let in_first = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER),
        Some(first),
    );
    let in_second = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER_SECOND),
        Some(second),
    );
    let assigned_zoe = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER_THIRD),
        Some(third),
    );
    let assigned_alice = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER_FOURTH),
        Some(third),
    );
    let (version_first, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    for peer in [PEER_SECOND, PEER_THIRD, PEER_FOURTH] {
        env.record_ready(
            env.org,
            env.integration,
            AvatarKind::Contact,
            peer,
            "tiny.jpg",
            T0,
        );
    }
    env.store
        .conversations()
        .takeover_audited(env.org, assigned_zoe, "user:zoe".to_owned())
        .expect("assigns zoe");
    env.store
        .conversations()
        .takeover_audited(env.org, assigned_alice, "user:alice".to_owned())
        .expect("assigns alice");
    let state = env.build_state();
    let server = HttpServer::start(state).await;
    let alice = env.external(TENANT_A, "alice", &["operator"]);
    let zoe = env.external(TENANT_A, "zoe", &["operator"]);
    let vera = env.external(TENANT_A, "vera", &["viewer"]);
    let foreign_admin = env.external(TENANT_B, "bia", &["admin"]);

    for (conversation, expected) in [
        (in_first, StatusCode::OK),
        (in_second, StatusCode::NOT_FOUND),
        (assigned_zoe, StatusCode::NOT_FOUND),
        (assigned_alice, StatusCode::OK),
    ] {
        let response = server
            .get(&avatar_path(env.org, conversation), &alice)
            .await;
        assert_eq!(response.status(), expected, "alice {conversation}");
        if expected == StatusCode::NOT_FOUND {
            assert!(response.headers().get("etag").is_none());
            assert_eq!(error_code(response).await, "not_found");
        } else {
            assert_eq!(header(&response, "etag"), format!("\"{version_first}\""));
            let _ = respond_discard(response).await;
        }
    }
    for (conversation, expected) in [
        (in_first, StatusCode::NOT_FOUND),
        (in_second, StatusCode::OK),
        (assigned_zoe, StatusCode::OK),
        (assigned_alice, StatusCode::NOT_FOUND),
    ] {
        let response = server.get(&avatar_path(env.org, conversation), &zoe).await;
        assert_eq!(response.status(), expected, "zoe {conversation}");
        if expected == StatusCode::NOT_FOUND {
            assert_eq!(error_code(response).await, "not_found");
        } else {
            let _ = respond_discard(response).await;
        }
    }
    for conversation in [in_first, in_second, assigned_zoe, assigned_alice] {
        let response = server.get(&avatar_path(env.org, conversation), &vera).await;
        assert_eq!(response.status(), StatusCode::OK, "viewer {conversation}");
        let _ = respond_discard(response).await;
    }
    let response = server
        .get(&avatar_path(env.org, in_first), &foreign_admin)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = server.get(&avatar_path(env.org, in_first), "").await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn route_status_counters_count_each_response_class_without_leaking() {
    let env = Env::new("route-counters").await;
    let _foreign_org = env.new_org("route-counters-b", TENANT_B);
    let admin = env.external(TENANT_A, "admin", &["admin"]);
    let foreign = env.external(TENANT_B, "foreign", &["admin"]);
    let ready = env.conversation(PEER);
    let missing = env.conversation(PEER_MISSING);
    let non_whatsapp = env.conversation_with(None, "test", None, None);
    let (version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let state = env.build_state();
    let server = HttpServer::start(state.clone()).await;
    let counters = |state: &ServerState| {
        (
            state.metrics.avatars.route_200.value(),
            state.metrics.avatars.route_304.value(),
            state.metrics.avatars.route_404.value(),
            state.metrics.avatars.route_other.value(),
        )
    };
    assert_eq!(counters(&state), (0, 0, 0, 0));

    let response = server.get(&avatar_path(env.org, ready), &admin).await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 0, 0, 0));

    let quoted = format!("\"{version}\"");
    let response = server
        .get_with(
            &avatar_path(env.org, ready),
            &admin,
            &[("If-None-Match", &quoted)],
        )
        .await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(counters(&state), (1, 1, 0, 0));

    let response = server.get(&avatar_path(env.org, missing), &admin).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 1, 0));

    let response = server
        .get(&avatar_path(env.org, non_whatsapp), &admin)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 2, 0));

    let response = server
        .get(&avatar_path(env.org, ConversationId::generate()), &admin)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 3, 0));

    let response = server
        .get(
            &format!("{}?kind=owner", avatar_path(env.org, ready)),
            &admin,
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 3, 1));

    let response = server.get(&avatar_path(env.org, ready), &foreign).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 3, 2));

    let response = server
        .get(
            &format!("/admin/v1/orgs/{}/conversations/not-an-id/avatar", env.org),
            &admin,
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let _ = respond_discard(response).await;
    assert_eq!(counters(&state), (1, 1, 3, 3));
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn console_csp_allows_blob_images() {
    let env = Env::new("csp").await;
    let state = env.build_state();
    let server = HttpServer::start(state).await;
    let response = Client::new()
        .get(format!("{}/", server.base))
        .send()
        .await
        .expect("console response");
    assert_eq!(response.status(), StatusCode::OK);
    let content_security_policy = header(&response, "content-security-policy");
    assert_eq!(content_security_policy, CSP);
    assert!(
        content_security_policy.contains("img-src 'self' data: blob: https:;"),
        "{content_security_policy}"
    );
    assert!(
        content_security_policy.contains("media-src 'self' blob:;"),
        "{content_security_policy}"
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn personal_conversation_avatar_is_hidden_from_other_people() {
    let env = Env::new("personal-avatar").await;
    let personal = env.conversation_in(
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(PEER),
        None,
    );
    env.set_personal(personal, "user:ana");
    let (version, _) = env.record_ready(
        env.org,
        env.integration,
        AvatarKind::Contact,
        PEER,
        "tiny.jpg",
        T0,
    );
    let server = HttpServer::start(env.build_state()).await;
    let ana = env.external(TENANT_A, "ana", &["operator"]);
    let bruno = env.external(TENANT_A, "bruno", &["operator"]);
    let gerente = env.external(TENANT_A, "gerente", &["manager"]);
    let token = env.org_token(env.org, "org");
    let route = format!(
        "{}?kind=contact&v={version}",
        avatar_path(env.org, personal)
    );

    let response = server.get(&route, &ana).await;
    assert_eq!(response.status(), StatusCode::OK, "owner");
    assert_eq!(header(&response, "etag"), format!("\"{version}\""));
    let _ = respond_discard(response).await;

    for (label, other) in [("bruno", &bruno), ("gerente", &gerente), ("token", &token)] {
        let response = server.get(&route, other).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{label}");
        assert!(response.headers().get("etag").is_none(), "{label}");
        assert_eq!(error_code(response).await, "not_found", "{label}");
    }
    server.stop().await;
}
