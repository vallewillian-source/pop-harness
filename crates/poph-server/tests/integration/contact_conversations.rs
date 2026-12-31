use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, Usage};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, webhook::SECRET_HEADER};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_store::{
    AddressBookName, ContactObservation, ConversationStatus, IntegrationOwner, NewAgent,
    NewConversation, NewDepartment, NewOrg, ObservationSource, Page, Store, TurnState,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, IntegrationId, OrgId, Secret};
use reqwest::Client;
use ring::signature::KeyPair as _;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, oneshot};

const EVO_KEY: &str = "contact-conversations-evolution-key";
const SECRET: &str = "contact-conversations-webhook-secret";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT: &str = "tenant-contacts";
const T0: i64 = 1_800_000_000_000;
const OWNER: &str = "user:alice";
const BOB: &str = "user:bob";
const CAROL: &str = "user:carol";

static COUNTER: AtomicUsize = AtomicUsize::new(0);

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

    fn token(&self, subject: &str, roles: &[&str], name: Option<&str>) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": TENANT,
            "roles": roles,
            "scope": [],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": format!("jti_{subject}"),
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 3600,
        });
        if let Some(name) = name {
            claims["name"] = json!(name);
        }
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

struct FakeData {
    key: String,
    check_script: VecDeque<(u16, Value)>,
    check_calls: usize,
    check_requests: Vec<Value>,
    check_gate: Option<Arc<Semaphore>>,
    sends: Vec<Value>,
    calls: Vec<String>,
    send_counter: usize,
}

#[derive(Clone)]
struct FakeEvolution {
    inner: Arc<Mutex<FakeData>>,
}

impl FakeEvolution {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FakeData {
                key: EVO_KEY.to_owned(),
                check_script: VecDeque::new(),
                check_calls: 0,
                check_requests: Vec::new(),
                check_gate: None,
                sends: Vec::new(),
                calls: Vec::new(),
                send_counter: 0,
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

    fn authorized(&self, headers: &HeaderMap) -> bool {
        headers
            .get("apikey")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| self.read(|data| data.key == value))
    }

    fn script_check(&self, script: Vec<(u16, Value)>) {
        self.with(|data| data.check_script = script.into_iter().collect());
    }

    fn gate_checks(&self) -> Arc<Semaphore> {
        let gate = Arc::new(Semaphore::new(0));
        self.with(|data| data.check_gate = Some(Arc::clone(&gate)));
        gate
    }

    fn clear_calls(&self) {
        self.with(|data| {
            data.calls.clear();
            data.check_calls = 0;
            data.check_requests.clear();
            data.sends.clear();
        });
    }

    fn check_calls(&self) -> usize {
        self.read(|data| data.check_calls)
    }

    fn sends(&self) -> Vec<Value> {
        self.read(|data| data.sends.clone())
    }

    fn calls(&self) -> Vec<String> {
        self.read(|data| data.calls.clone())
    }
}

async fn fake_find_contacts(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    fake.with(|data| data.calls.push("findContacts".to_owned()));
    Ok(Json(json!([])))
}

async fn fake_connection_state(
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
    fake.with(|data| data.calls.push("connectionState".to_owned()));
    Ok(Json(
        json!({"instance": {"instanceName": instance, "state": "open"}}),
    ))
}

async fn fake_fetch_instances(
    State(fake): State<FakeEvolution>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    fake.with(|data| data.calls.push("fetchInstances".to_owned()));
    Ok(Json(json!([])))
}

async fn fake_webhook_set(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    fake.with(|data| data.calls.push("webhookSet".to_owned()));
    Ok(Json(json!({"ok": true})))
}

fn normalized_whatsapp_jid(number: &str) -> String {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    if digits.starts_with("55") && digits.len() == 12 {
        return format!("{}9{}@s.whatsapp.net", &digits[..4], &digits[4..]);
    }
    format!("{digits}@s.whatsapp.net")
}

async fn fake_check_number(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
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
        data.calls.push("whatsappNumbers".to_owned());
        data.check_calls += 1;
        data.check_requests.push(body.clone());
        data.check_gate.clone()
    });
    if let Some(gate) = gate {
        let permit = gate.acquire().await.expect("check gate");
        drop(permit);
    }
    if let Some((status, value)) = fake.with(|data| data.check_script.pop_front()) {
        if status == 200 {
            return Ok(Json(value));
        }
        return Err((
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            Json(value),
        ));
    }
    let numbers = body
        .get("numbers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows: Vec<Value> = numbers
        .iter()
        .filter_map(Value::as_str)
        .map(|number| {
            let digits: String = number.chars().filter(char::is_ascii_digit).collect();
            json!({
                "jid": normalized_whatsapp_jid(&digits),
                "exists": true,
                "number": digits,
            })
        })
        .collect();
    Ok(Json(Value::Array(rows)))
}

async fn fake_send(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    uri: Uri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if !fake.authorized(&headers) {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        ));
    }
    let counter = fake.with(|data| {
        data.calls.push(format!("send {}", uri.path()));
        data.sends.push(body);
        data.send_counter += 1;
        data.send_counter
    });
    Ok(Json(json!({"key": {"id": format!("MSG-{counter}")}})))
}

async fn fake_unexpected(
    State(fake): State<FakeEvolution>,
    method: Method,
    uri: Uri,
) -> (StatusCode, Json<Value>) {
    fake.with(|data| {
        data.calls
            .push(format!("unexpected {method} {}", uri.path()));
    });
    (
        StatusCode::NOT_FOUND,
        Json(json!({"message": "unexpected call"})),
    )
}

async fn start_fake_evolution() -> (String, FakeEvolution) {
    let fake = FakeEvolution::new();
    let router = Router::new()
        .route("/chat/findContacts/{instance}", post(fake_find_contacts))
        .route("/chat/whatsappNumbers/{instance}", post(fake_check_number))
        .route(
            "/instance/connectionState/{instance}",
            get(fake_connection_state),
        )
        .route("/instance/fetchInstances", get(fake_fetch_instances))
        .route("/webhook/set/{instance}", post(fake_webhook_set))
        .route("/message/sendText/{instance}", post(fake_send))
        .route("/message/sendMedia/{instance}", post(fake_send))
        .fallback(fake_unexpected)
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

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
    fake: FakeEvolution,
    fake_url: String,
    org: OrgId,
    channel_specs: Vec<(IntegrationId, String)>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-contact-conversations-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.avatars.enabled = false;
        config.validate().expect("valid configuration");
        let clock = Arc::new(AtomicI64::new(T0));
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || clock.fetch_add(10, Ordering::SeqCst)));
        let store = Arc::new(store);
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Fictional Contacts Org".to_owned(),
                    slug: format!("contacts-conv-{label}-{n}"),
                    config_json: String::new(),
                },
                Some(TENANT.to_owned()),
            )
            .expect("creates the org")
            .id;
        let (fake_url, fake) = start_fake_evolution().await;
        Self {
            folder,
            store,
            config,
            signer,
            fake,
            fake_url,
            org,
            channel_specs: Vec::new(),
        }
    }

    fn department(&self, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                self.org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates department")
            .id
    }

    fn agent(&self, slug: &str, department: Option<DepartmentId>) -> AgentId {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let agent = self
            .store
            .agents()
            .create(
                self.org,
                NewAgent {
                    name: format!("Attendant {slug}"),
                    slug: format!("attendant-{slug}-{n}"),
                    default_department: department,
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates agent")
            .id;
        self.store
            .instructions()
            .save(
                self.org,
                agent,
                0,
                "{}",
                "# Attendant\n\nYou serve the store.",
                true,
            )
            .expect("writes instructions");
        agent
    }

    fn member(&self, department: DepartmentId, actor: &str) {
        self.store
            .department_memberships()
            .replace(self.org, department, &[actor.to_owned()])
            .expect("membership");
    }

    fn company_channel(&mut self, agent: AgentId, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_integration_with_config(
                self.org,
                agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": instance}),
                None,
            )
            .expect("creates channel")
            .id
            .parse::<IntegrationId>()
            .expect("integration id");
        self.store
            .set_integration_connection_state(self.org, integration, "connected")
            .expect("connected");
        self.channel_specs.push((integration, instance.to_owned()));
        integration
    }

    fn personal_channel(&mut self, owner: &str, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_org_integration(
                self.org,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": instance}),
                None,
            )
            .expect("creates personal channel")
            .id
            .parse::<IntegrationId>()
            .expect("integration id");
        self.store
            .set_integration_connection_state(self.org, integration, "connected")
            .expect("connected");
        self.channel_specs.push((integration, instance.to_owned()));
        integration
    }

    fn site_channel(&mut self, agent: AgentId) -> IntegrationId {
        self.store
            .create_integration_with_config(
                self.org,
                agent,
                "site".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates site channel")
            .id
            .parse::<IntegrationId>()
            .expect("integration id")
    }

    fn apply_contact(
        &self,
        integration: IntegrationId,
        external_key: &str,
        phone: Option<&str>,
        alias: Option<&str>,
        name: &str,
        source: ObservationSource,
    ) {
        self.store
            .contacts()
            .apply_observations(
                self.org,
                integration,
                &[ContactObservation {
                    external_key: external_key.to_owned(),
                    phone: phone.map(str::to_owned),
                    alias: alias.map(str::to_owned),
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(name.to_owned()),
                    details: None,
                    source,
                    line_phone: None,
                    observed_at: T0 + 100,
                }],
            )
            .expect("applies contact");
    }

    async fn start(self, scripts: Option<Vec<Script>>) -> Running {
        let channels: Vec<EvolutionChannel> = self
            .channel_specs
            .iter()
            .map(|(integration, instance)| {
                let client = EvolutionClient::new(
                    ConfigEvolution::new(
                        self.fake_url.clone(),
                        instance,
                        Secret::new(EVO_KEY.to_owned()),
                    )
                    .expect("fake Evolution configuration")
                    .with_retries(0)
                    .with_retry_delay(Duration::ZERO),
                )
                .expect("fake Evolution client");
                EvolutionChannel {
                    org: self.org,
                    instance: instance.clone(),
                    integration: *integration,
                    secret: Some(Secret::new(SECRET.to_owned())),
                    client: Some(client),
                    attachment_limit: ATTACHMENT_CAP,
                }
            })
            .collect();
        let state = ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(channels);
        let (state, llm) = if let Some(scripts) = scripts {
            let fake = Arc::new(FakeProvider::with_scripts(scripts));
            let provider: Arc<dyn LlmProvider> = fake.clone();
            let config = ConfigHot::new(
                Arc::clone(&self.store),
                HotConfigOptions::default(),
                MetricsMemory::own(),
            );
            let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
            let engine = TurnEngine::new(
                Arc::clone(&self.store),
                config,
                limiter,
                provider,
                TurnOptions::default(),
                MetricsTurn::register(&state.registry).expect("turn metrics"),
            );
            let processor = Arc::new(TurnProcessor::new(Arc::new(engine)));
            let actors = Actors::new(
                processor.clone(),
                ActorOptions::default(),
                MetricsMemory::own(),
            );
            let flow = Flow::with_metrics(
                Arc::clone(&self.store),
                actors,
                FlowOptions::default(),
                MetricsFlow::register(&state.registry).expect("flow metrics"),
            );
            processor.attach_io(flow.clone());
            (state.with_turn(flow, Duration::from_millis(20)), Some(fake))
        } else {
            (state, None)
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind server");
        let address = listener.local_addr().expect("server address");
        let (disable, signal) = oneshot::channel();
        let serving_state = state.clone();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, serving_state, async {
                let _ = signal.await;
            })
            .await;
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
        Running {
            base,
            client,
            signer: self.signer,
            fake: self.fake,
            org: self.org,
            store: self.store,
            llm,
            folder: self.folder,
            disable: Some(disable),
        }
    }
}

struct Running {
    base: String,
    client: Client,
    signer: Signer,
    fake: FakeEvolution,
    org: OrgId,
    store: Arc<Store>,
    llm: Option<Arc<FakeProvider>>,
    folder: PathBuf,
    disable: Option<oneshot::Sender<()>>,
}

impl Running {
    fn token(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, roles, None)
    }

    fn named_token(&self, subject: &str, roles: &[&str], name: &str) -> String {
        self.signer.token(subject, roles, Some(name))
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(payload) = body {
            request = request.json(&payload);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = serde_json::from_str(&text).unwrap_or(Value::Null);
        (status, json)
    }

    async fn webhook(&self, instance: &str, body: Value) -> (StatusCode, Value) {
        let url = format!("{}/webhook/evolution/{}/{instance}", self.base, self.org);
        let response = self
            .client
            .post(url)
            .header(SECRET_HEADER, SECRET)
            .json(&body)
            .send()
            .await
            .expect("webhook");
        let status = response.status();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    fn org_path(&self, suffix: &str) -> String {
        format!("/admin/v1/orgs/{}{suffix}", self.org)
    }

    fn channels_path(&self, contact_id: &str) -> String {
        format!("/admin/v1/orgs/{}/contacts/{contact_id}/channels", self.org)
    }

    fn conversations_path(&self, contact_id: &str) -> String {
        format!(
            "/admin/v1/orgs/{}/contacts/{contact_id}/conversations",
            self.org
        )
    }

    fn table_count(&self, table: &str) -> i64 {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
    }

    fn counts(&self) -> [i64; 7] {
        [
            self.table_count("conversations"),
            self.table_count("messages"),
            self.table_count("cases"),
            self.table_count("outbox"),
            self.table_count("channel_contacts"),
            self.table_count("org_contacts"),
            self.table_count("actor_profiles"),
        ]
    }

    fn conversation_state(
        &self,
        id: &str,
    ) -> (
        String,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
    ) {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT status, assignee_id, assigned_at, target_department_id, external_peer
               FROM conversations WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![self.org.to_string(), id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .expect("conversation state")
    }

    fn channel_contact_row(
        &self,
        integration: IntegrationId,
        key: &str,
    ) -> Option<(String, Option<String>, Option<String>)> {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT external_key, phone, alias FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![self.org.to_string(), integration.to_string(), key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok()
    }

    fn conversation_ids(&self) -> Vec<String> {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        let mut statement = conn
            .prepare(
                "SELECT id FROM conversations
                  WHERE org_id = ?1 AND channel <> 'internal' ORDER BY id",
            )
            .expect("prepare");
        let rows = statement
            .query_map(rusqlite::params![self.org.to_string()], |row| row.get(0))
            .expect("query");
        rows.map(|row| row.expect("row")).collect()
    }

    fn llm_calls(&self) -> usize {
        self.llm
            .as_ref()
            .map_or(0, |provider| provider.received().len())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn channel_contact_id(store: &Store, org: OrgId, integration: IntegrationId, key: &str) -> String {
    let conn = Connection::open(store.harness_path()).expect("opens db");
    conn.query_row(
        "SELECT id FROM channel_contacts
          WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
        rusqlite::params![org.to_string(), integration.to_string(), key],
        |row| row.get(0),
    )
    .expect("channel contact id")
}

async fn wait_until(label: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("did not happen in time: {label}");
}

fn text_event(instance: &str, id: &str, peer: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": instance,
        "apikey": EVO_KEY,
        "destination": "http://harness.test/webhook/evolution/x/line",
        "data": {
            "key": {"id": id, "remoteJid": format!("{peer}@s.whatsapp.net"), "fromMe": false},
            "pushName": "Fictional Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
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

fn item_ids(body: &Value) -> BTreeSet<String> {
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            item["integration_id"]
                .as_str()
                .expect("integration id")
                .to_owned()
        })
        .collect()
}

fn item_by_integration(body: &Value, integration: IntegrationId) -> Option<&Value> {
    let wanted = integration.to_string();
    body["items"]
        .as_array()?
        .iter()
        .find(|item| item["integration_id"].as_str() == Some(wanted.as_str()))
}

fn error_code(body: &Value) -> String {
    body["code"].as_str().unwrap_or_default().to_owned()
}

fn start_body(integration: IntegrationId, text: &str, client_message_id: &str) -> Value {
    json!({
        "integration_id": integration.to_string(),
        "text": text,
        "client_message_id": client_message_id,
    })
}

struct CompanySetup {
    running: Running,
    integration: IntegrationId,
    department: DepartmentId,
    instance: String,
}

async fn single_channel_fixture(
    label: &str,
    instance: &str,
    key: &str,
    phone: Option<&str>,
    scripts: Option<Vec<Script>>,
) -> CompanySetup {
    let mut scenario = Scenario::new(label).await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    scenario.member(department, BOB);
    let integration = scenario.company_channel(agent, instance);
    scenario.apply_contact(
        integration,
        key,
        phone,
        None,
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let running = scenario.start(scripts).await;
    CompanySetup {
        running,
        integration,
        department,
        instance: instance.to_owned(),
    }
}

#[tokio::test]
async fn channels_list_only_compatible_and_never_sends() {
    let mut scenario = Scenario::new("channels-list").await;
    let support_dept = scenario.department("Support");
    let support_agent = scenario.agent("support", Some(support_dept));
    scenario.member(support_dept, BOB);
    let general_agent = scenario.agent("general", None);
    let support = scenario.company_channel(support_agent, "line-support-list");
    let general = scenario.company_channel(general_agent, "line-general-list");
    let site = scenario.site_channel(support_agent);
    let _personal = scenario.personal_channel(OWNER, "line-personal-list");
    let phone = "5511999000001";
    scenario.apply_contact(
        support,
        phone,
        Some(phone),
        None,
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, support, phone);
    let bob = r.token("bob", &["operator"]);
    let manager = r.token("manager1", &["manager"]);

    r.fake.clear_calls();
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let expected = BTreeSet::from([support.to_string(), general.to_string()]);
    assert_eq!(item_ids(&body), expected);
    let support_item = item_by_integration(&body, support).expect("support item");
    assert_eq!(support_item["available"], json!(true));
    assert_eq!(support_item["personal"], json!(false));
    assert_eq!(support_item["connection_state"], json!("connected"));
    assert_eq!(support_item["status"], json!("active"));
    assert!(support_item["open_conversation_id"].is_null());
    assert!(support_item["reason"].is_null());
    assert!(item_by_integration(&body, site).is_none());
    assert!(r.fake.sends().is_empty());
    assert_eq!(r.fake.check_calls(), 0);
    assert!(
        !r.fake
            .calls()
            .iter()
            .any(|call| call.contains("send") || call.contains("whatsappNumbers"))
    );

    let (status, manager_body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &manager, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{manager_body}");
    assert_eq!(item_ids(&manager_body), expected);

    let conversation = r
        .store
        .conversations()
        .create(
            r.org,
            NewConversation {
                agent_id: support_agent,
                integration_id: Some(support),
                channel: "whatsapp".to_owned(),
                external_peer: Some(phone.to_owned()),
                target_department: Some(support_dept),
            },
        )
        .expect("conversation");
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let support_item = item_by_integration(&body, support).expect("support item");
    assert_eq!(support_item["available"], json!(false));
    assert_eq!(support_item["reason"], json!("conversation_exists"));
    assert_eq!(
        support_item["open_conversation_id"],
        json!(conversation.id.to_string())
    );
    let general_item = item_by_integration(&body, general).expect("general item");
    assert_eq!(general_item["available"], json!(true));
    assert!(general_item["open_conversation_id"].is_null());

    r.fake.clear_calls();
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(support, "blocked", "m-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "conversation_exists");
    assert_eq!(
        body["details"]["conversation_id"],
        json!(conversation.id.to_string())
    );
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());
    assert_eq!(r.fake.check_calls(), 0);
}

#[tokio::test]
async fn start_creates_message_with_signature_and_is_idempotent() {
    let setup = single_channel_fixture(
        "start-idempotent",
        "line-idem",
        "5511999000002",
        Some("5511999000002"),
        None,
    )
    .await;
    let r = setup.running;
    let phone = "5511999000002";
    let contact_id = channel_contact_id(&r.store, r.org, setup.integration, phone);
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "hello there", "msg-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let conv_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let msg_id = body["message_id"].as_str().expect("message id").to_owned();
    let (state, assignee, assigned_at, department, peer) = r.conversation_state(&conv_id);
    assert_eq!(state, "transferred");
    assert_eq!(assignee.as_deref(), Some(BOB));
    assert!(assigned_at.is_some());
    assert_eq!(
        department.as_deref(),
        Some(setup.department.to_string().as_str())
    );
    assert_eq!(peer.as_deref(), Some(phone));
    let conn = Connection::open(r.store.harness_path()).expect("db");
    let (text, origin, author): (String, String, Option<String>) = conn
        .query_row(
            "SELECT text, origin, author_id FROM messages WHERE id = ?1",
            rusqlite::params![msg_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("message");
    assert_eq!(text, "hello there");
    assert_eq!(origin, "human");
    assert_eq!(author.as_deref(), Some(BOB));
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("messages"), 1);
    assert_eq!(r.table_count("cases"), 1);
    assert_eq!(r.table_count("outbox"), 1);
    let checks = r.fake.read(|data| data.check_requests.clone());
    assert_eq!(checks, vec![json!({"numbers": [phone]})]);
    wait_until("first send", || r.fake.sends().len() == 1).await;
    let sent = &r.fake.sends()[0];
    assert_eq!(sent["number"], json!(phone));
    assert_eq!(sent["text"], json!("*[Bob Attendant]*:\nhello there"));
    let after_first = r.counts();
    r.fake.clear_calls();
    let (status, repeat) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "hello there", "msg-1")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{repeat}");
    assert_eq!(repeat["conversation_id"], json!(conv_id));
    assert_eq!(repeat["message_id"], json!(msg_id));
    assert_eq!(r.counts(), after_first);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(r.fake.sends().is_empty());
    let (status, conflict) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "different text", "msg-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(error_code(&conflict), "idempotency_conflict");
    assert_eq!(r.counts(), after_first);
}

#[tokio::test]
async fn personal_line_raw_text_only_owner_and_viewer_forbidden() {
    let mut scenario = Scenario::new("personal").await;
    let support_dept = scenario.department("Support");
    let support_agent = scenario.agent("support", Some(support_dept));
    scenario.member(support_dept, BOB);
    let support = scenario.company_channel(support_agent, "line-support-personal");
    let personal = scenario.personal_channel(OWNER, "line-personal-private");
    let company_phone = "5511999000003";
    let personal_phone = "5511999000004";
    scenario.apply_contact(
        support,
        company_phone,
        Some(company_phone),
        None,
        "Fictional Company",
        ObservationSource::Snapshot,
    );
    scenario.apply_contact(
        personal,
        personal_phone,
        Some(personal_phone),
        None,
        "Fictional Private",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let company_contact = channel_contact_id(&r.store, r.org, support, company_phone);
    let personal_contact = channel_contact_id(&r.store, r.org, personal, personal_phone);

    let viewer = r.token("viewer1", &["viewer"]);
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::GET,
            &r.channels_path(&company_contact),
            &viewer,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(item_by_integration(&body, support).is_some());
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&company_contact),
            &viewer,
            Some(start_body(support, "hello", "v-1")),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(error_code(&body), "forbidden");
    assert_eq!(r.counts(), before);
    assert_eq!(r.fake.check_calls(), 0);
    assert!(r.fake.sends().is_empty());

    let alice = r.named_token("alice", &["operator"], "Alice Owner");
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::GET,
            &r.channels_path(&personal_contact),
            &alice,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(item_ids(&body), BTreeSet::from([personal.to_string()]));
    let item = item_by_integration(&body, personal).expect("personal item");
    assert_eq!(item["personal"], json!(true));
    assert_eq!(item["available"], json!(true));
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&personal_contact),
            &alice,
            Some(start_body(personal, "personal hello", "p-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let conv_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    wait_until("personal send", || r.fake.sends().len() == 1).await;
    let sent = &r.fake.sends()[0];
    assert_eq!(sent["number"], json!(personal_phone));
    assert_eq!(sent["text"], json!("personal hello"));
    let (state, assignee, assigned_at, department, peer) = r.conversation_state(&conv_id);
    assert_eq!(state, "transferred");
    assert_eq!(assignee.as_deref(), Some(OWNER));
    assert!(assigned_at.is_some());
    assert!(department.is_none());
    assert_eq!(peer.as_deref(), Some(personal_phone));
    assert_eq!(r.table_count("org_contacts"), 0);

    let bob = r.token("bob", &["operator"]);
    let manager = r.token("manager1", &["manager"]);
    for token in [&bob, &manager] {
        let (status, body) = r
            .call(
                Method::GET,
                &r.channels_path(&personal_contact),
                token,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        let (status, body) = r
            .call(
                Method::POST,
                &r.conversations_path(&personal_contact),
                token,
                Some(start_body(personal, "intrude", "x-1")),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
}

#[tokio::test]
async fn open_conversation_visibility_and_closed_reopen() {
    let mut scenario = Scenario::new("visibility-reopen").await;
    let support_dept = scenario.department("Support");
    let sales_dept = scenario.department("Sales");
    let support_agent = scenario.agent("support", Some(support_dept));
    scenario.member(support_dept, BOB);
    scenario.member(sales_dept, CAROL);
    let support = scenario.company_channel(support_agent, "line-visibility");
    let phone = "5511999000005";
    scenario.apply_contact(
        support,
        phone,
        Some(phone),
        None,
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let conversation = scenario
        .store
        .conversations()
        .create(
            scenario.org,
            NewConversation {
                agent_id: support_agent,
                integration_id: Some(support),
                channel: "whatsapp".to_owned(),
                external_peer: Some(phone.to_owned()),
                target_department: Some(sales_dept),
            },
        )
        .expect("conversation");
    let conv_id = conversation.id.to_string();
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, support, phone);
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");

    r.fake.clear_calls();
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let item = item_by_integration(&body, support).expect("support item");
    assert_eq!(item["available"], json!(false));
    assert_eq!(item["reason"], json!("conversation_exists"));
    assert!(item["open_conversation_id"].is_null());
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(support, "blocked", "vis-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "conversation_exists");
    assert!(body["details"]["conversation_id"].is_null());
    assert!(!body.to_string().contains(&conv_id));
    assert_eq!(r.counts(), before);
    assert_eq!(r.fake.check_calls(), 0);
    assert!(r.fake.sends().is_empty());

    let current = r
        .store
        .conversations()
        .get(r.org, conversation.id)
        .expect("conversation");
    r.store
        .conversations()
        .change_status(
            r.org,
            conversation.id,
            current.version,
            ConversationStatus::Open,
            Some(support_dept),
        )
        .expect("visible department");
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let item = item_by_integration(&body, support).expect("support item");
    assert_eq!(item["available"], json!(false));
    assert_eq!(item["reason"], json!("conversation_exists"));
    assert_eq!(item["open_conversation_id"], json!(conv_id));
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(support, "blocked", "vis-2")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "conversation_exists");
    assert_eq!(body["details"]["conversation_id"], json!(conv_id));
    assert_eq!(r.fake.check_calls(), 0);

    let current = r
        .store
        .conversations()
        .get(r.org, conversation.id)
        .expect("conversation");
    r.store
        .conversations()
        .change_status(
            r.org,
            conversation.id,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closed");
    r.fake.clear_calls();
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let item = item_by_integration(&body, support).expect("support item");
    assert_eq!(item["available"], json!(true));
    assert!(item["reason"].is_null());
    assert!(item["open_conversation_id"].is_null());
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(support, "reopen hello", "reopen-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["conversation_id"], json!(conv_id));
    assert_eq!(r.fake.check_calls(), 0);
    let (state, assignee, assigned_at, department, _peer) = r.conversation_state(&conv_id);
    assert_eq!(state, "transferred");
    assert_eq!(assignee.as_deref(), Some(BOB));
    assert!(assigned_at.is_some());
    assert_eq!(
        department.as_deref(),
        Some(support_dept.to_string().as_str())
    );
    let after = r.counts();
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1], before[1] + 1);
    assert_eq!(after[2], before[2]);
    assert_eq!(after[3], before[3] + 1);
    let conn = Connection::open(r.store.harness_path()).expect("db");
    let case_status: String = conn
        .query_row(
            "SELECT status FROM cases WHERE org_id = ?1 AND conversation_id = ?2",
            rusqlite::params![r.org.to_string(), conv_id],
            |row| row.get(0),
        )
        .expect("case");
    assert_eq!(case_status, "open");
    wait_until("reopen send", || r.fake.sends().len() == 1).await;
    assert_eq!(
        r.fake.sends()[0]["text"],
        json!("*[Bob Attendant]*:\nreopen hello")
    );
}

#[tokio::test]
async fn failures_write_nothing() {
    let setup = single_channel_fixture(
        "failures",
        "line-failures",
        "5511999000006",
        Some("5511999000006"),
        None,
    )
    .await;
    let r = setup.running;
    let phone = "5511999000006";
    let contact_id = channel_contact_id(&r.store, r.org, setup.integration, phone);
    let bob = r.token("bob", &["operator"]);
    let before = r.counts();

    r.store
        .set_integration_connection_state(r.org, setup.integration, "disconnected")
        .expect("disconnect");
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "one", "f-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "channel_disconnected");
    assert_eq!(r.counts(), before);
    assert_eq!(r.fake.check_calls(), 0);
    assert!(r.fake.sends().is_empty());

    r.store
        .set_integration_connection_state(r.org, setup.integration, "connected")
        .expect("connect");
    r.fake.clear_calls();
    r.fake
        .script_check(vec![(500, json!({"message": "fake failure"}))]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "two", "f-2")),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(error_code(&body), "channel_check_failed");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());

    r.fake.clear_calls();
    r.fake
        .script_check(vec![(400, json!({"message": "bad request"}))]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "bad request", "f-2b")),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(error_code(&body), "channel_check_failed");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());

    r.fake.clear_calls();
    r.fake
        .script_check(vec![(200, json!({"unexpected": true}))]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "unexpected", "f-2c")),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(error_code(&body), "channel_check_failed");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());

    r.fake.clear_calls();
    r.fake.script_check(vec![(
        200,
        json!([{"jid": format!("{phone}@s.whatsapp.net"), "exists": false, "number": phone}]),
    )]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "three", "f-3")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_on_channel");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());

    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "four", "f-4")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(r.fake.check_calls(), 1);
    wait_until("control send", || r.fake.sends().len() == 1).await;
    let after = r.counts();
    assert_eq!(after[0], before[0] + 1);
    assert_eq!(after[1], before[1] + 1);
    assert_eq!(after[2], before[2] + 1);
    assert_eq!(after[3], before[3] + 1);
}

#[tokio::test]
async fn concurrent_same_client_message_id_creates_one_message() {
    let setup = single_channel_fixture(
        "same-id-concurrent",
        "line-same-id",
        "5511999000008",
        Some("5511999000008"),
        None,
    )
    .await;
    let r = setup.running;
    let phone = "5511999000008";
    let contact_id = channel_contact_id(&r.store, r.org, setup.integration, phone);
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    let gate = r.fake.gate_checks();
    r.fake.clear_calls();
    let path = r.conversations_path(&contact_id);
    let body = start_body(setup.integration, "once", "same-1");
    let release = async {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && r.fake.check_calls() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        gate.add_permits(2);
    };
    let (first, second, ()) = tokio::join!(
        r.call(Method::POST, &path, &bob, Some(body.clone())),
        r.call(Method::POST, &path, &bob, Some(body.clone())),
        release
    );
    let statuses: BTreeSet<u16> = BTreeSet::from([first.0.as_u16(), second.0.as_u16()]);
    assert_eq!(statuses, BTreeSet::from([200, 201]), "{first:?} {second:?}");
    assert_eq!(first.1["conversation_id"], second.1["conversation_id"]);
    assert_eq!(first.1["message_id"], second.1["message_id"]);
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("messages"), 1);
    assert_eq!(r.table_count("outbox"), 1);
    assert_eq!(r.table_count("cases"), 1);
    wait_until("single send", || r.fake.sends().len() == 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(r.fake.sends().len(), 1);
}

#[tokio::test]
async fn two_attendants_create_one_conversation_and_one_conflict() {
    let mut scenario = Scenario::new("two-attendants").await;
    let agent = scenario.agent("general-two", None);
    let integration = scenario.company_channel(agent, "line-two-attendants");
    let phone = "5511999000009";
    scenario.apply_contact(
        integration,
        phone,
        Some(phone),
        None,
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, integration, phone);
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    let carol = r.named_token("carol", &["operator"], "Carol Attendant");
    let gate = r.fake.gate_checks();
    r.fake.clear_calls();
    let path = r.conversations_path(&contact_id);
    let body_bob = start_body(integration, "from bob", "a-1");
    let body_carol = start_body(integration, "from carol", "b-1");
    let release = async {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && r.fake.check_calls() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        gate.add_permits(2);
    };
    let (from_bob, from_carol, ()) = tokio::join!(
        r.call(Method::POST, &path, &bob, Some(body_bob)),
        r.call(Method::POST, &path, &carol, Some(body_carol)),
        release
    );
    let (winner_name, winner_text, winner_author, winner, loser) =
        if from_bob.0 == StatusCode::CREATED {
            ("Bob Attendant", "from bob", BOB, from_bob, from_carol)
        } else {
            ("Carol Attendant", "from carol", CAROL, from_carol, from_bob)
        };
    assert_eq!(winner.0, StatusCode::CREATED, "{:?}", winner.1);
    assert_eq!(loser.0, StatusCode::CONFLICT, "{:?}", loser.1);
    assert_eq!(error_code(&loser.1), "conversation_exists");
    let winner_id = winner
        .1
        .get("conversation_id")
        .and_then(Value::as_str)
        .expect("conversation id");
    assert_eq!(loser.1["details"]["conversation_id"], json!(winner_id));
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("messages"), 1);
    assert_eq!(r.table_count("outbox"), 1);
    let conn = Connection::open(r.store.harness_path()).expect("db");
    let (stored_text, stored_author): (String, Option<String>) = conn
        .query_row(
            "SELECT text, author_id FROM messages WHERE conversation_id = ?1",
            rusqlite::params![winner_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("message");
    assert_eq!(stored_text, winner_text);
    assert_eq!(stored_author.as_deref(), Some(winner_author));
    wait_until("winner send", || r.fake.sends().len() == 1).await;
    assert_eq!(
        r.fake.sends()[0]["text"],
        json!(format!("*[{winner_name}]*:\n{winner_text}"))
    );
}

#[tokio::test]
async fn inbound_during_creation_leaves_one_conversation() {
    let mut scenario = Scenario::new("inbound-race").await;
    let agent = scenario.agent("general-race", None);
    let integration = scenario.company_channel(agent, "line-inbound-race");
    let phone = "5511999000011";
    scenario.apply_contact(
        integration,
        phone,
        Some(phone),
        None,
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, integration, phone);
    let bob = r.token("bob", &["operator"]);
    let gate = r.fake.gate_checks();
    r.fake.clear_calls();
    let path = r.conversations_path(&contact_id);
    let body = start_body(integration, "raced", "race-1");
    let (post, inbound) = tokio::join!(r.call(Method::POST, &path, &bob, Some(body)), async {
        wait_until("verification entered", || r.fake.check_calls() >= 1).await;
        let result = r
            .webhook(
                "line-inbound-race",
                text_event("line-inbound-race", "IN-RACE", phone, "customer first"),
            )
            .await;
        gate.add_permits(1);
        result
    });
    assert_eq!(inbound.0, StatusCode::OK, "{:?}", inbound.1);
    assert_eq!(post.0, StatusCode::CONFLICT, "{:?}", post.1);
    assert_eq!(error_code(&post.1), "conversation_exists");
    let conversations = r.conversation_ids();
    assert_eq!(conversations.len(), 1);
    assert_eq!(
        post.1["details"]["conversation_id"],
        json!(conversations[0])
    );
    assert_eq!(r.table_count("messages"), 1);
    assert_eq!(r.table_count("outbox"), 0);
    assert!(r.fake.sends().is_empty());
}

#[tokio::test]
async fn corrected_ninth_digit_merges_contact_and_reply_keeps_conversation() {
    let mut scenario = Scenario::new("ninth-digit").await;
    let agent = scenario.agent("general-ninth", None);
    let integration = scenario.company_channel(agent, "line-ninth-digit");
    let old_phone = "551190000001";
    let corrected_phone = "5511990000001";
    let lid = "100000000000101@lid";
    scenario.apply_contact(
        integration,
        old_phone,
        Some(old_phone),
        Some(lid),
        "Fictional Contact",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, integration, old_phone);
    let bob = r.token("bob", &["operator"]);
    r.fake.clear_calls();
    r.fake.script_check(vec![(
        200,
        json!([{
            "jid": format!("{corrected_phone}@s.whatsapp.net"),
            "exists": true,
            "number": old_phone,
            "lid": lid,
        }]),
    )]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(integration, "corrected", "corr-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let conv_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    wait_until("corrected send", || r.fake.sends().len() == 1).await;
    let sent = &r.fake.sends()[0];
    assert_eq!(sent["number"], json!(corrected_phone));
    assert_eq!(
        r.channel_contact_row(integration, corrected_phone),
        Some((
            corrected_phone.to_owned(),
            Some(corrected_phone.to_owned()),
            Some(lid.to_owned()),
        ))
    );
    assert!(r.channel_contact_row(integration, old_phone).is_none());
    assert_eq!(r.table_count("org_contacts"), 1);
    let (_, _, _, _, peer) = r.conversation_state(&conv_id);
    assert_eq!(peer.as_deref(), Some(corrected_phone));
    r.fake.clear_calls();
    let (status, repeat) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(integration, "corrected", "corr-1")),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{repeat}");
    assert_eq!(repeat["conversation_id"], json!(conv_id.as_str()));
    assert_eq!(repeat["message_id"], body["message_id"]);
    assert_eq!(r.fake.check_calls(), 0);
    assert!(r.fake.sends().is_empty());
    let (status, inbound_body) = r
        .webhook(
            "line-ninth-digit",
            text_event(
                "line-ninth-digit",
                "IN-NINTH",
                corrected_phone,
                "customer reply",
            ),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{inbound_body}");
    assert_eq!(r.table_count("conversations"), 1);
    let conn = Connection::open(r.store.harness_path()).expect("db");
    let inbound_conversation: String = conn
        .query_row(
            "SELECT conversation_id FROM messages WHERE external_id = ?1",
            rusqlite::params!["IN-NINTH"],
            |row| row.get(0),
        )
        .expect("inbound message");
    assert_eq!(inbound_conversation, conv_id);
    assert_eq!(r.table_count("org_contacts"), 1);
}

#[tokio::test]
async fn literal_lid_word_from_check_is_not_stored() {
    let setup = single_channel_fixture(
        "literal-lid",
        "line-literal-lid",
        "5511999000012",
        Some("5511999000012"),
        None,
    )
    .await;
    let r = setup.running;
    let phone = "5511999000012";
    let contact_id = channel_contact_id(&r.store, r.org, setup.integration, phone);
    let bob = r.token("bob", &["operator"]);
    r.fake.clear_calls();
    r.fake.script_check(vec![(
        200,
        json!([{
            "jid": format!("{phone}@s.whatsapp.net"),
            "exists": true,
            "number": phone,
            "lid": "lid",
        }]),
    )]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "no literal lid", "literal-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    wait_until("literal lid send", || r.fake.sends().len() == 1).await;
    assert_eq!(
        r.channel_contact_row(setup.integration, phone),
        Some((phone.to_owned(), Some(phone.to_owned()), None))
    );
}

#[tokio::test]
async fn lid_only_contact_uses_origin_channel_only() {
    let mut scenario = Scenario::new("lid-only").await;
    let agent = scenario.agent("general-lid", None);
    let origin = scenario.company_channel(agent, "line-lid-origin");
    let other = scenario.company_channel(agent, "line-lid-other");
    let lid = "100000000000102@lid";
    scenario.apply_contact(
        origin,
        lid,
        None,
        Some(lid),
        "Fictional Lid",
        ObservationSource::Snapshot,
    );
    let r = scenario.start(None).await;
    let contact_id = channel_contact_id(&r.store, r.org, origin, lid);
    let bob = r.token("bob", &["operator"]);
    let (status, body) = r
        .call(Method::GET, &r.channels_path(&contact_id), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(item_ids(&body), BTreeSet::from([origin.to_string()]));
    let item = item_by_integration(&body, origin).expect("origin item");
    assert_eq!(item["available"], json!(true));
    let before = r.counts();
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(other, "wrong line", "lid-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_compatible");
    assert_eq!(r.fake.check_calls(), 0);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(origin, "via origin", "lid-2")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let conv_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    assert_eq!(r.fake.check_calls(), 0);
    let (_, _, _, _, peer) = r.conversation_state(&conv_id);
    assert_eq!(peer.as_deref(), Some(lid));
    assert_eq!(r.table_count("org_contacts"), 0);
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("messages"), 1);
    wait_until("lid send", || r.fake.sends().len() == 1).await;
    assert_eq!(r.fake.sends()[0]["number"], json!(lid));
}

#[tokio::test]
async fn ai_paused_until_handback_and_operation_counts() {
    let setup = single_channel_fixture(
        "ai-handback",
        "line-ai-handback",
        "5511999000010",
        Some("5511999000010"),
        Some(vec![response("the ai reply")]),
    )
    .await;
    let r = setup.running;
    let phone = "5511999000010";
    let contact_id = channel_contact_id(&r.store, r.org, setup.integration, phone);
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.conversations_path(&contact_id),
            &bob,
            Some(start_body(setup.integration, "human first", "ai-1")),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let conv_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    wait_until("first human send", || r.fake.sends().len() == 1).await;
    assert_eq!(
        r.fake.sends()[0]["text"],
        json!("*[Bob Attendant]*:\nhuman first")
    );
    let (status, operation) = r
        .call(Method::GET, &r.org_path("/operation"), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{operation}");
    assert_eq!(operation["queue"]["count"], json!(0));
    assert_eq!(operation["ai"]["count"], json!(0));
    assert_eq!(operation["team"]["mine"], json!(1));
    assert_eq!(operation["team"]["count"], json!(1));
    let (status, listing) = r
        .call(Method::GET, &r.org_path("/conversations"), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listing}");
    assert_eq!(listing["counts"]["all"], json!(1));
    assert_eq!(listing["counts"]["mine"], json!(1));
    assert_eq!(listing["counts"]["ai"], json!(0));
    assert_eq!(listing["counts"]["queue"], json!(0));
    assert_eq!(listing["counts"]["closed"], json!(0));
    let (status, _) = r
        .webhook(
            &setup.instance,
            text_event(&setup.instance, "IN-AI-1", phone, "customer asks"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let conversation = conv_id.parse().expect("conversation id");
    wait_until("skipped turn", || {
        r.store
            .turns()
            .list(r.org, conversation, Page::with_limit(20))
            .map(|turns| turns.iter().any(|turn| turn.state == TurnState::Skipped))
            .unwrap_or(false)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        r.llm_calls(),
        0,
        "the agent must not answer a transferred conversation"
    );
    assert_eq!(r.fake.sends().len(), 1);
    let (state, assignee, _, _, _) = r.conversation_state(&conv_id);
    assert_eq!(state, "transferred");
    assert_eq!(assignee.as_deref(), Some(BOB));
    let (status, handback) = r
        .call(
            Method::POST,
            &r.org_path(&format!("/conversations/{conv_id}/handback")),
            &bob,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{handback}");
    let (state, assignee, _, _, _) = r.conversation_state(&conv_id);
    assert_eq!(state, "open");
    assert!(assignee.is_none());
    let (status, operation) = r
        .call(Method::GET, &r.org_path("/operation"), &bob, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{operation}");
    assert_eq!(operation["ai"]["count"], json!(1));
    assert_eq!(operation["team"]["mine"], json!(0));
    let (status, _) = r
        .webhook(
            &setup.instance,
            text_event(&setup.instance, "IN-AI-2", phone, "please answer"),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    wait_until("agent reply send", || {
        r.llm_calls() >= 1 && r.fake.sends().len() >= 2
    })
    .await;
    let sends = r.fake.sends();
    assert!(sends.iter().any(|send| {
        send["text"]
            .as_str()
            .unwrap_or_default()
            .contains("the ai reply")
    }));
}
