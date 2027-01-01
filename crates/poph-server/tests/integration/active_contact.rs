use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm as Argon2Algorithm, Argon2, Params, Version};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_store::{
    AddressBookName, Audience, ContactObservation, IntegrationOwner, NewAgent, NewDepartment,
    NewOrg, ObservationSource, Store,
};
use poph_types::config::{AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, IntegrationId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const EVO_KEY: &str = "active-contact-evolution-key";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT: &str = "tenant-active-contact";
const T0: i64 = 1_800_000_000_000;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn cheap_hash(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(8, 1, 1, None).expect("cheap argon2 params");
    Argon2::new(Argon2Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(value.as_bytes(), &salt)
        .expect("cheap argon2 hash")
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
        levels: std::collections::BTreeMap::from([
            ("viewer".to_owned(), poph_types::config::AuthLevel::Read),
            ("operator".to_owned(), poph_types::config::AuthLevel::Write),
            ("manager".to_owned(), poph_types::config::AuthLevel::Write),
            ("admin".to_owned(), poph_types::config::AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct FakeData {
    check_script: VecDeque<(u16, Value)>,
    check_calls: usize,
    check_requests: Vec<Value>,
    sends: Vec<Value>,
    calls: Vec<String>,
}

#[derive(Clone)]
struct FakeEvolution {
    inner: Arc<Mutex<FakeData>>,
}

impl FakeEvolution {
    fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FakeData {
                check_script: VecDeque::new(),
                check_calls: 0,
                check_requests: Vec::new(),
                sends: Vec::new(),
                calls: Vec::new(),
            })),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut FakeData) -> T) -> T {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        f(&mut guard)
    }

    fn read<T>(&self, f: impl FnOnce(&FakeData) -> T) -> T {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        f(&guard)
    }

    fn script_check(&self, script: Vec<(u16, Value)>) {
        self.with(|data| data.check_script = script.into_iter().collect());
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
    Json(body): Json<Value>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let scripted = fake.with(|data| {
        data.calls.push("whatsappNumbers".to_owned());
        data.check_calls += 1;
        data.check_requests.push(body.clone());
        data.check_script.pop_front()
    });
    if let Some((status, value)) = scripted {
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

async fn fake_send(State(fake): State<FakeEvolution>, Json(body): Json<Value>) -> Json<Value> {
    fake.with(|data| data.sends.push(body));
    Json(json!({"key": {"id": "MSG-1"}}))
}

async fn fake_ok(
    State(fake): State<FakeEvolution>,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
) -> Json<Value> {
    fake.with(|data| data.calls.push(uri.path().to_owned()));
    Json(json!([]))
}

async fn fake_connection_state(
    State(fake): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> Json<Value> {
    fake.with(|data| data.calls.push("connectionState".to_owned()));
    Json(json!({"instance": {"instanceName": instance, "state": "open"}}))
}

async fn fake_unexpected() -> (StatusCode, Json<Value>) {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"message": "unexpected call"})),
    )
}

async fn start_fake_evolution() -> (String, FakeEvolution) {
    let fake = FakeEvolution::new();
    let router = Router::new()
        .route("/chat/whatsappNumbers/{instance}", post(fake_check_number))
        .route("/chat/findContacts/{instance}", post(fake_ok))
        .route(
            "/instance/connectionState/{instance}",
            get(fake_connection_state),
        )
        .route("/instance/fetchInstances", get(fake_ok))
        .route("/webhook/set/{instance}", post(fake_ok))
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
    clock: Arc<AtomicI64>,
    channel_specs: Vec<(OrgId, IntegrationId, String)>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-active-contact-api-{label}-{}-{n}",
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
        let clock_read = Arc::clone(&clock);
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || clock_read.load(Ordering::SeqCst)));
        let store = Arc::new(store);
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Fictional Active Contact Org".to_owned(),
                    slug: format!("active-contact-{label}-{n}"),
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
            clock,
            channel_specs: Vec::new(),
        }
    }

    fn org_named(&self, slug: &str) -> OrgId {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Fictional Org {slug}"),
                slug: format!("{slug}-{}", COUNTER.fetch_add(1, Ordering::Relaxed)),
                config_json: String::new(),
            })
            .expect("creates extra org")
            .id
    }

    fn department_for(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates department")
            .id
    }

    fn department(&self, name: &str) -> DepartmentId {
        self.department_for(self.org, name)
    }

    fn agent_for(&self, org: OrgId, slug: &str, department: Option<DepartmentId>) -> AgentId {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        self.store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Attendant {slug}"),
                    slug: format!("attendant-{slug}-{n}"),
                    default_department: department,
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates agent")
            .id
    }

    fn agent(&self, slug: &str, department: Option<DepartmentId>) -> AgentId {
        self.agent_for(self.org, slug, department)
    }

    fn company_channel_for(&mut self, org: OrgId, agent: AgentId, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_integration_with_config(
                org,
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
            .set_integration_connection_state(org, integration, "connected")
            .expect("connected");
        self.channel_specs
            .push((org, integration, instance.to_owned()));
        integration
    }

    fn company_channel(&mut self, agent: AgentId, instance: &str) -> IntegrationId {
        self.company_channel_for(self.org, agent, instance)
    }

    fn personal_channel_for(&mut self, org: OrgId, owner: &str, instance: &str) -> IntegrationId {
        let integration = self
            .store
            .create_org_integration(
                org,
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
            .set_integration_connection_state(org, integration, "connected")
            .expect("connected");
        self.channel_specs
            .push((org, integration, instance.to_owned()));
        integration
    }

    fn personal_channel(&mut self, owner: &str, instance: &str) -> IntegrationId {
        self.personal_channel_for(self.org, owner, instance)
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

    fn apply_contact_to(
        &self,
        org: OrgId,
        integration: IntegrationId,
        key: &str,
        phone: Option<&str>,
        name: &str,
    ) {
        self.store
            .contacts()
            .apply_observations(
                org,
                integration,
                &[ContactObservation {
                    external_key: key.to_owned(),
                    phone: phone.map(str::to_owned),
                    alias: None,
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(name.to_owned()),
                    details: None,
                    source: ObservationSource::Snapshot,
                    line_phone: None,
                    observed_at: T0 + 100,
                }],
            )
            .expect("applies contact");
    }

    fn apply_contact(
        &self,
        integration: IntegrationId,
        key: &str,
        phone: Option<&str>,
        name: &str,
    ) {
        self.apply_contact_to(self.org, integration, key, phone, name);
    }

    async fn start(self) -> Running {
        let channels: Vec<EvolutionChannel> = self
            .channel_specs
            .iter()
            .map(|(org, integration, instance)| {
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
                    org: *org,
                    instance: instance.clone(),
                    integration: *integration,
                    secret: None,
                    client: Some(client),
                    attachment_limit: ATTACHMENT_CAP,
                }
            })
            .collect();
        let state = ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(channels);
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
            folder: self.folder,
            clock: self.clock,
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
    folder: PathBuf,
    clock: Arc<AtomicI64>,
    disable: Option<oneshot::Sender<()>>,
}

impl Running {
    fn token(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, roles, None)
    }

    fn named_token(&self, subject: &str, roles: &[&str], name: &str) -> String {
        self.signer.token(subject, roles, Some(name))
    }

    fn org_token(&self, secret: &str) -> String {
        let record = self
            .store
            .tokens()
            .create_with_access(
                Some(self.org),
                "test",
                &cheap_hash(secret),
                None,
                Audience::Api,
            )
            .expect("stores token");
        format!("poph_{}_{secret}", record.id)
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

    fn org_path(&self, suffix: &str) -> String {
        format!("/admin/v1/orgs/{}{suffix}", self.org)
    }

    fn targets_path(&self) -> String {
        self.org_path("/active-contact/targets")
    }

    fn check_path(&self) -> String {
        self.org_path("/active-contact/check")
    }

    fn open_path(&self) -> String {
        self.org_path("/active-contact")
    }

    fn table_count(&self, table: &str) -> i64 {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
    }

    fn counts(&self) -> Vec<i64> {
        [
            "conversations",
            "messages",
            "cases",
            "outbox",
            "channel_contacts",
            "org_contacts",
            "audit_log",
            "actor_profiles",
        ]
        .into_iter()
        .map(|table| self.table_count(table))
        .collect()
    }

    fn conversation_row(
        &self,
        id: &str,
    ) -> (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT status, assignee_id, target_department_id, personal_owner_id, external_peer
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
        .expect("conversation row")
    }

    fn channel_contact_id(&self, integration: IntegrationId, key: &str) -> String {
        let conn = Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT id FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![self.org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("channel contact id")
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

fn org_contact_id(store: &Store, org: OrgId) -> String {
    let conn = Connection::open(store.harness_path()).expect("opens db");
    conn.query_row(
        "SELECT id FROM org_contacts WHERE org_id = ?1 ORDER BY created_at, id LIMIT 1",
        rusqlite::params![org.to_string()],
        |row| row.get(0),
    )
    .expect("org contact id")
}

fn org_contact_id_by_phone(store: &Store, org: OrgId, phone: &str) -> String {
    let conn = Connection::open(store.harness_path()).expect("opens db");
    conn.query_row(
        "SELECT id FROM org_contacts WHERE org_id = ?1 AND phone = ?2",
        rusqlite::params![org.to_string(), phone],
        |row| row.get(0),
    )
    .expect("org contact id by phone")
}

fn phone_for(seq: u32) -> String {
    format!("55119879{seq:05}")
}

fn phone_target(phone: &str) -> Value {
    json!({"kind": "phone", "phone": phone})
}

fn personal_dest() -> Value {
    json!({"kind": "personal"})
}

fn department_dest(department: DepartmentId) -> Value {
    json!({"kind": "department", "department_id": department.to_string()})
}

fn check_body(target: Value, integration: Option<IntegrationId>, destination: Value) -> Value {
    json!({
        "target": target,
        "integration_id": integration.map(|value| value.to_string()),
        "destination": destination,
    })
}

fn open_body(
    target: Value,
    integration: Option<IntegrationId>,
    destination: Value,
    existing: &str,
    expected_version: Option<u64>,
    with_assistant: bool,
) -> Value {
    json!({
        "target": target,
        "integration_id": integration.map(|value| value.to_string()),
        "destination": destination,
        "existing": existing,
        "expected_version": expected_version,
        "with_assistant": with_assistant,
    })
}

fn error_code(body: &Value) -> String {
    body["code"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn invalid_phone_returns_422_without_provider_and_writes_nothing() {
    let mut scenario = Scenario::new("invalid-phone").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-invalid");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let before = r.counts();
    r.fake.clear_calls();
    for bad in ["1234", "not-a-phone", "+5511999000001x"] {
        let (status, body) = r
            .call(
                Method::POST,
                &r.check_path(),
                &bob,
                Some(check_body(
                    phone_target(bad),
                    Some(integration),
                    personal_dest(),
                )),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(error_code(&body), "invalid_phone");
    }
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target("1234"),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(error_code(&body), "invalid_phone");
    assert_eq!(r.fake.check_calls(), 0);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn not_on_channel_returns_409_and_writes_nothing() {
    let mut scenario = Scenario::new("not-on-channel").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-not-on-channel");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(1);
    let missing = json!([{
        "jid": format!("{phone}@s.whatsapp.net"),
        "exists": false,
        "number": phone,
    }]);
    let before = r.counts();
    r.fake.clear_calls();
    r.fake.script_check(vec![(200, missing.clone())]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_on_channel");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    r.fake.clear_calls();
    r.fake.script_check(vec![(200, missing)]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_on_channel");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    assert!(r.fake.sends().is_empty());
}

#[tokio::test]
async fn channel_check_failed_returns_503_and_failure_is_not_cached() {
    let mut scenario = Scenario::new("check-failed").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-check-failed");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(2);
    let before = r.counts();
    r.fake.clear_calls();
    for script in [
        vec![(500, json!({"message": "fake failure"}))],
        vec![(400, json!({"message": "bad request"}))],
        vec![(200, json!({"unexpected": true}))],
    ] {
        r.fake.script_check(script);
        let (status, body) = r
            .call(
                Method::POST,
                &r.check_path(),
                &bob,
                Some(check_body(
                    phone_target(&phone),
                    Some(integration),
                    personal_dest(),
                )),
            )
            .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(error_code(&body), "channel_check_failed");
        assert_eq!(r.counts(), before);
    }
    assert_eq!(r.fake.check_calls(), 3);
    r.fake.script_check(vec![(
        200,
        json!([{
            "jid": format!("{phone}@s.whatsapp.net"),
            "exists": true,
            "number": phone,
        }]),
    )]);
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(r.fake.check_calls(), 4);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn channel_disconnected_returns_409_without_provider() {
    let mut scenario = Scenario::new("disconnected").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-disconnected");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(3);
    r.store
        .set_integration_connection_state(r.org, integration, "disconnected")
        .expect("disconnect");
    let before = r.counts();
    r.fake.clear_calls();
    for integration_id in [Some(integration), None] {
        let (status, body) = r
            .call(
                Method::POST,
                &r.check_path(),
                &bob,
                Some(check_body(
                    phone_target(&phone),
                    integration_id,
                    personal_dest(),
                )),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(error_code(&body), "channel_disconnected");
        assert_eq!(
            body["details"]["integration_id"],
            json!(integration.to_string())
        );
    }
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "channel_disconnected");
    assert_eq!(r.fake.check_calls(), 0);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn not_compatible_returns_409_for_site_and_personal_department() {
    let mut scenario = Scenario::new("not-compatible").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let company = scenario.company_channel(agent, "line-compatible");
    let site = scenario.site_channel(agent);
    let personal = scenario.personal_channel("user:ana", "line-ana");
    let r = scenario.start().await;
    let ana = r.token("ana", &["operator"]);
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(4);
    let before = r.counts();
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(&phone),
                Some(site),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_compatible");
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &ana,
            Some(check_body(
                phone_target(&phone),
                Some(personal),
                department_dest(department),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "not_compatible");
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(company),
                department_dest(department),
                "separate",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(error_code(&body), "validation_error");
    assert_eq!(r.fake.check_calls(), 0);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn check_enforces_person_rate_limit() {
    let mut scenario = Scenario::new("person-limit").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-person-limit");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    r.fake.clear_calls();
    for index in 0..10 {
        let (status, body) = r
            .call(
                Method::POST,
                &r.check_path(),
                &bob,
                Some(check_body(
                    phone_target(&phone_for(100 + index)),
                    Some(integration),
                    personal_dest(),
                )),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(&phone_for(199)),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(error_code(&body), "rate_limited");
    assert_eq!(r.fake.check_calls(), 10);
}

#[tokio::test]
async fn check_enforces_line_rate_limit_across_people() {
    let mut scenario = Scenario::new("line-limit").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-shared-limit");
    let r = scenario.start().await;
    let alice = r.token("alice", &["operator"]);
    let bruno = r.token("bruno", &["operator"]);
    let carol = r.token("carol", &["operator"]);
    r.fake.clear_calls();
    for (offset, token) in [(200u32, &alice), (300u32, &bruno)] {
        for index in 0..10 {
            let (status, body) = r
                .call(
                    Method::POST,
                    &r.check_path(),
                    token,
                    Some(check_body(
                        phone_target(&phone_for(offset + index)),
                        Some(integration),
                        personal_dest(),
                    )),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
    }
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &carol,
            Some(check_body(
                phone_target(&phone_for(399)),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(error_code(&body), "rate_limited");
    assert_eq!(r.fake.check_calls(), 20);
}

#[tokio::test]
async fn successful_check_does_not_write_and_caches_valid_result() {
    let mut scenario = Scenario::new("check-cache").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-cache");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(400);
    let before = r.counts();
    r.fake.clear_calls();
    for _ in 0..2 {
        let (status, body) = r
            .call(
                Method::POST,
                &r.check_path(),
                &bob,
                Some(check_body(
                    phone_target(&phone),
                    Some(integration),
                    personal_dest(),
                )),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["contact"],
            json!({"name": null, "phone": format!("+{phone}"), "avatar_url": null})
        );
        assert_eq!(
            body["channels"],
            json!([{
                "integration_id": integration.to_string(),
                "label": "line-cache",
                "personal_line": false,
                "selected": true,
            }])
        );
        assert!(body["existing"].is_null());
        assert!(body["assistant"].is_null());
        assert_eq!(body["suggested"], json!("create"));
    }
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["outcome"], json!("created"));
    assert_eq!(body["personal"], json!(true));
    let conversation_id = body["conversation_id"].as_str().expect("conversation id");
    assert_eq!(r.fake.check_calls(), 1);
    let after = r.counts();
    assert_eq!(after[0], before[0] + 1);
    assert_eq!(after[1], before[1]);
    assert_eq!(after[2], before[2] + 1);
    assert_eq!(after[3], before[3]);
    assert_eq!(after[5], before[5] + 1);
    assert_eq!(r.table_count("org_contacts"), 1);
    let (_, _, _, owner, peer) = r.conversation_row(conversation_id);
    assert_eq!(owner.as_deref(), Some("user:bob"));
    assert_eq!(peer.as_deref(), Some(phone.as_str()));
    r.clock.fetch_add(600_000, Ordering::SeqCst);
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(&phone),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(r.fake.check_calls(), 2);
}

#[tokio::test]
async fn conversation_changed_returns_409_with_updated_existing() {
    let mut scenario = Scenario::new("changed").await;
    let support = scenario.department("Support");
    let agent = scenario.agent("support", Some(support));
    let integration = scenario.company_channel(agent, "line-changed");
    let r = scenario.start().await;
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    let carol = r.named_token("carol", &["operator"], "Carol Attendant");
    let phone = phone_for(500);
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                department_dest(support),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["outcome"], json!("created"));
    assert_eq!(body["personal"], json!(false));
    let conversation_id = body["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    assert_eq!(r.fake.check_calls(), 1);
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &carol,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                department_dest(support),
                "reopen",
                Some(0),
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "conversation_changed");
    let existing = &body["details"]["existing"];
    assert_eq!(existing["conversation_id"], json!(conversation_id));
    assert_eq!(existing["scope"], json!("company"));
    assert_eq!(existing["version"], json!(1));
    assert_eq!(existing["status"], json!("transferred"));
    assert_eq!(existing["department"]["id"], json!(support.to_string()));
    assert_eq!(existing["attended_by"]["kind"], json!("human"));
    assert_eq!(existing["attended_by"]["name"], json!("Bob Attendant"));
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    let (_, assignee, _, _, _) = r.conversation_row(&conversation_id);
    assert_eq!(assignee.as_deref(), Some("user:bob"));
    let (status, repeated) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                department_dest(support),
                "reopen",
                Some(0),
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["outcome"], json!("unchanged"));
    assert_eq!(repeated["conversation_id"], json!(conversation_id));
    assert_eq!(r.fake.check_calls(), 1);
}

#[tokio::test]
async fn assistant_unavailable_returns_409() {
    let mut scenario = Scenario::new("assistant-unavailable").await;
    let support = scenario.department("Support");
    let general = scenario.agent("general", None);
    let integration = scenario.company_channel(general, "line-no-assistant");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = phone_for(600);
    let before = r.counts();
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(&phone),
                Some(integration),
                department_dest(support),
                "reopen",
                None,
                true,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(error_code(&body), "assistant_unavailable");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn actor_required_and_reader_forbidden() {
    let mut scenario = Scenario::new("authorization").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-authorization");
    let phone = phone_for(700);
    scenario.apply_contact(integration, &phone, Some(&phone), "Fictional Contact");
    let r = scenario.start().await;
    let contact_id = r.channel_contact_id(integration, &phone);
    let raw_token = r.org_token("raw-secret-token");
    let viewer = r.token("viewer1", &["viewer"]);
    let before = r.counts();
    r.fake.clear_calls();
    let targets = r.targets_path();
    let check = r.check_path();
    let open = r.open_path();
    let check_payload = check_body(phone_target(&phone), Some(integration), personal_dest());
    let open_payload = open_body(
        phone_target(&phone),
        Some(integration),
        personal_dest(),
        "reopen",
        None,
        false,
    );
    let legacy_path = r.org_path(&format!("/contacts/{contact_id}/conversations"));
    let legacy_payload = json!({
        "integration_id": integration.to_string(),
        "text": "hello",
        "client_message_id": "legacy-1",
    });
    let raw_token = raw_token.as_str();
    for (method, path, body) in [
        (Method::GET, targets.as_str(), None),
        (Method::POST, check.as_str(), Some(check_payload.clone())),
        (Method::POST, open.as_str(), Some(open_payload.clone())),
        (
            Method::POST,
            legacy_path.as_str(),
            Some(legacy_payload.clone()),
        ),
    ] {
        let (status, response) = r.call(method, path, raw_token, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
        assert_eq!(error_code(&response), "actor_required");
    }
    for (method, path, body) in [
        (Method::GET, targets.as_str(), None),
        (Method::POST, check.as_str(), Some(check_payload)),
        (Method::POST, open.as_str(), Some(open_payload)),
    ] {
        let (status, response) = r.call(method, path, viewer.as_str(), body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
        assert_eq!(error_code(&response), "forbidden");
    }
    assert_eq!(r.fake.check_calls(), 0);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn open_reuses_conversation_and_contact_for_ninth_digit_variants() {
    let mut scenario = Scenario::new("ninth-digit").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-ninth");
    let r = scenario.start().await;
    let bob = r.named_token("bob", &["operator"], "Bob Attendant");
    let old_phone = "551190001234";
    let corrected_phone = "5511990001234";
    r.fake.clear_calls();
    let (status, check) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(old_phone),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{check}");
    assert_eq!(
        check["contact"]["phone"],
        json!(format!("+{corrected_phone}"))
    );
    assert_eq!(r.fake.check_calls(), 1);
    let (status, opened) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(old_phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{opened}");
    assert_eq!(r.fake.check_calls(), 1);
    let conversation_id = opened["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let (_, owner, _, _, peer) = r.conversation_row(&conversation_id);
    assert_eq!(owner.as_deref(), Some("user:bob"));
    assert_eq!(peer.as_deref(), Some(corrected_phone));
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("org_contacts"), 1);
    let (status, repeated) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(corrected_phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["outcome"], json!("unchanged"));
    assert_eq!(repeated["conversation_id"], json!(conversation_id));
    assert_eq!(r.fake.check_calls(), 2);
    assert_eq!(r.table_count("conversations"), 1);
    assert_eq!(r.table_count("org_contacts"), 1);
    let conn = Connection::open(r.store.harness_path()).expect("opens db");
    let stored_phone: String = conn
        .query_row(
            "SELECT phone FROM org_contacts WHERE org_id = ?1",
            rusqlite::params![r.org.to_string()],
            |row| row.get(0),
        )
        .expect("org contact phone");
    assert_eq!(stored_phone, corrected_phone);
}

#[tokio::test]
async fn check_preview_has_assistant_and_cross_org_ids_return_404() {
    let mut scenario = Scenario::new("preview-isolation").await;
    let support = scenario.department("Support");
    let assistant = scenario.agent("assistant", Some(support));
    let integration = scenario.company_channel(assistant, "line-preview");
    let personal = scenario.personal_channel("user:ana", "line-ana-preview");
    let phone = phone_for(800);
    scenario.apply_contact(integration, &phone, Some(&phone), "Fictional Client");
    let other_org = scenario.org_named("other-org");
    let other_department = scenario.department_for(other_org, "Other");
    let other_agent = scenario.agent_for(other_org, "other", Some(other_department));
    let other_channel = scenario.company_channel_for(other_org, other_agent, "line-other-org");
    let other_phone = phone_for(801);
    scenario.apply_contact_to(
        other_org,
        other_channel,
        &other_phone,
        Some(&other_phone),
        "Other Client",
    );
    let other_contact = channel_contact_id(&scenario.store, other_org, other_channel, &other_phone);
    let other_owned_phone = phone_for(802);
    scenario.apply_contact_to(
        other_org,
        other_channel,
        &other_owned_phone,
        Some(&other_owned_phone),
        "Other Owned",
    );
    scenario
        .store
        .active_contact()
        .open(
            other_org,
            poph_store::ActiveContactOpenRequest {
                actor_id: "user:carla".to_owned(),
                target: poph_store::ActiveContactTarget::Phone(other_owned_phone.clone()),
                integration_id: other_channel,
                destination: poph_store::ActiveContactDestination::Personal,
                existing: poph_store::ActiveContactExistingChoice::Reopen,
                expected_version: None,
                with_assistant: false,
            },
        )
        .expect("other org contact");
    let other_org_contact = org_contact_id(&scenario.store, other_org);
    let r = scenario.start().await;
    let ana = r.token("ana", &["operator"]);
    let bruno = r.token("bruno", &["operator"]);
    let contact_id = r.channel_contact_id(integration, &phone);
    let before = r.counts();
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bruno,
            Some(check_body(
                json!({"kind": "channel_contact", "id": contact_id}),
                Some(integration),
                department_dest(support),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["contact"]["name"], json!("Fictional Client"));
    assert_eq!(body["contact"]["phone"], json!(format!("+{phone}")));
    assert!(body["contact"]["avatar_url"].is_null());
    assert_eq!(
        body["channels"],
        json!([{
            "integration_id": integration.to_string(),
            "label": "line-preview",
            "personal_line": false,
            "selected": true,
        }])
    );
    assert_eq!(
        body["assistant"],
        json!({"agent_id": assistant.to_string(), "name": "Attendant assistant"})
    );
    assert!(body["existing"].is_null());
    assert_eq!(body["suggested"], json!("create"));
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
    let foreign_targets = [
        json!({"kind": "contact", "id": other_org_contact}),
        json!({"kind": "channel_contact", "id": other_contact}),
    ];
    for target in foreign_targets {
        let (status, response) = r
            .call(
                Method::POST,
                &r.check_path(),
                &ana,
                Some(check_body(target, Some(integration), personal_dest())),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
        assert_eq!(error_code(&response), "not_found");
    }
    let (status, response) = r
        .call(
            Method::POST,
            &r.check_path(),
            &ana,
            Some(check_body(
                phone_target(&phone_for(803)),
                Some(other_channel),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
    assert_eq!(error_code(&response), "not_found");
    let (status, response) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bruno,
            Some(check_body(
                phone_target(&phone_for(804)),
                Some(personal),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
    assert_eq!(error_code(&response), "not_found");
    assert_eq!(r.fake.check_calls(), 1);
    assert_eq!(r.counts(), before);
}

#[tokio::test]
async fn targets_lists_company_and_channel_contacts_with_search_and_pagination() {
    let mut scenario = Scenario::new("targets").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-targets");
    let ana_personal = scenario.personal_channel("user:ana", "line-ana-targets");
    let other_org = scenario.org_named("targets-other-org");
    let other_department = scenario.department_for(other_org, "Other");
    let other_agent = scenario.agent_for(other_org, "other", Some(other_department));
    let other_channel =
        scenario.company_channel_for(other_org, other_agent, "line-targets-other-org");
    let r = scenario.start().await;
    let ana = r.token("ana", &["operator"]);
    let manager = r.token("manager", &["manager"]);
    let first_phone = phone_for(900);
    let second_phone = phone_for(901);
    for phone in [&first_phone, &second_phone] {
        let (status, body) = r
            .call(
                Method::POST,
                &r.open_path(),
                &ana,
                Some(open_body(
                    phone_target(phone),
                    Some(integration),
                    personal_dest(),
                    "reopen",
                    None,
                    false,
                )),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let channel_phone = phone_for(902);
    r.store
        .contacts()
        .apply_observations(
            r.org,
            integration,
            &[ContactObservation {
                external_key: channel_phone.clone(),
                phone: Some(channel_phone.clone()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some("Fictional Store".to_owned()),
                details: None,
                source: ObservationSource::Snapshot,
                line_phone: None,
                observed_at: T0 + 200,
            }],
        )
        .expect("channel contact");
    let private_phone = phone_for(903);
    r.store
        .contacts()
        .apply_observations(
            r.org,
            ana_personal,
            &[ContactObservation {
                external_key: private_phone.clone(),
                phone: Some(private_phone.clone()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some("Fictional Private".to_owned()),
                details: None,
                source: ObservationSource::Snapshot,
                line_phone: None,
                observed_at: T0 + 200,
            }],
        )
        .expect("private channel contact");
    r.store
        .contacts()
        .apply_observations(
            other_org,
            other_channel,
            &[ContactObservation {
                external_key: phone_for(904),
                phone: Some(phone_for(904)),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some("Other Org Person".to_owned()),
                details: None,
                source: ObservationSource::Snapshot,
                line_phone: None,
                observed_at: T0 + 200,
            }],
        )
        .expect("other org contact");
    let (status, page_one) = r
        .call(
            Method::GET,
            &format!("{}?source=org&limit=1", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page_one}");
    assert_eq!(page_one["sections"].as_array().expect("sections").len(), 1);
    let section = &page_one["sections"][0];
    assert_eq!(section["source"], json!("org"));
    assert_eq!(section["label"], json!("Company contacts"));
    assert_eq!(section["items"].as_array().expect("items").len(), 1);
    assert_eq!(section["next_cursor"], json!("1"));
    let item = &section["items"][0];
    assert_eq!(item["target"]["kind"], json!("contact"));
    assert_eq!(item["phone"], json!(format!("+{first_phone}")));
    assert_eq!(
        item["target"]["id"],
        json!(org_contact_id_by_phone(&r.store, r.org, &first_phone))
    );
    assert!(item["phone"].as_str().expect("phone").starts_with('+'));
    assert!(item["avatar_url"].is_null());
    assert!(item["origins"].is_array());
    let (status, page_two) = r
        .call(
            Method::GET,
            &format!("{}?source=org&limit=1&cursor=1", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page_two}");
    assert_eq!(
        page_two["sections"][0]["items"]
            .as_array()
            .expect("items")
            .len(),
        1
    );
    assert!(page_two["sections"][0]["next_cursor"].is_null());
    let (status, searched) = r
        .call(
            Method::GET,
            &format!("{}?q={first_phone}", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{searched}");
    let org_section = searched["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .find(|section| section["source"] == json!("org"))
        .expect("org section");
    assert_eq!(org_section["items"].as_array().expect("items").len(), 1);
    assert_eq!(
        org_section["items"][0]["phone"],
        json!(format!("+{first_phone}"))
    );
    let (status, channel_section) = r
        .call(
            Method::GET,
            &format!("{}?source={integration}", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{channel_section}");
    let section = &channel_section["sections"][0];
    assert_eq!(section["source"], json!(integration.to_string()));
    assert_eq!(section["label"], json!("line-targets"));
    let channel_item = section["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["name"] == json!("Fictional Store"))
        .expect("channel item");
    assert_eq!(channel_item["target"]["kind"], json!("channel_contact"));
    assert_eq!(channel_item["phone"], json!(format!("+{channel_phone}")));
    assert_eq!(
        channel_item["origins"],
        json!([{"kind": "whatsapp", "label": "line-targets"}])
    );
    let (status, empty) = r
        .call(
            Method::GET,
            &format!("{}?q=zzzz-nobody-zzzz", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(empty["sections"], json!([]));
    let (status, default_sections) = r.call(Method::GET, &r.targets_path(), &manager, None).await;
    assert_eq!(status, StatusCode::OK, "{default_sections}");
    let sources: Vec<String> = default_sections["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|section| section["source"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert!(sources.contains(&"org".to_owned()));
    assert!(sources.contains(&integration.to_string()));
    assert!(!sources.contains(&ana_personal.to_string()));
    assert!(!sources.contains(&other_channel.to_string()));
    assert!(!default_sections.to_string().contains("Other Org Person"));
    let (status, private_for_manager) = r
        .call(
            Method::GET,
            &format!("{}?source={ana_personal}", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{private_for_manager}");
    let (status, private_for_ana) = r
        .call(
            Method::GET,
            &format!("{}?source={ana_personal}", r.targets_path()),
            &ana,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{private_for_ana}");
    assert_eq!(
        private_for_ana["sections"][0]["items"][0]["name"],
        json!("Fictional Private")
    );
    let (status, foreign_source) = r
        .call(
            Method::GET,
            &format!("{}?source={other_channel}", r.targets_path()),
            &manager,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_source}");
}

#[tokio::test]
async fn logs_never_contain_the_full_phone_number() {
    let captured = crate::common::logs::captured_info();
    let mut scenario = Scenario::new("logs").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-logs");
    let r = scenario.start().await;
    let bob = r.token("bob", &["operator"]);
    let phone = "5511977776666";
    r.fake.clear_calls();
    let (status, body) = r
        .call(
            Method::POST,
            &r.check_path(),
            &bob,
            Some(check_body(
                phone_target(phone),
                Some(integration),
                personal_dest(),
            )),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, opened) = r
        .call(
            Method::POST,
            &r.open_path(),
            &bob,
            Some(open_body(
                phone_target(phone),
                Some(integration),
                personal_dest(),
                "reopen",
                None,
                false,
            )),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{opened}");
    let conversation_id = opened["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let logs = String::from_utf8_lossy(&captured.lock().expect("log buffer").clone()).into_owned();
    assert!(logs.contains("active contact number check"), "{logs}");
    assert!(!logs.contains(phone), "{logs}");
    assert!(!logs.contains(&format!("+{phone}")), "{logs}");
    let conn = Connection::open(r.store.harness_path()).expect("opens db");
    let audit: Vec<String> = {
        let mut statement = conn
            .prepare("SELECT detail_json FROM audit_log WHERE org_id = ?1 AND entity_id = ?2")
            .expect("prepare audit");
        let rows = statement
            .query_map(
                rusqlite::params![r.org.to_string(), conversation_id],
                |row| row.get(0),
            )
            .expect("audit rows");
        rows.collect::<rusqlite::Result<Vec<String>>>()
            .expect("audit")
    };
    assert!(!audit.is_empty());
    for detail in audit {
        assert!(!detail.contains(phone), "{detail}");
        assert!(detail.contains("****6666"), "{detail}");
    }
}

#[tokio::test]
async fn legacy_contact_start_shares_active_contact_limits() {
    let mut scenario = Scenario::new("legacy-limits").await;
    let department = scenario.department("Support");
    let agent = scenario.agent("support", Some(department));
    let integration = scenario.company_channel(agent, "line-legacy");
    let r = scenario.start().await;
    let bob = r.token("bob", &["manager"]);
    r.fake.clear_calls();
    for index in 0..10 {
        let phone = phone_for(1000 + index);
        let name = format!("Legacy {index}");
        r.store
            .contacts()
            .apply_observations(
                r.org,
                integration,
                &[ContactObservation {
                    external_key: phone.clone(),
                    phone: Some(phone.clone()),
                    alias: None,
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(name),
                    details: None,
                    source: ObservationSource::Snapshot,
                    line_phone: None,
                    observed_at: T0 + 300,
                }],
            )
            .expect("applies legacy contact");
        let contact_id = r.channel_contact_id(integration, &phone);
        let (status, body) = r
            .call(
                Method::POST,
                &r.org_path(&format!("/contacts/{contact_id}/conversations")),
                &bob,
                Some(json!({
                    "integration_id": integration.to_string(),
                    "text": "hello",
                    "client_message_id": format!("legacy-{index}"),
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    assert_eq!(r.fake.check_calls(), 10);
    let phone = phone_for(1099);
    r.store
        .contacts()
        .apply_observations(
            r.org,
            integration,
            &[ContactObservation {
                external_key: phone.clone(),
                phone: Some(phone.clone()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some("Legacy Blocked".to_owned()),
                details: None,
                source: ObservationSource::Snapshot,
                line_phone: None,
                observed_at: T0 + 300,
            }],
        )
        .expect("applies legacy contact");
    let contact_id = r.channel_contact_id(integration, &phone);
    let before = r.counts();
    let (status, body) = r
        .call(
            Method::POST,
            &r.org_path(&format!("/contacts/{contact_id}/conversations")),
            &bob,
            Some(json!({
                "integration_id": integration.to_string(),
                "text": "blocked",
                "client_message_id": "legacy-blocked",
            })),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(error_code(&body), "rate_limited");
    assert_eq!(r.fake.check_calls(), 10);
    assert_eq!(r.counts(), before);
}
