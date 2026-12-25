use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use poph_evolution::SECRET_HEADER;
use poph_server::ServerState;
use poph_server::cipher::CipherKey;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime, channels_from_config};
use poph_store::{NewAgent, NewOrg, Page, Store};
use poph_types::config::{EvolutionConfig, EvolutionInstanceConfig, GlobalTokenConfig};
use poph_types::{AgentId, HarnessConfig, IntegrationId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tracing_subscriber::fmt::MakeWriter;

const TOKEN_GLOBAL: &str = "pophg_teste-global-hr44b";
const EVO_KEY: &str = "chave-evo-hr44b-ABC123";
const WEBHOOK_SECRET: &str = "segredo-webhook-hr44b";
const SECRET_VAR: &str = "POPH_EVO_SECRET_HR44B";
const PHONE: &str = "5511999990000";
const OWNER_PHONE: &str = "5511888880000";
const CIPHER_TEST_VALUE: &str = "wa04-test-cipher-key";

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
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

#[derive(Debug)]
struct Instance {
    exists: bool,
    open_conversation: bool,
    created: usize,
    pairings: usize,
    states: usize,
    deslogadas: usize,
    logout_requests: usize,
    fail_on_create: bool,
    fail_on_settings: bool,
    fail_on_webhook: bool,
    empty_pairings: usize,
    instance_name: Option<String>,
    owner_jid: Option<String>,
    created_bodies: Vec<Value>,
    settings_calls: Vec<(String, Value)>,
    webhook_calls: Vec<(String, Value)>,
    sequence: Vec<String>,
    key: String,
    deleted: usize,
    delete_calls: Vec<String>,
    pairing_code: Option<String>,
    create_pairing_code: Option<String>,
    fail_on_delete: bool,
    fail_on_logout: Option<(u16, String)>,
    fetch_still_present_polls: usize,
    fetch_top_level_shape: bool,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            exists: false,
            open_conversation: false,
            created: 0,
            pairings: 0,
            states: 0,
            deslogadas: 0,
            logout_requests: 0,
            fail_on_create: false,
            fail_on_settings: false,
            fail_on_webhook: false,
            empty_pairings: 0,
            instance_name: None,
            owner_jid: Some(format!("{OWNER_PHONE}@s.whatsapp.net")),
            created_bodies: Vec::new(),
            settings_calls: Vec::new(),
            webhook_calls: Vec::new(),
            sequence: Vec::new(),
            key: EVO_KEY.to_owned(),
            deleted: 0,
            delete_calls: Vec::new(),
            pairing_code: Some("ABCD-1234".to_owned()),
            create_pairing_code: None,
            fail_on_delete: false,
            fail_on_logout: None,
            fetch_still_present_polls: 0,
            fetch_top_level_shape: false,
        }
    }
}

#[derive(Clone, Default)]
struct FakeEvolution(Arc<Mutex<Instance>>);

impl FakeEvolution {
    fn with<T>(&self, f: impl FnOnce(&mut Instance) -> T) -> T {
        f(&mut self.0.lock().expect("fake Evolution state"))
    }
    fn read<T>(&self, f: impl FnOnce(&Instance) -> T) -> T {
        f(&self.0.lock().expect("fake Evolution state"))
    }
    fn accepts(&self, headers: &HeaderMap) -> bool {
        let presented = headers.get("apikey").and_then(|value| value.to_str().ok());
        presented.is_some_and(|value| self.read(|state| state.key == value))
    }
}

fn authorized(evo: &FakeEvolution, headers: &HeaderMap) -> bool {
    evo.accepts(headers)
}

async fn create(
    State(evo): State<FakeEvolution>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|instance| {
        instance.created += 1;
        let name = body["instanceName"].as_str().unwrap_or("loja").to_owned();
        instance.sequence.push(format!("create:{name}"));
        let has_number = body.get("number").is_some();
        instance.created_bodies.push(body);
        if instance.fail_on_create {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "message": format!("apikey {} refused for the number {PHONE}", instance.key)
                })),
            );
        }
        if instance.exists {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "status": 403,
                    "error": "Forbidden",
                    "response": {"message": [format!("This name \"{name}\" is already in use.")]},
                })),
            );
        }
        instance.exists = true;
        instance.instance_name = Some(name.clone());
        let mut response = json!({"instance": {"instanceName": name, "status": "created"}});
        if has_number && let Some(create_code) = instance.create_pairing_code.clone() {
            response["qrcode"] = json!({
                "pairingCode": create_code,
                "code": "2@codigo-do-qr",
                "base64": "data:image/png;base64,QR-DE-TESTE",
                "count": 1,
            });
        }
        (StatusCode::CREATED, Json(response))
    })
}

async fn settings(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.sequence.push(format!("settings:{instance}"));
        state.settings_calls.push((instance, body));
        if state.fail_on_settings {
            return if state.settings_calls.len() <= 2 {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"message": "settings first failure"})),
                )
            } else {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({"message": "settings second failure"})),
                )
            };
        }
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn webhook_set(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.sequence.push(format!("webhook:{instance}"));
        state.webhook_calls.push((instance, body));
        if state.fail_on_webhook {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"message": "Webhook refused"})),
            );
        }
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn fetch_instances(
    State(evo): State<FakeEvolution>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        let present_name = if state.fetch_still_present_polls > 0 {
            state.fetch_still_present_polls -= 1;
            state.instance_name.clone()
        } else if state.exists {
            state.owner_jid.clone().map(|_| {
                state
                    .instance_name
                    .clone()
                    .unwrap_or_else(|| "loja".to_owned())
            })
        } else {
            None
        };
        let Some(name) = present_name else {
            return (StatusCode::OK, Json(json!([])));
        };
        if state.fetch_top_level_shape {
            let owner_jid = state.owner_jid.clone().unwrap_or_default();
            return (
                StatusCode::OK,
                Json(json!([{"instanceName": name, "ownerJid": owner_jid}])),
            );
        }
        let owner_jid = state.owner_jid.clone().unwrap_or_default();
        (
            StatusCode::OK,
            Json(json!([{"instance": {"instanceName": name, "ownerJid": owner_jid}}])),
        )
    })
}

async fn conectar(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.pairings += 1;
        state.sequence.push(format!("connect:{instance}"));
        if state.empty_pairings > 0 {
            state.empty_pairings -= 1;
            return (StatusCode::OK, Json(json!({})));
        }
        if !state.exists {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        let mut response = json!({
            "instance": instance,
            "base64": "data:image/png;base64,QR-DE-TESTE",
            "code": "2@codigo-do-qr",
            "count": 3,
        });
        if let Some(pairing_code) = &state.pairing_code {
            response["pairingCode"] = json!(pairing_code);
        }
        (StatusCode::OK, Json(response))
    })
}

async fn connection_state(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.states += 1;
        if !state.exists {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        let open_flag = state.open_conversation;
        (
            StatusCode::OK,
            Json(json!({
                "instance": {
                    "instanceName": instance,
                    "state": if open_flag { "open" } else { "close" },
                }
            })),
        )
    })
}

async fn disconnect(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.logout_requests += 1;
        state.deslogadas += 1;
        state.sequence.push(format!("logout:{instance}"));
        if let Some((status, message)) = &state.fail_on_logout {
            let code = StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_REQUEST);
            return (code, Json(json!({"message": message})));
        }
        state.open_conversation = false;
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn delete_instance(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&evo, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.deleted += 1;
        state.delete_calls.push(instance.clone());
        state.sequence.push(format!("delete:{instance}"));
        if state.fail_on_delete {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"message": "delete refused"})),
            );
        }
        if !state.exists {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        state.exists = false;
        state.open_conversation = false;
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn bind_loopback() -> tokio::net::TcpListener {
    tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port")
}

async fn start_fake_evolution(key: &str) -> (String, FakeEvolution) {
    let evo = FakeEvolution::default();
    evo.with(|state| state.key = key.to_owned());
    let router = Router::new()
        .route("/instance/create", post(create))
        .route("/instance/connect/{instance}", get(conectar))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .route("/instance/logout/{instance}", delete(disconnect))
        .route("/instance/delete/{instance}", delete(delete_instance))
        .route("/instance/fetchInstances", get(fetch_instances))
        .route("/settings/set/{instance}", post(settings))
        .route("/webhook/set/{instance}", post(webhook_set))
        .with_state(evo.clone());
    let listener = bind_loopback().await;
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), evo)
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    declared_instance: String,
    loose_integration: IntegrationId,
    sms_integration: IntegrationId,
    evo: FakeEvolution,
    evo_key: String,
    logs: Arc<Mutex<Vec<u8>>>,
    cipher: CipherKey,
    disable: Option<oneshot::Sender<()>>,
}

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash argon2")
        .to_string()
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::new_full(label, None, false, true).await
    }

    async fn new_with_webhook(label: &str, webhook_base_url: &str) -> Self {
        Self::new_full(label, Some(webhook_base_url), true, true).await
    }

    async fn new_without_evolution(label: &str) -> Self {
        Self::new_full(label, None, false, false).await
    }

    async fn new_full(
        label: &str,
        webhook_base_url: Option<&str>,
        use_cipher: bool,
        with_runtime: bool,
    ) -> Self {
        let logs = captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-whatsapp-admin-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Loja WhatsApp".to_owned(),
                slug: "loja-whatsapp".to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Attendant".to_owned(),
                    slug: "atendente".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        let loose_integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the loose integration")
            .id
            .parse()
            .expect("id of the loose integration");
        let sms_integration: IntegrationId = store
            .create_integration(org, agent, "sms".to_owned(), "active".to_owned())
            .expect("creates the sms integration")
            .id
            .parse()
            .expect("id of the sms integration");

        let evo_key = format!("{EVO_KEY}-{org}");
        let (url_evo, evo) = start_fake_evolution(&evo_key).await;
        config.evolution = Some(EvolutionConfig {
            url_base: url_evo.clone(),
            webhook_base_url: webhook_base_url.map(str::to_owned),
            instances: vec![EvolutionInstanceConfig {
                org_id: org.to_string(),
                instance: "loja".to_owned(),
                integration_id: integration.to_string(),
                secret_env: SECRET_VAR.to_owned(),
            }],
            ..Default::default()
        });
        config
            .validate()
            .expect("configuration with a valid Evolution");

        let channels: Vec<EvolutionChannel> =
            channels_from_config(&config, Some(Secret::new(evo_key.clone())), &|variable| {
                (variable == SECRET_VAR).then(|| WEBHOOK_SECRET.to_owned())
            })
            .expect("channels of the configuration");
        let declared_instance = config
            .evolution
            .as_ref()
            .and_then(|evolution| evolution.instances.first())
            .map(|instance| instance.instance.clone())
            .expect("declared instance");
        assert_eq!(
            channels.len(),
            1,
            "only the declared instance becomes a channel"
        );

        let cipher = CipherKey::derive(CIPHER_TEST_VALUE).expect("test cipher key");
        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_encryption_key(use_cipher.then(|| cipher.clone()))
            .with_evolution_channels(channels);
        let state = if with_runtime {
            state.with_evolution_runtime(
                EvolutionRuntime::new(url_evo.clone(), Secret::new(evo_key.clone()))
                    .expect("ambiente da Evolution"),
            )
        } else {
            state
        };

        let listener = bind_loopback().await;
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            folder,
            store,
            org,
            agent,
            integration,
            declared_instance,
            loose_integration,
            sms_integration,
            evo,
            evo_key,
            logs,
            cipher,
            disable: Some(disable),
        };
        scenario.wait_for_start().await;
        scenario.settle_startup(webhook_base_url.is_some()).await;
        scenario
    }

    async fn settle_startup(&self, expect_webhooks: bool) {
        if expect_webhooks {
            let expected_startup_webhooks = 2;
            for _ in 0..500 {
                if self.evo.read(|e| e.webhook_calls.len()) >= expected_startup_webhooks {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(
                self.evo.read(|e| e.webhook_calls.len()) >= expected_startup_webhooks,
                "startup webhook registration did not settle: {:?}",
                self.evo.read(|e| e.webhook_calls.clone())
            );
        }
        self.evo.with(|state| {
            state.sequence.clear();
            state.webhook_calls.clear();
            state.settings_calls.clear();
            state.created_bodies.clear();
            state.created = 0;
            state.pairings = 0;
            state.states = 0;
            state.deslogadas = 0;
            state.logout_requests = 0;
            state.deleted = 0;
            state.delete_calls.clear();
            state.fetch_still_present_polls = 0;
            state.fetch_top_level_shape = false;
        });
    }

    async fn wait_for_start(&self) {
        for _ in 0..500 {
            if let Ok(r) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && r.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    fn route(&self, integration: IntegrationId, end: &str) -> String {
        format!(
            "/admin/v1/orgs/{}/agents/{}/integrations/{}/whatsapp/{end}",
            self.org, self.agent, integration
        )
    }

    fn integrations_route(&self) -> String {
        format!(
            "/admin/v1/orgs/{}/agents/{}/integrations",
            self.org, self.agent
        )
    }

    fn integration_route(&self, integration: IntegrationId) -> String {
        format!("{}/{}", self.integrations_route(), integration)
    }

    fn derived_instance(&self, integration: IntegrationId) -> String {
        format!(
            "poph-{}",
            integration.to_string().replace('-', "").to_lowercase()
        )
    }

    fn derived_secret(&self, integration: IntegrationId) -> String {
        self.cipher
            .webhook_secret(self.org, integration)
            .expose()
            .clone()
    }

    fn audit_count(&self, action: &str) -> usize {
        self.store
            .audit()
            .list(self.org, Page::default())
            .expect("org audit")
            .iter()
            .filter(|registration| registration.action == action)
            .count()
    }

    fn integration_id(&self, body: &Value) -> IntegrationId {
        body["id"]
            .as_str()
            .expect("integration id")
            .parse()
            .expect("integration id")
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> Response {
        let mut request_body = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request_body = request_body.bearer_auth(token);
        }
        if let Some(version) = if_match {
            request_body = request_body.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request_body = request_body.json(&value);
        }
        let response = request_body.send().await.expect("HTTP request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
    }

    fn stored_state(&self, integration: IntegrationId) -> String {
        self.store
            .get_integration(self.org, self.agent, integration)
            .expect("integration")
            .connection_state
    }

    fn version(&self, integration: IntegrationId) -> u64 {
        self.store
            .get_integration(self.org, self.agent, integration)
            .expect("integration")
            .version
    }

    async fn new_token(&self, org: OrgId, label: &str) -> String {
        let response = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({"label": label})),
                None,
            )
            .await;
        assert_eq!(response.status, StatusCode::CREATED, "{}", response.raw);
        response.body["value"]
            .as_str()
            .expect("token value")
            .to_owned()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

#[tokio::test]
async fn pairing_returns_qr_and_stores_state() {
    let c = Scenario::new("pareamento").await;
    let route = c.route(c.integration, "qrcode");

    let without_if_match = c.ask(Method::POST, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(without_if_match.status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(code(&without_if_match.body), "precondition_required");
    assert_eq!(c.evo.read(|e| e.created), 0, "nada foi criado na Evolution");

    let response = c
        .ask(
            Method::POST,
            &route,
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["instance"], "loja");
    assert_eq!(response.body["state"], "connecting");
    assert_eq!(response.body["connection_state"], "awaiting_scan");
    assert_eq!(
        response.body["qrcode"]["base64"],
        "data:image/png;base64,QR-DE-TESTE"
    );
    assert_eq!(response.body["qrcode"]["code"], "2@codigo-do-qr");
    assert_eq!(response.body["qrcode"]["count"], 3);
    assert_eq!(response.body["pairing_code"], "ABCD-1234");
    assert_eq!(response.body["phone"], OWNER_PHONE);
    assert_eq!(response.body["inbound"], "not_configured");
    assert_eq!(
        response.body["expires_at"],
        Value::Null,
        "Evolution does not inform a QR deadline"
    );
    assert!(
        !response.raw.contains(c.evo_key.as_str()),
        "the key may not come out"
    );
    assert!(!response.raw.contains(PHONE), "the number may not come out");

    assert_eq!(c.stored_state(c.integration), "awaiting_scan");
    assert_eq!(c.version(c.integration), 1, "state is not a version edit");

    let records = c
        .store
        .audit()
        .list(c.org, Page::default())
        .expect("org audit");
    let line = records
        .iter()
        .find(|registration| registration.action == "whatsapp_qrcode")
        .expect("registro de auditoria do pareamento");
    assert_eq!(line.entity, "integration");
    assert_eq!(
        line.entity_id.as_deref(),
        Some(c.integration.to_string().as_str())
    );
    assert!(
        !format!("{line:?}").contains("QR-DE-TESTE"),
        "the QR may not go to the audit"
    );
    assert_eq!(c.evo.read(|e| e.created), 1);
    assert_eq!(c.evo.read(|e| e.pairings), 1);

    let denovo = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(denovo.status, StatusCode::OK, "{}", denovo.raw);
    assert_eq!(c.evo.read(|e| e.created), 2, "tentou criar de novo");
    assert_eq!(c.evo.read(|e| e.pairings), 2);

    c.evo.with(|e| e.open_conversation = true);
    let connected = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["state"], "open");
    assert_eq!(connected.body["connection_state"], "connected");
    assert_eq!(connected.body["qrcode"], Value::Null);
    assert_eq!(c.stored_state(c.integration), "connected");
}

#[tokio::test]
async fn live_state_reflects_in_integration() {
    let c = Scenario::new("estado").await;
    let route = c.route(c.integration, "state");
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
    });

    let closed = c.ask(Method::GET, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert_eq!(closed.body["state"], "close");
    assert_eq!(closed.body["connection_state"], "disconnected");
    assert_eq!(c.stored_state(c.integration), "disconnected");

    c.evo.with(|e| e.open_conversation = true);
    let open_flag = c.ask(Method::GET, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(open_flag.status, StatusCode::OK, "{}", open_flag.raw);
    assert_eq!(open_flag.body["state"], "open");
    assert_eq!(open_flag.body["connection_state"], "connected");
    assert_eq!(open_flag.body["integration_id"], c.integration.to_string());
    assert_eq!(c.stored_state(c.integration), "connected");
    assert_eq!(
        c.version(c.integration),
        1,
        "reading the state does not change the version"
    );

    c.evo.with(|e| e.exists = false);
    let without_instance = c.ask(Method::GET, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(
        without_instance.status,
        StatusCode::OK,
        "{}",
        without_instance.raw
    );
    assert_eq!(without_instance.body["state"], "close");
    assert_eq!(without_instance.body["connection_state"], "disconnected");
    assert_eq!(without_instance.body["phone"], Value::Null);
    assert_eq!(without_instance.body["inbound"], "not_configured");
    assert_eq!(
        c.stored_state(c.integration),
        "disconnected",
        "a missing instance overwrites the last good state"
    );
}

#[tokio::test]
async fn disconnect_requires_if_match_and_calls_logout() {
    let c = Scenario::new("disconnect").await;
    let route = c.route(c.integration, "disconnect");
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = true;
    });

    let without_if_match = c.ask(Method::POST, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(without_if_match.status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(c.evo.read(|e| e.deslogadas), 0);

    c.store
        .update_integration(
            c.org,
            c.agent,
            c.integration,
            poph_store::IntegrationChange {
                version: 1,
                status: Some("inactive"),
                ..Default::default()
            },
        )
        .expect("edition by the concurrent API/CLI");
    assert_eq!(c.version(c.integration), 2);

    let old = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(old.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(code(&old.body), "version_conflict");
    assert_eq!(old.body["details"]["expected_version"], 1);
    assert_eq!(old.body["details"]["current_version"], 2);
    assert_eq!(c.evo.read(|e| e.deslogadas), 0, "nada foi desconectado");

    let certo = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(2))
        .await;
    assert_eq!(certo.status, StatusCode::OK, "{}", certo.raw);
    assert_eq!(certo.body["connection_state"], "disconnected");
    assert_eq!(certo.body["disconnected"], true);
    assert_eq!(c.evo.read(|e| e.deslogadas), 1);
    assert!(
        !c.evo.read(|e| e.open_conversation),
        "the device stays connected"
    );
    assert_eq!(c.stored_state(c.integration), "disconnected");
    assert_eq!(
        c.version(c.integration),
        2,
        "disconnecting does not raise the version"
    );
    let records = c
        .store
        .audit()
        .list(c.org, Page::default())
        .expect("org audit");
    assert!(
        records
            .iter()
            .any(|registration| registration.action == "whatsapp_disconnect"
                && registration.entity == "integration"),
        "the disconnection must stay in the audit"
    );
}

#[tokio::test]
async fn missing_integration_gives_404_on_three_routes() {
    let c = Scenario::new("inexistente").await;
    let solta = IntegrationId::generate();
    for (method, end) in [
        (Method::POST, "qrcode"),
        (Method::GET, "state"),
        (Method::POST, "disconnect"),
    ] {
        let response = c
            .ask(method, &c.route(solta, end), TOKEN_GLOBAL, None, Some(1))
            .await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "rota `{end}`: {}",
            response.raw
        );
        assert_eq!(code(&response.body), "not_found");
    }
    assert_eq!(c.evo.read(|e| e.created + e.deslogadas), 0);
}

#[tokio::test]
async fn unnamed_integration_returns_qr_and_registers_webhook() {
    let c = Scenario::new_with_webhook("unnamed-qr", "http://harness.test").await;
    let derived = c.derived_instance(c.loose_integration);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["instance"], derived);
    assert_eq!(response.body["connection_state"], "awaiting_scan");
    assert_eq!(response.body["state"], "connecting");
    assert!(
        response.body["qrcode"]["base64"]
            .as_str()
            .is_some_and(|value| !value.is_empty()),
        "{}",
        response.raw
    );
    assert_eq!(response.body["phone"], OWNER_PHONE);
    assert_eq!(response.body["inbound"], "ready");
    assert_eq!(c.stored_state(c.loose_integration), "awaiting_scan");

    let sequence = c.evo.read(|e| e.sequence.clone());
    let position = |entry: &str| {
        sequence
            .iter()
            .position(|call| call == entry)
            .unwrap_or_else(|| panic!("{entry} missing from {sequence:?}"))
    };
    assert!(
        position(&format!("create:{derived}")) < position(&format!("settings:{derived}")),
        "sequence: {sequence:?}"
    );
    assert!(
        position(&format!("settings:{derived}")) < position(&format!("webhook:{derived}")),
        "sequence: {sequence:?}"
    );
    assert!(
        position(&format!("webhook:{derived}")) < position(&format!("connect:{derived}")),
        "sequence: {sequence:?}"
    );

    let created = c.evo.read(|e| e.created_bodies.clone());
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["instanceName"], derived);
    assert_eq!(created[0]["groupsIgnore"], true);

    let settings = c.evo.read(|e| e.settings_calls.clone());
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].0, derived);
    assert_eq!(
        settings[0].1,
        json!({
            "rejectCall": false,
            "groupsIgnore": true,
            "alwaysOnline": false,
            "readMessages": false,
            "readStatus": false,
            "syncFullHistory": false,
        })
    );

    let webhook = c.evo.read(|e| e.webhook_calls.clone());
    assert_eq!(webhook.len(), 1);
    assert_eq!(webhook[0].0, derived);
    assert_eq!(
        webhook[0].1["webhook"]["url"],
        format!("http://harness.test/webhook/evolution/{}/{derived}", c.org)
    );
    assert_eq!(
        webhook[0].1["webhook"]["headers"][SECRET_HEADER],
        c.derived_secret(c.loose_integration)
    );
    let events: Vec<&str> = webhook[0].1["webhook"]["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(
        events,
        vec![
            "MESSAGES_UPSERT",
            "CONNECTION_UPDATE",
            "QRCODE_UPDATED",
            "CONTACTS_UPSERT"
        ]
    );
    assert_eq!(c.audit_count("whatsapp_qrcode"), 1);
}

#[tokio::test]
async fn second_click_succeeds_when_instance_already_exists() {
    let c = Scenario::new("second-click").await;
    let route = c.route(c.loose_integration, "qrcode");
    let first = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);

    let second = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    assert_eq!(second.body["connection_state"], "awaiting_scan");
    assert!(
        second.body["qrcode"]["base64"]
            .as_str()
            .is_some_and(|value| !value.is_empty()),
        "{}",
        second.raw
    );
    assert_eq!(c.evo.read(|e| e.created), 2);
    assert_eq!(c.evo.read(|e| e.pairings), 2);
    assert_eq!(
        c.audit_count("whatsapp_qrcode"),
        1,
        "a refresh does not audit again"
    );
}

#[tokio::test]
async fn webhook_registration_failure_answers_502_without_audit() {
    let c = Scenario::new_with_webhook("webhook-fail", "http://harness.test").await;
    c.evo.with(|e| e.fail_on_webhook = true);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "webhook_registration_failed");
    assert_eq!(response.body["details"]["operation"], "webhook");
    assert_eq!(response.body["details"]["evolution_status"], 500);
    assert_eq!(c.audit_count("whatsapp_qrcode"), 0);
}

#[tokio::test]
async fn instance_settings_failure_answers_502_without_audit() {
    let c = Scenario::new("settings-fail").await;
    c.evo.with(|e| e.fail_on_settings = true);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "evolution_refused");
    assert_eq!(response.body["details"]["evolution_status"], 503);
    assert!(
        response.body["message"]
            .as_str()
            .is_some_and(|message| message.contains("settings second failure")),
        "{}",
        response.raw
    );
    assert_eq!(
        c.evo.read(|e| e.settings_calls.len()),
        4,
        "two attempts, each retried once by the client"
    );
    assert_eq!(c.audit_count("whatsapp_qrcode"), 0);
}

#[tokio::test]
async fn empty_pairing_response_is_retried() {
    let c = Scenario::new("empty-pairing").await;
    c.evo.with(|e| e.empty_pairings = 2);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["connection_state"], "awaiting_scan");
    assert_eq!(c.evo.read(|e| e.pairings), 3);
}

#[tokio::test]
async fn persistently_empty_pairing_response_answers_502() {
    let c = Scenario::new("empty-pairing-always").await;
    c.evo.with(|e| e.empty_pairings = 99);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "evolution_without_qr");
    assert_eq!(c.evo.read(|e| e.pairings), 3);
    assert_eq!(c.audit_count("whatsapp_qrcode"), 0);
}

#[tokio::test]
async fn qrcode_and_state_carry_phone_and_inbound() {
    let c = Scenario::new("d7-fields").await;
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some("loja".to_owned());
    });
    let state = c
        .ask(
            Method::GET,
            &c.route(c.integration, "state"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["phone"], OWNER_PHONE);
    assert_eq!(state.body["inbound"], "not_configured");

    c.evo.with(|e| e.owner_jid = None);
    let without_owner = c
        .ask(
            Method::GET,
            &c.route(c.integration, "state"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(
        without_owner.status,
        StatusCode::OK,
        "{}",
        without_owner.raw
    );
    assert_eq!(without_owner.body["phone"], Value::Null);
    assert_eq!(without_owner.body["inbound"], "not_configured");

    let ready = Scenario::new_with_webhook("d7-ready", "http://harness.test").await;
    ready.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some("loja".to_owned());
    });
    let webhooks_before = ready.evo.read(|e| e.webhook_calls.len());
    let ready_state = ready
        .ask(
            Method::GET,
            &ready.route(ready.integration, "state"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(ready_state.status, StatusCode::OK, "{}", ready_state.raw);
    assert_eq!(ready_state.body["inbound"], "ready");
    assert_eq!(ready_state.body["phone"], OWNER_PHONE);
    assert_eq!(
        ready.evo.read(|e| e.webhook_calls.len()),
        webhooks_before,
        "reading the state does not register the webhook: {:?}",
        ready.evo.read(|e| e.webhook_calls.clone())
    );
}

#[tokio::test]
async fn state_on_missing_instance_answers_disconnected() {
    let c = Scenario::new("missing-instance-state").await;
    let route = c.route(c.integration, "state");
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = true;
        e.instance_name = Some("loja".to_owned());
    });
    let connected = c.ask(Method::GET, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");

    c.evo.with(|e| e.exists = false);
    let missing = c.ask(Method::GET, &route, TOKEN_GLOBAL, None, None).await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.raw);
    assert_eq!(missing.body["state"], "close");
    assert_eq!(missing.body["connection_state"], "disconnected");
    assert_eq!(missing.body["phone"], Value::Null);
    assert_eq!(missing.body["inbound"], "not_configured");
    assert_eq!(c.stored_state(c.integration), "disconnected");
}

#[tokio::test]
async fn instance_name_validation_on_create_and_update() {
    let c = Scenario::new("name-validation").await;
    let route = c.integrations_route();

    let invalid = c
        .ask(
            Method::POST,
            &route,
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": "a/b" },
            })),
            None,
        )
        .await;
    assert_eq!(
        invalid.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        invalid.raw
    );
    assert_eq!(code(&invalid.body), "invalid_instance_name");

    let created = c
        .ask(
            Method::POST,
            &route,
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": "e2e-wa-2" },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let created_id = c.integration_id(&created.body);

    let taken = c
        .ask(
            Method::POST,
            &route,
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": "e2e-wa-2" },
            })),
            None,
        )
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT, "{}", taken.raw);
    assert_eq!(code(&taken.body), "instance_name_taken");
    assert_eq!(
        taken.body["details"]["integration_id"],
        created_id.to_string()
    );

    let foreign = format!("poph-{}", c.loose_integration.to_string().replace('-', ""));
    let reserved = c
        .ask(
            Method::POST,
            &route,
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": foreign },
            })),
            None,
        )
        .await;
    assert_eq!(
        reserved.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reserved.raw
    );
    assert_eq!(code(&reserved.body), "instance_name_reserved");

    let loose_route = c.integration_route(c.loose_integration);
    let bad_patch = c
        .ask(
            Method::PATCH,
            &loose_route,
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": "a/b" } })),
            Some(1),
        )
        .await;
    assert_eq!(
        bad_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        bad_patch.raw
    );
    assert_eq!(code(&bad_patch.body), "invalid_instance_name");

    let taken_patch = c
        .ask(
            Method::PATCH,
            &loose_route,
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": "e2e-wa-2" } })),
            Some(1),
        )
        .await;
    assert_eq!(
        taken_patch.status,
        StatusCode::CONFLICT,
        "{}",
        taken_patch.raw
    );
    assert_eq!(code(&taken_patch.body), "instance_name_taken");
    assert_eq!(
        taken_patch.body["details"]["integration_id"],
        created_id.to_string()
    );

    let reserved_patch = c
        .ask(
            Method::PATCH,
            &loose_route,
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": "poph-automatico" } })),
            Some(1),
        )
        .await;
    assert_eq!(
        reserved_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reserved_patch.raw
    );
    assert_eq!(code(&reserved_patch.body), "instance_name_reserved");

    let own_derived = c.derived_instance(c.loose_integration);
    let own_patch = c
        .ask(
            Method::PATCH,
            &loose_route,
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": own_derived.clone() } })),
            Some(1),
        )
        .await;
    assert_eq!(own_patch.status, StatusCode::OK, "{}", own_patch.raw);
    assert_eq!(
        own_patch.body["configuration"]["evolution_instance_name"],
        own_derived
    );
    assert_eq!(c.version(c.loose_integration), 2);

    let again_patch = c
        .ask(
            Method::PATCH,
            &loose_route,
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": own_derived } })),
            Some(2),
        )
        .await;
    assert_eq!(again_patch.status, StatusCode::OK, "{}", again_patch.raw);

    let qr = c
        .ask(
            Method::POST,
            &c.route(c.integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    assert_eq!(qr.body["instance"], "loja");
}

#[tokio::test]
async fn non_whatsapp_integration_gives_409() {
    let c = Scenario::new("sms").await;
    let response = c
        .ask(
            Method::POST,
            &c.route(c.sms_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(code(&response.body), "integration_not_whatsapp");
    assert_eq!(response.body["details"]["kind"], "sms");
}

#[tokio::test]
async fn secret_and_number_do_not_leak_in_response_or_log() {
    let c = Scenario::new("secret").await;
    c.evo.with(|e| e.fail_on_create = true);
    let response = c
        .ask(
            Method::POST,
            &c.route(c.integration, "qrcode"),
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "evolution_refused");
    assert!(
        !response.raw.contains(c.evo_key.as_str()),
        "a chave vazou na resposta: {}",
        response.raw
    );
    assert!(
        !response.raw.contains(PHONE),
        "the number leaked in the response: {}",
        response.raw
    );
    let logs = String::from_utf8_lossy(&c.logs.lock().unwrap().clone()).into_owned();
    assert!(
        !logs.contains(c.evo_key.as_str()),
        "a chave vazou no log do servidor"
    );
    assert!(!logs.contains(PHONE), "the number leaked in the server log");
    assert_eq!(c.stored_state(c.integration), "disconnected");
}

#[tokio::test]
async fn other_org_token_gives_403() {
    let c = Scenario::new("other-org").await;
    let other = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Another Store".to_owned(),
            slug: "other-store".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the other org")
        .id;
    let token = c.new_token(other, "other org").await;
    for (method, end) in [
        (Method::POST, "qrcode"),
        (Method::GET, "state"),
        (Method::POST, "disconnect"),
    ] {
        let response = c
            .ask(method, &c.route(c.integration, end), &token, None, Some(1))
            .await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "rota `{end}`: {}",
            response.raw
        );
    }
    assert_eq!(c.evo.read(|e| e.created + e.deslogadas), 0);
}

#[tokio::test]
async fn create_provisions_the_instance_and_repeating_name_is_taken() {
    let c = Scenario::new("provisiona").await;
    let route = c.integrations_route();
    let body = json!({
        "kind": "whatsapp",
        "config_json": { "evolution_instance_name": "e2e-wa-1" },
    });

    let created = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, Some(body.clone()), None)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(
        created.body["configuration"]["evolution_instance_name"],
        "e2e-wa-1"
    );
    assert_eq!(c.evo.read(|e| e.created), 1, "provisionou na Evolution");
    let first_id = c.integration_id(&created.body);

    let again = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, Some(body), None)
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT, "{}", again.raw);
    assert_eq!(code(&again.body), "instance_name_taken");
    assert_eq!(
        again.body["details"]["integration_id"],
        first_id.to_string()
    );
    assert_eq!(
        c.evo.read(|e| e.created),
        1,
        "a taken name is refused before provisioning"
    );

    let id = first_id;
    let qr = c
        .ask(
            Method::POST,
            &c.route(id, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    assert_eq!(qr.body["instance"], "e2e-wa-1");
    assert_eq!(qr.body["connection_state"], "awaiting_scan");

    let state = c
        .ask(Method::GET, &c.route(id, "state"), TOKEN_GLOBAL, None, None)
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["instance"], "e2e-wa-1");
}

#[tokio::test]
async fn evolution_failure_does_not_store_a_half_written_integration() {
    let c = Scenario::new("provisiona-falha").await;
    let before = c
        .store
        .list_integrations(c.org, c.agent, Page::default())
        .expect("org integrations")
        .len();
    c.evo.with(|e| e.fail_on_create = true);

    let response = c
        .ask(
            Method::POST,
            &c.integrations_route(),
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": "quebrada" },
            })),
            None,
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "evolution_refused");
    assert!(
        !response.raw.contains(c.evo_key.as_str()),
        "a chave vazou na resposta: {}",
        response.raw
    );
    let after = c
        .store
        .list_integrations(c.org, c.agent, Page::default())
        .expect("org integrations")
        .len();
    assert_eq!(after, before, "no integration was written half done");
}

#[tokio::test]
async fn declared_instance_name_cannot_be_claimed_by_another_integration() {
    let c = Scenario::new("declared-name-claim").await;
    let claimed = c
        .ask(
            Method::POST,
            &c.integrations_route(),
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "evolution_instance_name": "loja" },
            })),
            None,
        )
        .await;
    assert_eq!(claimed.status, StatusCode::CONFLICT, "{}", claimed.raw);
    assert_eq!(code(&claimed.body), "instance_name_taken");
    assert_eq!(
        claimed.body["details"]["integration_id"],
        c.integration.to_string()
    );
    assert_eq!(
        c.evo.read(|e| e.created),
        0,
        "a claimed name is never provisioned"
    );

    let loose_claim = c
        .ask(
            Method::PATCH,
            &c.integration_route(c.loose_integration),
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": "loja" } })),
            Some(1),
        )
        .await;
    assert_eq!(
        loose_claim.status,
        StatusCode::CONFLICT,
        "{}",
        loose_claim.raw
    );
    assert_eq!(code(&loose_claim.body), "instance_name_taken");
    assert_eq!(
        loose_claim.body["details"]["integration_id"],
        c.integration.to_string()
    );

    let own = c
        .ask(
            Method::PATCH,
            &c.integration_route(c.integration),
            TOKEN_GLOBAL,
            Some(json!({ "config_json": { "evolution_instance_name": "loja" } })),
            Some(1),
        )
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.raw);
    assert_eq!(own.body["configuration"]["evolution_instance_name"], "loja");
}

#[tokio::test]
async fn pairing_with_number_recreates_and_returns_create_code() {
    let c = Scenario::new("pairing-recreate").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some(derived.clone());
        e.create_pairing_code = Some("WXYZ-9876".to_owned());
        e.pairing_code = None;
    });
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["pairing_code"], "WXYZ-9876");
    assert_eq!(response.body["pairing_note"], Value::Null);
    assert_eq!(response.body["connection_state"], "awaiting_scan");
    assert!(!response.raw.contains(PHONE), "the number may not come out");
    assert_eq!(c.evo.read(|e| e.deleted), 1);
    assert_eq!(
        c.evo.read(|e| e.delete_calls.clone()),
        vec![derived.clone()]
    );
    let sequence = c.evo.read(|e| e.sequence.clone());
    let delete_at = sequence
        .iter()
        .position(|call| call == &format!("delete:{derived}"))
        .unwrap_or_else(|| panic!("delete missing from {sequence:?}"));
    let create_at = sequence
        .iter()
        .position(|call| call == &format!("create:{derived}"))
        .unwrap_or_else(|| panic!("create missing from {sequence:?}"));
    assert!(delete_at < create_at, "sequence: {sequence:?}");
    let created = c.evo.read(|e| e.created_bodies.clone());
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["number"], PHONE);

    let without_number = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(
        without_number.status,
        StatusCode::OK,
        "{}",
        without_number.raw
    );
    assert_eq!(c.evo.read(|e| e.deleted), 1, "no number means no recreate");
}

#[tokio::test]
async fn pairing_with_invalid_number_answers_422_without_recreating() {
    let c = Scenario::new("pairing-invalid-number").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some(derived);
    });
    for number in [
        "",
        " ",
        "1",
        "123456789",
        "1234567890123456",
        "55abc1199998888",
        "+5511999998888",
    ] {
        let response = c
            .ask(
                Method::POST,
                &c.route(c.loose_integration, "qrcode"),
                TOKEN_GLOBAL,
                Some(json!({"number": number})),
                Some(1),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "number `{number}`: {}",
            response.raw
        );
        assert_eq!(code(&response.body), "invalid_number");
        assert_eq!(response.body["details"]["field"], "number");
    }
    assert_eq!(c.evo.read(|e| e.deleted), 0);
    assert_eq!(c.evo.read(|e| e.created), 0);
}

#[tokio::test]
async fn pairing_with_number_without_code_answers_200_with_note() {
    let c = Scenario::new("pairing-no-code").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some(derived);
        e.pairing_code = None;
    });
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["pairing_code"], Value::Null);
    assert_eq!(response.body["pairing_note"], "unavailable");
    assert_eq!(
        response.body["qrcode"]["base64"],
        "data:image/png;base64,QR-DE-TESTE"
    );
    assert_eq!(c.evo.read(|e| e.deleted), 1);
    assert!(!response.raw.contains(PHONE), "the number may not come out");
}

#[tokio::test]
async fn disconnect_is_idempotent_when_missing_or_not_connected() {
    let c = Scenario::new("disconnect-idempotent").await;
    let route = c.route(c.integration, "disconnect");
    assert_eq!(c.audit_count("whatsapp_disconnect"), 0);

    c.evo.with(|e| {
        e.fail_on_logout = Some((404, "Instance does not exist".to_owned()));
    });
    let missing = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.raw);
    assert_eq!(missing.body["disconnected"], true);
    assert_eq!(missing.body["already"], "disconnected");
    assert_eq!(c.stored_state(c.integration), "disconnected");
    assert_eq!(c.audit_count("whatsapp_disconnect"), 0);

    c.evo.with(|e| {
        e.fail_on_logout = Some((400, "The \"loja\" instance is not connected".to_owned()));
    });
    let closed = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert_eq!(closed.body["disconnected"], true);
    assert_eq!(closed.body["already"], "disconnected");
    assert_eq!(c.audit_count("whatsapp_disconnect"), 0);

    c.evo.with(|e| {
        e.fail_on_logout = None;
        e.exists = true;
        e.open_conversation = true;
    });
    let connected = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, None, Some(1))
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["disconnected"], true);
    assert!(connected.body.get("already").is_none(), "{}", connected.raw);
    assert_eq!(c.audit_count("whatsapp_disconnect"), 1);
    assert_eq!(c.evo.read(|e| e.deslogadas), 3);
}

#[tokio::test]
async fn delete_integration_cleans_evolution_session() {
    let c = Scenario::new("delete-cleanup").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = true;
        e.instance_name = Some(derived.clone());
    });
    let response = c
        .ask(
            Method::DELETE,
            &c.integration_route(c.loose_integration),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["deleted"], true);
    assert_eq!(response.body["details"]["evolution"], "cleaned");
    assert_eq!(
        c.evo.read(|e| e.delete_calls.clone()),
        vec![derived.clone()]
    );
    let sequence = c.evo.read(|e| e.sequence.clone());
    let logout_at = sequence
        .iter()
        .position(|call| call == &format!("logout:{derived}"))
        .unwrap_or_else(|| panic!("logout missing from {sequence:?}"));
    let delete_at = sequence
        .iter()
        .position(|call| call == &format!("delete:{derived}"))
        .unwrap_or_else(|| panic!("delete missing from {sequence:?}"));
    assert!(logout_at < delete_at, "sequence: {sequence:?}");
    assert!(
        c.store
            .get_integration(c.org, c.agent, c.loose_integration)
            .is_err(),
        "the row must be gone"
    );

    let deleted_before = c.evo.read(|e| e.deleted);
    let logouts_before = c.evo.read(|e| e.deslogadas);
    let declared = c
        .ask(
            Method::DELETE,
            &c.integration_route(c.integration),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(declared.status, StatusCode::OK, "{}", declared.raw);
    assert_eq!(declared.body["deleted"], true);
    assert_eq!(declared.body["details"]["evolution"], "skipped_declared");
    assert_eq!(c.evo.read(|e| e.deleted), deleted_before);
    assert_eq!(c.evo.read(|e| e.deslogadas), logouts_before);
    assert!(
        c.store
            .get_integration(c.org, c.agent, c.integration)
            .is_err(),
        "the declared row must be gone"
    );
    assert_eq!(c.audit_count("delete"), 2);
}

#[tokio::test]
async fn delete_integration_evolution_failure_still_deletes_row() {
    let c = Scenario::new("delete-cleanup-fails").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = true;
        e.instance_name = Some(derived.clone());
        e.fail_on_delete = true;
    });
    let response = c
        .ask(
            Method::DELETE,
            &c.integration_route(c.loose_integration),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["deleted"], true);
    assert_eq!(response.body["details"]["evolution"], "failed");
    assert_eq!(c.evo.read(|e| e.delete_calls.clone()), vec![derived]);
    assert!(
        c.store
            .get_integration(c.org, c.agent, c.loose_integration)
            .is_err(),
        "an Evolution failure must not keep the row alive"
    );
}

#[tokio::test]
async fn pairing_number_code_from_connect_response() {
    let c = Scenario::new("pairing-connect-code").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some(derived);
        e.pairing_code = Some("CNDC-4321".to_owned());
    });
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["pairing_code"], "CNDC-4321");
    assert_eq!(response.body["pairing_note"], Value::Null);
    assert_eq!(c.evo.read(|e| e.deleted), 1);
    assert_eq!(c.evo.read(|e| e.pairings), 1);
}

#[tokio::test]
async fn recreate_waits_for_top_level_fetch_shape_to_vanish() {
    let c = Scenario::new("recreate-slow-vanish").await;
    let derived = c.derived_instance(c.loose_integration);
    c.evo.with(|e| {
        e.exists = true;
        e.open_conversation = false;
        e.instance_name = Some(derived.clone());
        e.fetch_top_level_shape = true;
        e.fetch_still_present_polls = 2;
    });
    let response = c
        .ask(
            Method::POST,
            &c.route(c.loose_integration, "qrcode"),
            TOKEN_GLOBAL,
            Some(json!({"number": PHONE})),
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["pairing_code"], "ABCD-1234");
    assert_eq!(c.evo.read(|e| e.deleted), 1);
    assert_eq!(
        c.evo.read(|e| e.fetch_still_present_polls),
        0,
        "the wait polls until the top-level instanceName vanishes"
    );
    let sequence = c.evo.read(|e| e.sequence.clone());
    let delete_at = sequence
        .iter()
        .position(|call| call == &format!("delete:{derived}"))
        .unwrap_or_else(|| panic!("delete missing from {sequence:?}"));
    let create_at = sequence
        .iter()
        .position(|call| call == &format!("create:{derived}"))
        .unwrap_or_else(|| panic!("create missing from {sequence:?}"));
    assert!(delete_at < create_at, "sequence: {sequence:?}");
}

#[tokio::test]
async fn disconnect_unrelated_error_keeps_error_mapping() {
    let c = Scenario::new("disconnect-busy").await;
    c.store
        .set_integration_connection_state(c.org, c.integration, "connected")
        .expect("sets the connected state");
    c.evo.with(|e| {
        e.fail_on_logout = Some((400, "instance is busy".to_owned()));
    });
    let response = c
        .ask(
            Method::POST,
            &c.route(c.integration, "disconnect"),
            TOKEN_GLOBAL,
            None,
            Some(1),
        )
        .await;
    assert_eq!(response.status, StatusCode::BAD_GATEWAY, "{}", response.raw);
    assert_eq!(code(&response.body), "evolution_refused");
    assert_eq!(response.body["details"]["evolution_status"], 400);
    assert!(
        response.body["message"]
            .as_str()
            .is_some_and(|message| message.contains("instance is busy")),
        "{}",
        response.raw
    );
    assert_eq!(c.stored_state(c.integration), "connected");
    assert_eq!(c.audit_count("whatsapp_disconnect"), 0);
    assert_eq!(c.evo.read(|e| e.deslogadas), 1);
}

#[tokio::test]
async fn delete_integration_skips_cross_org_declared_name() {
    let c = Scenario::new("delete-cross-org-declared").await;
    let other_org = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Other Store".to_owned(),
            slug: "other-delete-store".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the other org")
        .id;
    let other_agent = c
        .store
        .agents()
        .create(
            other_org,
            NewAgent {
                name: "Attendant".to_owned(),
                slug: "atendente-other".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the other agent")
        .id;
    let other_row = c
        .store
        .create_integration_with_config(
            other_org,
            other_agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "loja" }),
            None,
        )
        .expect("creates the other integration");
    let other_id: IntegrationId = other_row.id.parse().expect("integration id");
    let token = c.new_token(other_org, "other org delete").await;
    c.evo.with(|e| {
        e.exists = true;
        e.instance_name = Some("loja".to_owned());
    });
    let deleted_before = c.evo.read(|e| e.deleted);
    let logouts_before = c.evo.read(|e| e.deslogadas);
    let route = format!("/admin/v1/orgs/{other_org}/agents/{other_agent}/integrations/{other_id}");
    let response = c.ask(Method::DELETE, &route, &token, None, None).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["deleted"], true);
    assert_eq!(response.body["details"]["evolution"], "skipped_declared");
    assert_eq!(c.evo.read(|e| e.deleted), deleted_before);
    assert_eq!(c.evo.read(|e| e.deslogadas), logouts_before);
    assert!(
        c.store
            .get_integration(other_org, other_agent, other_id)
            .is_err(),
        "the cross-org row must be gone without touching the declared instance"
    );
}

#[tokio::test]
async fn delete_integration_without_client_skips_unconfigured() {
    let c = Scenario::new_without_evolution("delete-unconfigured").await;
    let response = c
        .ask(
            Method::DELETE,
            &c.integration_route(c.loose_integration),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
    assert_eq!(response.body["deleted"], true);
    assert_eq!(
        response.body["details"]["evolution"],
        "skipped_unconfigured"
    );
    assert!(
        c.store
            .get_integration(c.org, c.agent, c.loose_integration)
            .is_err(),
        "the row must be gone"
    );
    assert_eq!(c.evo.read(|e| e.deleted), 0);
    assert_eq!(c.evo.read(|e| e.deslogadas), 0);
    assert_eq!(c.audit_count("delete"), 1);
}

#[tokio::test]
async fn declared_instance_conflict_with_another_org_omits_the_uuid() {
    let c = Scenario::new("declared-name-cross-org").await;
    let org_b = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Another org".to_owned(),
            slug: "another-org-declared".to_owned(),
            config_json: String::new(),
        })
        .expect("org b")
        .id;
    let agent_b = c
        .store
        .agents()
        .create(
            org_b,
            NewAgent {
                name: "Agent B".to_owned(),
                slug: "agent-b".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("agent b")
        .id;
    let token_b = c.new_token(org_b, "org-b").await;
    let per_agent = format!("/admin/v1/orgs/{org_b}/agents/{agent_b}/integrations");
    let collection = format!("/admin/v1/orgs/{org_b}/integrations");
    let declared_instance = c.declared_instance.clone();
    for (route, body) in [
        (
            collection,
            json!({
                "kind": "whatsapp",
                "agent_id": agent_b.to_string(),
                "config_json": {"evolution_instance_name": declared_instance.clone()},
            }),
        ),
        (
            per_agent,
            json!({
                "kind": "whatsapp",
                "config_json": {"evolution_instance_name": declared_instance.clone()},
            }),
        ),
    ] {
        let response = c
            .ask(Method::POST, &route, &token_b, Some(body), None)
            .await;
        assert_eq!(response.status, StatusCode::CONFLICT, "{}", response.raw);
        assert_eq!(code(&response.body), "instance_name_taken");
        assert!(
            response.body["details"].get("integration_id").is_none(),
            "{}",
            response.raw
        );
        assert!(
            !response.raw.contains(&c.integration.to_string()),
            "{}",
            response.raw
        );
    }
    assert_eq!(c.evo.read(|state| state.created), 0);
    assert_eq!(c.evo.read(|state| state.logout_requests), 0);
}
