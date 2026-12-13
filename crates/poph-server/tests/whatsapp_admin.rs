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
use poph_server::ServerState;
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

#[derive(Debug, Default)]
struct Instance {
    exists: bool,
    open_conversation: bool,
    created: usize,
    pairings: usize,
    states: usize,
    deslogadas: usize,
    fail_on_create: bool,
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
}

fn authorized(headers: &HeaderMap) -> bool {
    headers.get("apikey").and_then(|value| value.to_str().ok()) == Some(EVO_KEY)
}

async fn create(State(evo): State<FakeEvolution>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|instance| {
        instance.created += 1;
        if instance.fail_on_create {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "message": format!("apikey {EVO_KEY} refused for the number {PHONE}")
                })),
            );
        }
        if instance.exists {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"message": "Instance \"loja\" already in use"})),
            );
        }
        instance.exists = true;
        (
            StatusCode::CREATED,
            Json(json!({"instance": {"instanceName": "loja", "status": "created"}})),
        )
    })
}

async fn conectar(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.pairings += 1;
        if !state.exists {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        (
            StatusCode::OK,
            Json(json!({
                "instance": instance,
                "base64": "data:image/png;base64,QR-DE-TESTE",
                "code": "2@codigo-do-qr",
                "count": 3,
                "pairingCode": "ABCD-1234",
            })),
        )
    })
}

async fn connection_state(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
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
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message": "Unauthorized"})),
        );
    }
    evo.with(|state| {
        state.deslogadas += 1;
        state.open_conversation = false;
    });
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn start_fake_evolution() -> (String, FakeEvolution) {
    let evo = FakeEvolution::default();
    let router = Router::new()
        .route("/instance/create", post(create))
        .route("/instance/connect/{instance}", get(conectar))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .route("/instance/logout/{instance}", delete(disconnect))
        .with_state(evo.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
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
    loose_integration: IntegrationId,
    sms_integration: IntegrationId,
    evo: FakeEvolution,
    logs: Arc<Mutex<Vec<u8>>>,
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

        let (url_evo, evo) = start_fake_evolution().await;
        config.evolution = Some(EvolutionConfig {
            url_base: url_evo.clone(),
            webhook_base_url: None,
            instances: vec![EvolutionInstanceConfig {
                org_id: org.to_string(),
                instance: "loja".to_owned(),
                integration_id: integration.to_string(),
                secret_env: SECRET_VAR.to_owned(),
            }],
        });
        config
            .validate()
            .expect("configuration with a valid Evolution");

        let channels: Vec<EvolutionChannel> = channels_from_config(
            &config,
            Some(Secret::new(EVO_KEY.to_owned())),
            &|variable| (variable == SECRET_VAR).then(|| WEBHOOK_SECRET.to_owned()),
        )
        .expect("channels of the configuration");
        assert_eq!(
            channels.len(),
            1,
            "only the declared instance becomes a channel"
        );

        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_channels(channels)
            .with_evolution_runtime(
                EvolutionRuntime::new(url_evo.clone(), Secret::new(EVO_KEY.to_owned()))
                    .expect("ambiente da Evolution"),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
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
            loose_integration,
            sms_integration,
            evo,
            logs,
            disable: Some(disable),
        };
        scenario.wait_for_start().await;
        scenario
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
    assert_eq!(
        response.body["expires_at"],
        Value::Null,
        "Evolution does not inform a QR deadline"
    );
    assert!(!response.raw.contains(EVO_KEY), "the key may not come out");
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
    assert_eq!(without_instance.status, StatusCode::BAD_GATEWAY);
    assert_eq!(code(&without_instance.body), "evolution_refused");
    assert_eq!(without_instance.body["details"]["evolution_status"], 404);
    assert_eq!(
        c.stored_state(c.integration),
        "connected",
        "an error does not overwrite the last good state"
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
async fn undeclared_instance_integration_gives_409() {
    let c = Scenario::new("without-instance").await;
    for (method, end) in [
        (Method::POST, "qrcode"),
        (Method::GET, "state"),
        (Method::POST, "disconnect"),
    ] {
        let response = c
            .ask(
                method,
                &c.route(c.loose_integration, end),
                TOKEN_GLOBAL,
                None,
                Some(1),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::CONFLICT,
            "rota `{end}`: {}",
            response.raw
        );
        assert_eq!(code(&response.body), "whatsapp_not_configured");
    }
    assert_eq!(c.evo.read(|e| e.created + e.deslogadas), 0);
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
        !response.raw.contains(EVO_KEY),
        "a chave vazou na resposta: {}",
        response.raw
    );
    assert!(
        !response.raw.contains(PHONE),
        "the number leaked in the response: {}",
        response.raw
    );
    let logs = String::from_utf8_lossy(&c.logs.lock().unwrap().clone()).into_owned();
    assert!(!logs.contains(EVO_KEY), "a chave vazou no log do servidor");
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
async fn create_provisions_the_instance_and_repeating_is_idempotent() {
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

    let again = c
        .ask(Method::POST, &route, TOKEN_GLOBAL, Some(body), None)
        .await;
    assert_eq!(again.status, StatusCode::CREATED, "{}", again.raw);
    assert_eq!(
        c.evo.read(|e| e.created),
        2,
        "it tried to create again and accepted the existing instance refusal"
    );

    let id = c.integration_id(&again.body);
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
        !response.raw.contains(EVO_KEY),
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
