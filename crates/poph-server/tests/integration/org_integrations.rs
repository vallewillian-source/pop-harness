use std::collections::BTreeMap;
use std::fs;
use std::path::{Path as StdPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_evolution::webhook::SECRET_HEADER;
use poph_server::CipherKey;
use poph_server::ServerState;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::{
    AgentChange, ConversationStatus, DepartmentChange, IntegrationOwner, NewAgent, NewConversation,
    NewDepartment, NewOrg, Status, Store,
};
use poph_types::config::{
    AuthLevel, AuthMode, EvolutionConfig, ExternalAuthConfig, GlobalTokenConfig,
};
use poph_types::{
    AgentId, ConversationId, DeclaredPlugin, DepartmentId, HarnessConfig, IntegrationId, OrgId,
    Secret,
};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const GLOBAL_TOKEN: &str = "pophg_test-global-csa04";
const EVO_KEY: &str = "csa04-evolution-key";
const PERMISSIVE_KIND: &str = "permissive";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-org-a";
const TENANT_B: &str = "tenant-org-b";
const TENANT_C: &str = "tenant-org-c";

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
        let now = SystemTime::now()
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
            "iat": now,
            "nbf": now - 30,
            "exp": now + 300,
        });
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn write_permissive_plugin(folder: &StdPath, kind: &str) -> PathBuf {
    let manifest = json!({
        "name": "Permissive plugin",
        "kind": kind,
        "version": "0.1.0-test",
        "protocol": 1,
        "capabilities": { "text": true },
        "limits": {},
        "configuration": {
            "type": "object",
            "properties": {},
            "additionalProperties": true
        },
        "secrets": {
            "type": "object",
            "properties": {},
            "additionalProperties": true
        }
    });
    let script = folder.join(format!("permissive_{kind}.py"));
    let code = format!(
        r#"import json, sys
manifest = json.loads({manifest:?})
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    message = json.loads(line)
    if message.get("type") == "handshake":
        print(json.dumps({{"type": "handshake_ok", "protocol": 1, "manifest": manifest}}), flush=True)
    elif message.get("type") == "shutdown":
        sys.exit(0)
"#,
        manifest = manifest.to_string()
    );
    fs::write(&script, code).expect("permissive plugin script");
    script
}

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

#[derive(Default)]
struct EvoInstance {
    open: bool,
}

#[derive(Default)]
struct EvoState {
    instances: BTreeMap<String, EvoInstance>,
    create_requests: usize,
    pairing_requests: usize,
    logout_requests: usize,
    delete_requests: usize,
    fetch_requests: usize,
    created: usize,
    pairings: usize,
    states: usize,
    logouts: usize,
    deleted: usize,
    empty_connect_replies: usize,
    fail_logout: bool,
    fail_delete: bool,
    state_override: Option<String>,
    fail_state: bool,
    webhook_requests: usize,
    webhook_instances: Vec<String>,
}

type GateSignal = Arc<tokio::sync::Notify>;
type Gate = (String, GateSignal, GateSignal);
type GateSlot = Arc<Mutex<Option<Gate>>>;

#[derive(Clone, Default)]
struct FakeEvolution {
    state: Arc<Mutex<EvoState>>,
    create_gate: GateSlot,
    connect_gate: GateSlot,
    delete_gate: GateSlot,
}

fn take_gate(gate: &Mutex<Option<Gate>>, instance: &str) -> Option<(GateSignal, GateSignal)> {
    let mut guard = gate.lock().expect("fake Evolution gate");
    if guard.as_ref().is_some_and(|(name, _, _)| name == instance) {
        let (_, entered, release) = guard.take().expect("gate armed");
        Some((entered, release))
    } else {
        None
    }
}

impl FakeEvolution {
    fn with<T>(&self, f: impl FnOnce(&mut EvoState) -> T) -> T {
        f(&mut self.state.lock().expect("fake Evolution state"))
    }

    fn read<T>(&self, f: impl FnOnce(&EvoState) -> T) -> T {
        f(&self.state.lock().expect("fake Evolution state"))
    }

    fn block_next_create(&self, instance: &str) -> (GateSignal, GateSignal) {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *self.create_gate.lock().expect("fake create gate") = Some((
            instance.to_owned(),
            Arc::clone(&entered),
            Arc::clone(&release),
        ));
        (entered, release)
    }

    fn block_next_connect(&self, instance: &str) -> (GateSignal, GateSignal) {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *self.connect_gate.lock().expect("fake connect gate") = Some((
            instance.to_owned(),
            Arc::clone(&entered),
            Arc::clone(&release),
        ));
        (entered, release)
    }

    fn block_next_delete(&self, instance: &str) -> (GateSignal, GateSignal) {
        let entered = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *self.delete_gate.lock().expect("fake delete gate") = Some((
            instance.to_owned(),
            Arc::clone(&entered),
            Arc::clone(&release),
        ));
        (entered, release)
    }
}

async fn create_instance(
    State(evo): State<FakeEvolution>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let name = body["instanceName"].as_str().unwrap_or("shop").to_owned();
    let response = evo.with(|state| {
        state.create_requests += 1;
        if state.instances.contains_key(&name) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "status": 403,
                    "error": "Forbidden",
                    "response": {"message": [format!("This name \"{name}\" is already in use.")]},
                })),
            );
        }
        state.instances.insert(name.clone(), EvoInstance::default());
        state.created += 1;
        (
            StatusCode::CREATED,
            Json(json!({"instance": {"instanceName": name, "status": "created"}})),
        )
    });
    if let Some((entered, release)) = take_gate(&evo.create_gate, &name) {
        entered.notify_one();
        release.notified().await;
    }
    response
}

async fn connect_instance(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    let response = evo.with(|state| {
        state.pairing_requests += 1;
        if !state.instances.contains_key(&instance) {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        state.pairings += 1;
        state
            .instances
            .get_mut(&instance)
            .expect("instance exists")
            .open = true;
        if state.empty_connect_replies > 0 {
            state.empty_connect_replies -= 1;
            return (StatusCode::OK, Json(json!({})));
        }
        (
            StatusCode::OK,
            Json(json!({
                "instance": instance,
                "base64": "data:image/png;base64,QR",
                "code": "2@code",
                "count": 3,
                "pairingCode": "ABCD-1234",
            })),
        )
    });
    if let Some((entered, release)) = take_gate(&evo.connect_gate, &instance) {
        entered.notify_one();
        release.notified().await;
    }
    response
}

async fn connection_state(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    evo.with(|state| {
        state.states += 1;
        let Some(instance_state) = state.instances.get(&instance) else {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        };
        if state.fail_state {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"message": "state refused"})),
            );
        }
        if let Some(raw) = state.state_override.clone() {
            if raw.is_empty() {
                return (StatusCode::OK, Json(json!({})));
            }
            return (
                StatusCode::OK,
                Json(json!({"instance": {"instanceName": instance, "state": raw}})),
            );
        }
        let state = if instance_state.open { "open" } else { "close" };
        (
            StatusCode::OK,
            Json(json!({"instance": {"instanceName": instance, "state": state}})),
        )
    })
}

async fn logout_instance(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    evo.with(|state| {
        state.logout_requests += 1;
        state.logouts += 1;
        if state.fail_logout {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"message": "logout failed"})),
            );
        }
        if let Some(instance_state) = state.instances.get_mut(&instance) {
            instance_state.open = false;
        }
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn delete_instance(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    let response = evo.with(|state| {
        state.delete_requests += 1;
        state.deleted += 1;
        if state.fail_delete {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"message": "delete failed"})),
            );
        }
        if state.instances.remove(&instance).is_none() {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"message": "Instance does not exist"})),
            );
        }
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    });
    if let Some((entered, release)) = take_gate(&evo.delete_gate, &instance) {
        entered.notify_one();
        release.notified().await;
    }
    response
}

async fn fetch_instances(State(evo): State<FakeEvolution>) -> (StatusCode, Json<Value>) {
    evo.with(|state| {
        state.fetch_requests += 1;
        (StatusCode::OK, Json(json!([])))
    })
}

async fn apply_settings(Path(_instance): Path<String>) -> (StatusCode, Json<Value>) {
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn set_webhook(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> (StatusCode, Json<Value>) {
    evo.with(|state| {
        state.webhook_requests += 1;
        state.webhook_instances.push(instance);
        (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
    })
}

async fn start_fake_evolution() -> (String, FakeEvolution) {
    let evo = FakeEvolution::default();
    let router = Router::new()
        .route("/instance/create", post(create_instance))
        .route("/instance/connect/{instance}", get(connect_instance))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .route("/instance/logout/{instance}", delete(logout_instance))
        .route("/instance/delete/{instance}", delete(delete_instance))
        .route("/instance/fetchInstances", get(fetch_instances))
        .route("/settings/set/{instance}", post(apply_settings))
        .route("/webhook/set/{instance}", post(set_webhook))
        .with_state(evo.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), evo)
}

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    org_a: OrgId,
    org_b: OrgId,
    org_c: OrgId,
    token_a: String,
    token_b: String,
    token_c: String,
    agent_a: AgentId,
    agent_b: AgentId,
    department_a: DepartmentId,
    archived_department_a: DepartmentId,
    department_b: DepartmentId,
    declared: Vec<(OrgId, IntegrationId, String)>,
    config: HarnessConfig,
    evolution_url: String,
    cipher: Option<CipherKey>,
    signer: Signer,
    evo: FakeEvolution,
    disable: Option<oneshot::Sender<()>>,
}

enum Declaration {
    Shared(String),
    Single(String),
    Foreign(String),
    Secret(String, String),
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::new_inner(label, None, false, false).await
    }

    async fn new_with_webhook(label: &str) -> Self {
        Self::new_inner(label, None, false, true).await
    }

    async fn new_with_shared_declaration(label: &str, shared: &str) -> Self {
        Self::new_inner(
            label,
            Some(Declaration::Shared(shared.to_owned())),
            false,
            false,
        )
        .await
    }

    async fn new_with_declared(label: &str, name: &str) -> Self {
        Self::new_inner(
            label,
            Some(Declaration::Single(name.to_owned())),
            false,
            false,
        )
        .await
    }

    async fn new_with_declared_secret(label: &str, name: &str, secret: &str) -> Self {
        Self::new_inner(
            label,
            Some(Declaration::Secret(name.to_owned(), secret.to_owned())),
            false,
            false,
        )
        .await
    }

    async fn new_with_foreign_declaration(label: &str, name: &str) -> Self {
        Self::new_inner(
            label,
            Some(Declaration::Foreign(name.to_owned())),
            false,
            false,
        )
        .await
    }

    async fn new_with_whatsapp_manifest(label: &str) -> Self {
        Self::new_inner(label, None, true, false).await
    }

    async fn new_inner(
        label: &str,
        declaration: Option<Declaration>,
        whatsapp_manifest: bool,
        webhook: bool,
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-org-integrations-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let (url, evo) = start_fake_evolution().await;
        let plugin_kind = if whatsapp_manifest {
            "whatsapp"
        } else {
            PERMISSIVE_KIND
        };
        let plugin_script = write_permissive_plugin(&folder, plugin_kind);
        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.server.port = 7484;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(GLOBAL_TOKEN),
        }];
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = ExternalAuthConfig {
            issuer: ISSUER.to_owned(),
            audience: AUDIENCE.to_owned(),
            jwks_file: Some(jwks),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("manager".to_owned(), AuthLevel::Write),
                ("admin".to_owned(), AuthLevel::Admin),
                ("owner".to_owned(), AuthLevel::Admin),
            ]),
            ..ExternalAuthConfig::default()
        };
        config.evolution = Some(EvolutionConfig {
            url_base: url.clone(),
            webhook_base_url: webhook.then(|| "http://harness.test".to_owned()),
            instances: Vec::new(),
            ..Default::default()
        });
        config.plugins.integrations.push(DeclaredPlugin {
            kind: plugin_kind.to_owned(),
            program: PathBuf::from("python3"),
            arguments: vec![plugin_script.display().to_string()],
        });
        config.validate().expect("valid configuration");
        let stored_config = config.clone();
        let evolution_url = url.clone();
        let cipher = webhook.then(|| CipherKey::derive("csa04-fix8-cipher").expect("cipher key"));

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org_a = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org A".to_owned(),
                    slug: "org-a".to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("org A")
            .id;
        let org_b = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org B".to_owned(),
                    slug: "org-b".to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT_B.to_owned()),
            )
            .expect("org B")
            .id;
        let org_c = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org C".to_owned(),
                    slug: "org-c".to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT_C.to_owned()),
            )
            .expect("org C")
            .id;
        let department_a = store
            .departments()
            .create(
                org_a,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: String::new(),
                },
            )
            .expect("department A")
            .id;
        let archived_department_a = store
            .departments()
            .create(
                org_a,
                NewDepartment {
                    name: "Old".to_owned(),
                    description: String::new(),
                },
            )
            .expect("archived department")
            .id;
        store
            .departments()
            .update(
                org_a,
                archived_department_a,
                1,
                DepartmentChange {
                    status: Some(Status::Archived),
                    ..DepartmentChange::default()
                },
            )
            .expect("archive department");
        let department_b = store
            .departments()
            .create(
                org_b,
                NewDepartment {
                    name: "Other".to_owned(),
                    description: String::new(),
                },
            )
            .expect("department B")
            .id;
        let agent_a = store
            .agents()
            .create(
                org_a,
                NewAgent {
                    name: "Attendant".to_owned(),
                    slug: "attendant".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent A")
            .id;
        let agent_b = store
            .agents()
            .create(
                org_b,
                NewAgent {
                    name: "Other attendant".to_owned(),
                    slug: "other-attendant".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent B")
            .id;
        let token_a = create_token(&store, org_a, "token-a");
        let token_b = create_token(&store, org_b, "token-b");
        let token_c = create_token(&store, org_c, "token-c");

        let mut state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_evolution_runtime(
                EvolutionRuntime::new(url, Secret::new(EVO_KEY.to_owned()))
                    .expect("evolution runtime"),
            );
        if let Some(key) = &cipher {
            state = state.with_encryption_key(Some(key.clone()));
        }
        let mut declared = Vec::new();
        if let Some(declaration) = declaration {
            let (name, targets, secret) = match declaration {
                Declaration::Shared(name) => (
                    name,
                    vec![(org_a, agent_a, org_a), (org_b, agent_b, org_b)],
                    None,
                ),
                Declaration::Single(name) => (name, vec![(org_a, agent_a, org_a)], None),
                Declaration::Foreign(name) => (name, vec![(org_b, agent_b, org_a)], None),
                Declaration::Secret(name, secret) => {
                    (name, vec![(org_a, agent_a, org_a)], Some(secret))
                }
            };
            let mut channels = Vec::new();
            for (row_org, agent, declared_org) in targets {
                let row = store
                    .create_integration_with_config(
                        row_org,
                        agent,
                        "whatsapp".to_owned(),
                        "active".to_owned(),
                        json!({}),
                        None,
                    )
                    .expect("declared integration");
                let id: IntegrationId = row.id.parse().expect("declared id");
                channels.push(EvolutionChannel {
                    org: declared_org,
                    instance: name.clone(),
                    integration: id,
                    secret: secret.as_ref().map(|value| Secret::new(value.clone())),
                    client: None,
                    attachment_limit: 0,
                });
                declared.push((declared_org, id, name.clone()));
            }
            state = state.with_evolution_channels(channels);
        }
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
                .expect("http client"),
            folder,
            store,
            org_a,
            org_b,
            org_c,
            token_a,
            token_b,
            token_c,
            agent_a,
            agent_b,
            department_a,
            archived_department_a,
            department_b,
            declared,
            config: stored_config,
            evolution_url,
            cipher,
            signer,
            evo,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn restart(&mut self, with_runtime: bool) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mut state =
            ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state");
        if with_runtime {
            state = state.with_evolution_runtime(
                EvolutionRuntime::new(self.evolution_url.clone(), Secret::new(EVO_KEY.to_owned()))
                    .expect("evolution runtime"),
            );
        }
        if let Some(key) = &self.cipher {
            state = state.with_encryption_key(Some(key.clone()));
        }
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
        self.base = format!("http://{address}");
        self.disable = Some(disable);
        self.wait_until_up().await;
    }

    async fn wait_until_up(&self) {
        let started = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn org_integrations(&self, org: OrgId) -> String {
        format!("/admin/v1/orgs/{org}/integrations")
    }

    fn org_integration(&self, org: OrgId, id: IntegrationId) -> String {
        format!("/admin/v1/orgs/{org}/integrations/{id}")
    }

    fn org_whatsapp(&self, org: OrgId, id: IntegrationId, end: &str) -> String {
        format!("/admin/v1/orgs/{org}/integrations/{id}/whatsapp/{end}")
    }

    fn external_token(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn shared_declaration(&self) -> (IntegrationId, IntegrationId, String) {
        assert_eq!(self.declared.len(), 2, "shared declaration scenario");
        (
            self.declared[0].1,
            self.declared[1].1,
            self.declared[0].2.clone(),
        )
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> Response {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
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

fn evolution_calls(c: &Scenario) -> (usize, usize, usize, usize, usize, usize, usize, usize) {
    c.evo.read(|state| {
        (
            state.create_requests,
            state.pairing_requests,
            state.logout_requests,
            state.delete_requests,
            state.states,
            state.created,
            state.logouts,
            state.deleted,
        )
    })
}

async fn spawned_patch(
    client: Client,
    url: String,
    token: String,
    body: Value,
    version: u64,
) -> (StatusCode, String) {
    let response = client
        .patch(url)
        .bearer_auth(token)
        .header("If-Match", version.to_string())
        .json(&body)
        .send()
        .await
        .expect("integration patch");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    (status, raw)
}

async fn spawned_delete(client: Client, url: String, token: String) -> (StatusCode, String) {
    let response = client
        .delete(url)
        .bearer_auth(token)
        .send()
        .await
        .expect("integration delete");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    (status, raw)
}

async fn spawned_post(
    client: Client,
    url: String,
    token: String,
    body: Value,
) -> (StatusCode, String) {
    let response = client
        .post(url)
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .expect("integration post");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    (status, raw)
}

async fn spawned_qr(
    client: Client,
    url: String,
    token: String,
    version: u64,
) -> (StatusCode, String) {
    let response = client
        .post(url)
        .bearer_auth(token)
        .header("If-Match", version.to_string())
        .send()
        .await
        .expect("qrcode request");
    let status = response.status();
    let raw = response.text().await.unwrap_or_default();
    (status, raw)
}

fn create_token(store: &Store, org: OrgId, label: &str) -> String {
    let secret = format!("secret-{label}");
    let hash = hash_argon2(&secret);
    let token = store
        .tokens()
        .create(Some(org), label, &hash)
        .expect("token");
    format!("poph_{}_{secret}", token.id)
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn conversation_updated_events(c: &Scenario, org: OrgId, id: ConversationId) -> usize {
    c.store
        .org_events()
        .list_since(org, None, 1_000)
        .expect("reads the org events")
        .into_iter()
        .filter(|event| event.conversation_id == Some(id) && event.kind == "conversation.updated")
        .count()
}

fn agent_change_audits(c: &Scenario, org: OrgId, id: IntegrationId) -> Vec<poph_store::AuditEntry> {
    c.store
        .audit()
        .list(org, poph_store::Page::with_limit(200))
        .expect("lists the audit")
        .into_iter()
        .filter(|entry| {
            entry.action == "integration_agent_changed"
                && entry.entity == "integration"
                && entry.entity_id.as_deref() == Some(id.to_string().as_str())
        })
        .collect()
}

fn audit_detail(entry: &poph_store::AuditEntry) -> Value {
    serde_json::from_str(&entry.detail_json).expect("audit detail JSON")
}

fn assignment_changed_events(c: &Scenario, org: OrgId, id: ConversationId) -> usize {
    c.store
        .org_events()
        .list_since(org, None, 1_000)
        .expect("reads the org events")
        .into_iter()
        .filter(|event| event.conversation_id == Some(id) && event.kind == "assignment.changed")
        .count()
}

fn owner_change_audits(c: &Scenario, org: OrgId, id: IntegrationId) -> Vec<poph_store::AuditEntry> {
    c.store
        .audit()
        .list(org, poph_store::Page::with_limit(200))
        .expect("lists the audit")
        .into_iter()
        .filter(|entry| {
            entry.action == "integration.owner_changed"
                && entry.entity == "integration"
                && entry.entity_id.as_deref() == Some(id.to_string().as_str())
        })
        .collect()
}

#[tokio::test]
async fn assistant_less_whatsapp_flow_through_org_routes() {
    let c = Scenario::new("flow").await;
    let route = c.org_integrations(c.org_a);
    let created = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {
                    "evolution_instance_name": "csa04-flow",
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert!(created.body["agent_id"].is_null(), "{}", created.raw);
    assert_eq!(
        created.body["configuration"]["evolution_instance_name"],
        "csa04-flow"
    );
    assert_eq!(
        created.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert_eq!(
        c.evo.read(|state| state.created),
        1,
        "provisioned at create"
    );

    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert!(shown.body["agent_id"].is_null(), "{}", shown.raw);

    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    assert_eq!(qr.body["connection_state"], "awaiting_scan");
    assert_eq!(qr.body["qrcode"]["code"], "2@code");
    assert_eq!(c.evo.read(|state| state.pairings), 1);

    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["integration_id"], id.to_string());
    assert_eq!(state.body["connection_state"], "connected");
    assert_eq!(c.evo.read(|state| state.states), 2);

    let disconnected = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(disconnected.status, StatusCode::OK, "{}", disconnected.raw);
    assert_eq!(disconnected.body["disconnected"], true);
    assert_eq!(c.evo.read(|state| state.logouts), 1);

    let patched = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"status": "inactive"})),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["status"], "inactive");
    assert_eq!(patched.body["version"], 2);
    assert!(patched.body["agent_id"].is_null(), "{}", patched.raw);

    let deleted = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.raw);
    assert_eq!(deleted.body["deleted"], true);
    assert_eq!(c.evo.read(|state| state.deleted), 1);

    let gone = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND, "{}", gone.raw);
    assert_eq!(code(&gone.body), "not_found");
}

#[tokio::test]
async fn create_with_assistant_and_org_list_isolation() {
    let c = Scenario::new("list").await;
    let with_assistant = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(
        with_assistant.status,
        StatusCode::CREATED,
        "{}",
        with_assistant.raw
    );
    assert_eq!(with_assistant.body["agent_id"], c.agent_a.to_string());
    assert_eq!(with_assistant.body["configuration"], json!({}));
    let with_assistant_id: IntegrationId = with_assistant.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");

    let per_agent_show = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{}",
                c.org_a, c.agent_a, with_assistant_id
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        per_agent_show.status,
        StatusCode::OK,
        "{}",
        per_agent_show.raw
    );
    assert_eq!(per_agent_show.body["agent_id"], c.agent_a.to_string());

    let without_assistant = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(
        without_assistant.status,
        StatusCode::CREATED,
        "{}",
        without_assistant.raw
    );
    assert!(without_assistant.body["agent_id"].is_null());
    let without_assistant_id: IntegrationId = without_assistant.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");

    let org_b_integration = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(
        org_b_integration.status,
        StatusCode::CREATED,
        "{}",
        org_b_integration.raw
    );
    let org_b_id: IntegrationId = org_b_integration.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");

    let list_a = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_a),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(list_a.status, StatusCode::OK, "{}", list_a.raw);
    let ids_a: Vec<&str> = list_a.body["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert_eq!(ids_a.len(), 2, "{}", list_a.raw);
    assert!(ids_a.contains(&with_assistant_id.to_string().as_str()));
    assert!(ids_a.contains(&without_assistant_id.to_string().as_str()));
    assert!(!ids_a.contains(&org_b_id.to_string().as_str()));

    let listed_with_assistant = list_a.body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == with_assistant_id.to_string())
        .expect("assistant integration in list");
    assert_eq!(listed_with_assistant["agent_id"], c.agent_a.to_string());
    let listed_without_assistant = list_a.body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == without_assistant_id.to_string())
        .expect("assistant-less integration in list");
    assert!(listed_without_assistant["agent_id"].is_null());

    let list_b = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_b),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(list_b.status, StatusCode::OK, "{}", list_b.raw);
    let ids_b: Vec<&str> = list_b.body["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["id"].as_str())
        .collect();
    assert_eq!(ids_b, vec![org_b_id.to_string().as_str()]);

    let first_page = c
        .ask(
            Method::GET,
            &format!("{}?limit=1", c.org_integrations(c.org_a)),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(first_page.status, StatusCode::OK, "{}", first_page.raw);
    assert_eq!(first_page.body["items"].as_array().expect("items").len(), 1);
    let cursor = first_page.body["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    let second_page = c
        .ask(
            Method::GET,
            &format!("{}?limit=1&cursor={cursor}", c.org_integrations(c.org_a)),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(second_page.status, StatusCode::OK, "{}", second_page.raw);
    assert_eq!(
        second_page.body["items"].as_array().expect("items").len(),
        1
    );
    assert_ne!(
        second_page.body["items"][0]["id"],
        first_page.body["items"][0]["id"]
    );

    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("read anchor")
        .expect("anchor exists");
    let reserved = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "sms",
                "agent_id": anchor.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(reserved.status, StatusCode::NOT_FOUND, "{}", reserved.raw);
    assert_eq!(code(&reserved.body), "not_found");

    let foreign = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "sms",
                "agent_id": c.agent_b.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(foreign.status, StatusCode::NOT_FOUND, "{}", foreign.raw);
    assert_eq!(code(&foreign.body), "not_found");

    let malformed = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "sms",
                "agent_id": "not-an-agent",
            })),
            None,
        )
        .await;
    assert_eq!(
        malformed.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        malformed.raw
    );
    assert_eq!(code(&malformed.body), "validation_error");
    assert_eq!(malformed.body["details"]["field"], "agent_id");
}

#[tokio::test]
async fn department_validation_on_create_and_patch() {
    let c = Scenario::new("departments").await;
    let route = c.org_integrations(c.org_a);

    let missing = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({"kind": "whatsapp", "status": "active"})),
            None,
        )
        .await;
    assert_eq!(
        missing.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing.raw
    );
    assert_eq!(code(&missing.body), "department_required");
    assert_eq!(missing.body["details"]["field"], "department_id");

    let missing_null = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({"kind": "whatsapp", "agent_id": null})),
            None,
        )
        .await;
    assert_eq!(
        missing_null.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing_null.raw
    );
    assert_eq!(code(&missing_null.body), "department_required");

    let foreign = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_b.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(
        foreign.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        foreign.raw
    );
    assert_eq!(code(&foreign.body), "validation_error");
    assert_eq!(foreign.body["details"]["field"], "department_id");

    let archived = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.archived_department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(
        archived.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        archived.raw
    );
    assert_eq!(code(&archived.body), "validation_error");
    assert_eq!(archived.body["details"]["field"], "department_id");

    let unknown = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": DepartmentId::generate().to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(
        unknown.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        unknown.raw
    );
    assert_eq!(code(&unknown.body), "validation_error");

    let invalid_type = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": 42},
            })),
            None,
        )
        .await;
    assert_eq!(
        invalid_type.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        invalid_type.raw
    );
    assert_eq!(code(&invalid_type.body), "validation_error");
    assert_eq!(invalid_type.body["details"]["field"], "department_id");

    let with_assistant = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(
        with_assistant.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        with_assistant.raw
    );
    assert_eq!(code(&with_assistant.body), "validation_error");
    assert_eq!(with_assistant.body["details"]["field"], "department_id");

    let no_active_department = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_c),
            &c.token_c,
            Some(json!({"kind": "whatsapp", "status": "active"})),
            None,
        )
        .await;
    assert_eq!(
        no_active_department.status,
        StatusCode::CREATED,
        "{}",
        no_active_department.raw
    );
    assert!(no_active_department.body["agent_id"].is_null());
    assert_eq!(no_active_department.body["configuration"], json!({}));

    let created = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let item_route = c.org_integration(c.org_a, id);

    let agent_null = c
        .ask(
            Method::PATCH,
            &item_route,
            &c.token_a,
            Some(json!({"agent_id": null, "status": "inactive"})),
            Some(1),
        )
        .await;
    assert_eq!(
        agent_null.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        agent_null.raw
    );
    assert_eq!(code(&agent_null.body), "department_required");
    assert_eq!(agent_null.body["details"]["field"], "department_id");

    let patch_missing_department = c
        .ask(
            Method::PATCH,
            &item_route,
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": "csa04-patch"}})),
            Some(1),
        )
        .await;
    assert_eq!(
        patch_missing_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        patch_missing_department.raw
    );
    assert_eq!(code(&patch_missing_department.body), "department_required");

    let patch_archived_department = c
        .ask(
            Method::PATCH,
            &item_route,
            &c.token_a,
            Some(json!({
                "config_json": {"department_id": c.archived_department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        patch_archived_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        patch_archived_department.raw
    );
    assert_eq!(code(&patch_archived_department.body), "validation_error");

    let assistant_integration = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": c.agent_a.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(
        assistant_integration.status,
        StatusCode::CREATED,
        "{}",
        assistant_integration.raw
    );
    let assistant_id: IntegrationId = assistant_integration.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let assistant_patch = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, assistant_id),
            &c.token_a,
            Some(json!({
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        assistant_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        assistant_patch.raw
    );
    assert_eq!(code(&assistant_patch.body), "validation_error");
    assert_eq!(assistant_patch.body["details"]["field"], "department_id");

    let per_agent_patch = c
        .ask(
            Method::PATCH,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{}",
                c.org_a, c.agent_a, assistant_id
            ),
            &c.token_a,
            Some(json!({"agent_id": c.agent_a.to_string()})),
            Some(1),
        )
        .await;
    assert_eq!(
        per_agent_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        per_agent_patch.raw
    );
    assert_eq!(code(&per_agent_patch.body), "validation_error");
    assert_eq!(per_agent_patch.body["details"]["field"], "agent_id");

    let patched = c
        .ask(
            Method::PATCH,
            &item_route,
            &c.token_a,
            Some(json!({
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert!(patched.body["agent_id"].is_null());
    assert_eq!(
        patched.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
}

#[tokio::test]
async fn org_patch_changes_assistant_and_repoints_conversations_and_cases() {
    let c = Scenario::new("agent-change").await;
    let second = c
        .store
        .agents()
        .create(
            c.org_a,
            NewAgent {
                name: "Second".to_owned(),
                slug: "second-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("second agent")
        .id;
    let configuration = json!({
        "evolution_instance_name": "agent-change-line",
        "phone": "55219990001",
    });
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            configuration.clone(),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let route = c.org_integration(c.org_a, integration_id);
    let open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("open-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("open conversation");
    let transferred = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("transferred-peer".to_owned()),
                target_department: Some(c.department_a),
            },
        )
        .expect("transferred conversation");
    c.store
        .conversations()
        .takeover_audited(c.org_a, transferred.id, "user:handler".to_owned())
        .expect("takeover");
    let closed = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("closed-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("closed conversation");
    let closed_version = c
        .store
        .conversations()
        .get(c.org_a, closed.id)
        .expect("reads closed")
        .version;
    c.store
        .conversations()
        .close_audited(c.org_a, closed.id, closed_version, "token-close".to_owned())
        .expect("close");
    let open_before = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open before");
    let transferred_before = c
        .store
        .conversations()
        .get(c.org_a, transferred.id)
        .expect("transferred before");
    let closed_before = c
        .store
        .conversations()
        .get(c.org_a, closed.id)
        .expect("closed before");
    let transferred_assignment_before = c
        .store
        .conversations()
        .assignments(c.org_a, &[transferred.id])
        .expect("assignment")
        .remove(&transferred.id)
        .expect("assignment row");
    let closed_case_before = c
        .store
        .cases()
        .by_conversation(c.org_a, closed.id)
        .expect("closed case");
    let open_events = conversation_updated_events(&c, c.org_a, open.id);
    let transferred_events = conversation_updated_events(&c, c.org_a, transferred.id);
    let closed_events = conversation_updated_events(&c, c.org_a, closed.id);

    let changed = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            Some(1),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.raw);
    assert_eq!(changed.body["agent_id"], second.to_string());
    assert_eq!(changed.body["version"], 2);
    assert_eq!(changed.body["configuration"], configuration);

    let open_after = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open after");
    assert_eq!(open_after.agent_id, second);
    assert_eq!(open_after.status, ConversationStatus::Open);
    assert_eq!(open_after.version, open_before.version + 1);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, open.id),
        open_events + 1
    );
    let open_case = c
        .store
        .cases()
        .by_conversation(c.org_a, open.id)
        .expect("open case")
        .expect("open conversation has a case");
    assert_eq!(open_case.agent_id, second);

    let transferred_after = c
        .store
        .conversations()
        .get(c.org_a, transferred.id)
        .expect("transferred after");
    assert_eq!(transferred_after.agent_id, second);
    assert_eq!(transferred_after.status, ConversationStatus::Transferred);
    assert_eq!(transferred_after.version, transferred_before.version + 1);
    assert_eq!(
        transferred_after.target_department,
        transferred_before.target_department
    );
    assert_eq!(
        c.store
            .conversations()
            .assignments(c.org_a, &[transferred.id])
            .expect("assignment")
            .remove(&transferred.id)
            .expect("assignment row"),
        transferred_assignment_before
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, transferred.id),
        transferred_events + 1
    );
    let transferred_case = c
        .store
        .cases()
        .by_conversation(c.org_a, transferred.id)
        .expect("transferred case")
        .expect("transferred conversation has a case");
    assert_eq!(transferred_case.agent_id, second);

    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, closed.id)
            .expect("closed after"),
        closed_before
    );
    assert_eq!(
        c.store
            .cases()
            .by_conversation(c.org_a, closed.id)
            .expect("closed case after"),
        closed_case_before
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, closed.id),
        closed_events
    );

    let audits = agent_change_audits(&c, c.org_a, integration_id);
    assert_eq!(audits.len(), 1);
    let token_id = c
        .token_a
        .strip_prefix("poph_")
        .and_then(|rest| rest.split_once('_'))
        .map(|(id, _)| id)
        .expect("token id");
    assert_eq!(audits[0].actor_kind, "admin_token");
    assert_eq!(audits[0].actor_id.as_deref(), Some(token_id));
    let detail = audit_detail(&audits[0]);
    assert_eq!(detail["previous_agent_id"], c.agent_a.to_string());
    assert_eq!(detail["agent_id"], second.to_string());
    assert!(detail["department_id"].is_null());
    assert_eq!(detail["conversations_changed"], 2);

    let same = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            Some(2),
        )
        .await;
    assert_eq!(same.status, StatusCode::OK, "{}", same.raw);
    assert_eq!(same.body["agent_id"], second.to_string());
    assert_eq!(same.body["version"], 3);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, open.id),
        open_events + 1
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, transferred.id),
        transferred_events + 1
    );
    assert_eq!(agent_change_audits(&c, c.org_a, integration_id).len(), 2);

    let to_none = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(3),
        )
        .await;
    assert_eq!(to_none.status, StatusCode::OK, "{}", to_none.raw);
    assert!(to_none.body["agent_id"].is_null(), "{}", to_none.raw);
    assert_eq!(to_none.body["version"], 4);
    assert_eq!(
        to_none.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(
        to_none.body["configuration"]["evolution_instance_name"],
        "agent-change-line"
    );
    assert_eq!(to_none.body["configuration"]["phone"], "55219990001");
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("reads the anchor")
        .expect("anchor exists");
    let open_after_none = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open after none");
    assert_eq!(open_after_none.agent_id, anchor);
    assert_eq!(open_after_none.status, ConversationStatus::Transferred);
    assert_eq!(open_after_none.target_department, Some(c.department_a));
    assert_eq!(open_after_none.version, open_after.version + 1);
    let open_assignment = c
        .store
        .conversations()
        .assignments(c.org_a, &[open.id])
        .expect("assignment")
        .remove(&open.id)
        .expect("assignment row");
    assert_eq!(open_assignment.assignee_id, None);
    assert_eq!(open_assignment.assigned_at, None);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, open.id),
        open_events + 2
    );
    assert_eq!(
        c.store
            .cases()
            .by_conversation(c.org_a, open.id)
            .expect("open case")
            .expect("case")
            .agent_id,
        anchor
    );
    let transferred_after_none = c
        .store
        .conversations()
        .get(c.org_a, transferred.id)
        .expect("transferred after none");
    assert_eq!(transferred_after_none.agent_id, anchor);
    assert_eq!(
        transferred_after_none.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        transferred_after_none.target_department,
        Some(c.department_a)
    );
    assert_eq!(
        transferred_after_none.version,
        transferred_after.version + 1
    );
    let transferred_assignment_after = c
        .store
        .conversations()
        .assignments(c.org_a, &[transferred.id])
        .expect("assignment")
        .remove(&transferred.id)
        .expect("assignment row");
    assert_eq!(
        transferred_assignment_after.assignee_id.as_deref(),
        Some("user:handler")
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, transferred.id),
        transferred_events + 2
    );
    assert_eq!(
        c.store
            .cases()
            .by_conversation(c.org_a, transferred.id)
            .expect("transferred case")
            .expect("case")
            .agent_id,
        anchor
    );
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, closed.id)
            .expect("closed after none"),
        closed_before
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, closed.id),
        closed_events
    );
    let audits = agent_change_audits(&c, c.org_a, integration_id);
    assert_eq!(audits.len(), 3);
    assert!(audits.iter().any(|entry| {
        let detail = audit_detail(entry);
        detail["previous_agent_id"] == second.to_string()
            && detail["agent_id"].is_null()
            && detail["department_id"] == c.department_a.to_string()
            && detail["conversations_changed"] == 2
    }));

    let back = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": c.agent_a.to_string()})),
            Some(4),
        )
        .await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.raw);
    assert_eq!(back.body["agent_id"], c.agent_a.to_string());
    assert_eq!(back.body["version"], 5);
    assert_eq!(
        back.body["configuration"]["evolution_instance_name"],
        "agent-change-line"
    );
    assert_eq!(back.body["configuration"]["phone"], "55219990001");
    assert!(
        back.body["configuration"]
            .as_object()
            .expect("configuration object")
            .get("department_id")
            .is_none(),
        "{}",
        back.raw
    );
    let open_after_back = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open after back");
    assert_eq!(open_after_back.agent_id, c.agent_a);
    assert_eq!(open_after_back.status, ConversationStatus::Transferred);
    assert_eq!(open_after_back.target_department, Some(c.department_a));
    assert_eq!(open_after_back.version, open_after_none.version + 1);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, open.id),
        open_events + 3
    );
    let transferred_after_back = c
        .store
        .conversations()
        .get(c.org_a, transferred.id)
        .expect("transferred after back");
    assert_eq!(transferred_after_back.agent_id, c.agent_a);
    assert_eq!(
        transferred_after_back.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        transferred_after_back.version,
        transferred_after_none.version + 1
    );
    assert_eq!(
        c.store
            .conversations()
            .assignments(c.org_a, &[transferred.id])
            .expect("assignment")
            .remove(&transferred.id)
            .expect("assignment row")
            .assignee_id
            .as_deref(),
        Some("user:handler")
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, transferred.id),
        transferred_events + 3
    );
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, closed.id)
            .expect("closed after back"),
        closed_before
    );
    let audits = agent_change_audits(&c, c.org_a, integration_id);
    assert_eq!(audits.len(), 4);
    assert!(audits.iter().any(|entry| {
        let detail = audit_detail(entry);
        detail["previous_agent_id"].is_null()
            && detail["agent_id"] == c.agent_a.to_string()
            && detail["department_id"].is_null()
            && detail["conversations_changed"] == 2
    }));
}

#[tokio::test]
async fn org_patch_agent_change_validation_and_isolation() {
    let c = Scenario::new("agent-validation").await;
    let second = c
        .store
        .agents()
        .create(
            c.org_a,
            NewAgent {
                name: "Second".to_owned(),
                slug: "second-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("second agent")
        .id;
    let inactive = c
        .store
        .agents()
        .create(
            c.org_a,
            NewAgent {
                name: "Inactive".to_owned(),
                slug: "inactive-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("inactive agent");
    c.store
        .agents()
        .update(
            c.org_a,
            inactive.id,
            inactive.version,
            AgentChange {
                status: Some(Status::Inactive),
                ..AgentChange::default()
            },
        )
        .expect("deactivates the agent");
    let anchor_channel = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"department_id": c.department_a.to_string()}),
            None,
        )
        .expect("anchor channel");
    let anchor = anchor_channel.agent_id;
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": "validation-line"}),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let route = c.org_integration(c.org_a, integration_id);
    let foreign_integration = c
        .store
        .create_org_integration(
            c.org_b,
            IntegrationOwner::Agent(c.agent_b),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("foreign integration");
    let foreign_id: IntegrationId = foreign_integration.id.parse().expect("foreign id");

    let missing = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            None,
        )
        .await;
    assert_eq!(
        missing.status,
        StatusCode::PRECONDITION_REQUIRED,
        "{}",
        missing.raw
    );
    assert_eq!(code(&missing.body), "precondition_required");

    let stale = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            Some(99),
        )
        .await;
    assert_eq!(
        stale.status,
        StatusCode::PRECONDITION_FAILED,
        "{}",
        stale.raw
    );
    assert_eq!(code(&stale.body), "version_conflict");
    assert_eq!(stale.body["details"]["expected_version"], 99);
    assert_eq!(stale.body["details"]["current_version"], 1);

    for (label, agent_id) in [
        ("malformed", Value::String("not-an-agent".to_owned())),
        ("wrong type", json!(42)),
    ] {
        let rejected = c
            .ask(
                Method::PATCH,
                &route,
                &c.token_a,
                Some(json!({"agent_id": agent_id})),
                Some(1),
            )
            .await;
        assert_eq!(
            rejected.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label}: {}",
            rejected.raw
        );
        assert_eq!(code(&rejected.body), "validation_error", "{label}");
        assert_eq!(rejected.body["details"]["field"], "agent_id", "{label}");
    }

    for (label, target) in [
        ("inactive", inactive.id),
        ("reserved", anchor),
        ("foreign", c.agent_b),
        ("unknown", AgentId::generate()),
    ] {
        let rejected = c
            .ask(
                Method::PATCH,
                &route,
                &c.token_a,
                Some(json!({"agent_id": target.to_string()})),
                Some(1),
            )
            .await;
        assert_eq!(
            rejected.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label}: {}",
            rejected.raw
        );
        assert_eq!(code(&rejected.body), "validation_error", "{label}");
        assert_eq!(rejected.body["details"]["field"], "agent_id", "{label}");
    }

    let missing_department = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({"agent_id": null})),
            Some(1),
        )
        .await;
    assert_eq!(
        missing_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing_department.raw
    );
    assert_eq!(code(&missing_department.body), "department_required");
    assert_eq!(missing_department.body["details"]["field"], "department_id");

    for (label, department) in [
        ("archived", c.archived_department_a),
        ("foreign", c.department_b),
    ] {
        let rejected = c
            .ask(
                Method::PATCH,
                &route,
                &c.token_a,
                Some(json!({
                    "agent_id": null,
                    "config_json": {"department_id": department.to_string()},
                })),
                Some(1),
            )
            .await;
        assert_eq!(
            rejected.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label}: {}",
            rejected.raw
        );
        assert_eq!(code(&rejected.body), "validation_error", "{label}");
        assert_eq!(
            rejected.body["details"]["field"], "department_id",
            "{label}"
        );
    }

    let department_with_assistant = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": second.to_string(),
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        department_with_assistant.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        department_with_assistant.raw
    );
    assert_eq!(code(&department_with_assistant.body), "validation_error");
    assert_eq!(
        department_with_assistant.body["details"]["field"],
        "department_id"
    );
    assert_eq!(
        department_with_assistant.body["details"]["reason"],
        "only a channel without an assistant accepts a department"
    );

    let untouched = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads the integration");
    assert_eq!(untouched.version, integration.version);
    assert_eq!(untouched.agent_id, c.agent_a);
    assert_eq!(untouched.configuration, integration.configuration);
    assert!(agent_change_audits(&c, c.org_a, integration_id).is_empty());

    let isolated = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, foreign_id),
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            Some(1),
        )
        .await;
    assert_eq!(isolated.status, StatusCode::NOT_FOUND, "{}", isolated.raw);
    assert_eq!(code(&isolated.body), "not_found");
    let foreign_after = c
        .store
        .get_org_integration(c.org_b, foreign_id)
        .expect("reads the foreign integration");
    assert_eq!(foreign_after.version, foreign_integration.version);
    assert_eq!(foreign_after.agent_id, c.agent_b);

    let per_agent = c
        .ask(
            Method::PATCH,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{}",
                c.org_a, c.agent_a, integration_id
            ),
            &c.token_a,
            Some(json!({"agent_id": second.to_string()})),
            Some(1),
        )
        .await;
    assert_eq!(
        per_agent.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        per_agent.raw
    );
    assert_eq!(code(&per_agent.body), "validation_error");
    assert_eq!(per_agent.body["details"]["field"], "agent_id");
    assert_eq!(
        per_agent.body["details"]["reason"],
        "changing the assistant is not supported"
    );
    assert_eq!(
        c.store
            .get_org_integration(c.org_a, integration_id)
            .expect("reads the integration")
            .version,
        1
    );

    let changed = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.raw);
    assert!(changed.body["agent_id"].is_null(), "{}", changed.raw);
    assert_eq!(changed.body["version"], 2);
    assert_eq!(
        changed.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(agent_change_audits(&c, c.org_a, integration_id).len(), 1);

    let combined = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": second.to_string(),
                "status": "inactive",
            })),
            Some(2),
        )
        .await;
    assert_eq!(combined.status, StatusCode::OK, "{}", combined.raw);
    assert_eq!(combined.body["agent_id"], second.to_string());
    assert_eq!(combined.body["status"], "inactive");
    assert_eq!(combined.body["version"], 3);
    assert!(
        combined.body["configuration"]
            .as_object()
            .expect("configuration object")
            .get("department_id")
            .is_none(),
        "{}",
        combined.raw
    );
    assert_eq!(agent_change_audits(&c, c.org_a, integration_id).len(), 2);
}

#[tokio::test]
async fn org_patch_agent_change_without_active_department_accepts_null() {
    let c = Scenario::new("agent-no-department").await;
    let agent = c
        .store
        .agents()
        .create(
            c.org_c,
            NewAgent {
                name: "Org C agent".to_owned(),
                slug: "org-c-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("org C agent")
        .id;
    let integration = c
        .store
        .create_org_integration(
            c.org_c,
            IntegrationOwner::Agent(agent),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let changed = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_c, integration_id),
            &c.token_c,
            Some(json!({"agent_id": null})),
            Some(1),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.raw);
    assert!(changed.body["agent_id"].is_null(), "{}", changed.raw);
    assert_eq!(changed.body["version"], 2);
    assert_eq!(changed.body["configuration"], json!({}));
    assert_eq!(agent_change_audits(&c, c.org_c, integration_id).len(), 1);
}

#[tokio::test]
async fn org_patch_agent_change_invalid_target_does_not_provision_evolution() {
    let c = Scenario::new("agent-no-provision").await;
    let inactive = c
        .store
        .agents()
        .create(
            c.org_a,
            NewAgent {
                name: "Inactive".to_owned(),
                slug: "inactive-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("inactive agent");
    c.store
        .agents()
        .update(
            c.org_a,
            inactive.id,
            inactive.version,
            AgentChange {
                status: Some(Status::Inactive),
                ..AgentChange::default()
            },
        )
        .expect("deactivates the agent");
    let anchor_channel = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"department_id": c.department_a.to_string()}),
            None,
        )
        .expect("anchor channel");
    let anchor = anchor_channel.agent_id;
    let configuration = json!({"evolution_instance_name": "invalid-current"});
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            configuration.clone(),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let route = c.org_integration(c.org_a, integration_id);
    let before = evolution_calls(&c);

    for (label, target) in [
        ("foreign", c.agent_b),
        ("inactive", inactive.id),
        ("reserved", anchor),
        ("unknown", AgentId::generate()),
    ] {
        let rejected = c
            .ask(
                Method::PATCH,
                &route,
                &c.token_a,
                Some(json!({
                    "agent_id": target.to_string(),
                    "config_json": {
                        "evolution_instance_name": format!("invalid-next-{label}"),
                    },
                })),
                Some(1),
            )
            .await;
        assert_eq!(
            rejected.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label}: {}",
            rejected.raw
        );
        assert_eq!(code(&rejected.body), "validation_error", "{label}");
        assert_eq!(rejected.body["details"]["field"], "agent_id", "{label}");
        assert_eq!(
            evolution_calls(&c),
            before,
            "{label}: an invalid target never calls Evolution"
        );
    }

    let missing_department = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": null,
                "config_json": {"evolution_instance_name": "invalid-next-none"},
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        missing_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        missing_department.raw
    );
    assert_eq!(code(&missing_department.body), "department_required");
    assert_eq!(evolution_calls(&c), before);

    let untouched = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads the integration");
    assert_eq!(untouched.version, integration.version);
    assert_eq!(untouched.agent_id, c.agent_a);
    assert_eq!(untouched.configuration, configuration);
    assert!(agent_change_audits(&c, c.org_a, integration_id).is_empty());
}

#[tokio::test]
async fn org_patch_agent_change_validation_precedes_provisioning_without_runtime() {
    let mut c = Scenario::new("agent-offline-validation").await;
    let configuration = json!({"evolution_instance_name": "offline-current"});
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            configuration.clone(),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    c.restart(false).await;
    let rejected = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, integration_id),
            &c.token_a,
            Some(json!({
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "offline-next"},
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        rejected.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        rejected.raw
    );
    assert_eq!(code(&rejected.body), "validation_error");
    assert_eq!(rejected.body["details"]["field"], "agent_id");
    let untouched = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads the integration");
    assert_eq!(untouched.version, integration.version);
    assert_eq!(untouched.agent_id, c.agent_a);
    assert_eq!(untouched.configuration, configuration);
}

#[tokio::test]
async fn org_patch_rejects_client_phone_and_preserves_synced_phone() {
    let c = Scenario::new("agent-phone").await;
    let configuration = json!({
        "evolution_instance_name": "phone-line",
        "phone": "55219990000",
    });
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            configuration.clone(),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let route = c.org_integration(c.org_a, integration_id);

    for (label, body, field) in [
        (
            "same assistant phone",
            json!({
                "agent_id": c.agent_a.to_string(),
                "config_json": {"phone": "55110000000"},
            }),
            "config_json.phone",
        ),
        (
            "plain phone",
            json!({"config_json": {"phone": "55110000000"}}),
            "config_json.phone",
        ),
        (
            "unknown whatsapp key",
            json!({
                "agent_id": c.agent_a.to_string(),
                "config_json": {"unexpected": 1},
            }),
            "config_json.unexpected",
        ),
    ] {
        let rejected = c
            .ask(Method::PATCH, &route, &c.token_a, Some(body), Some(1))
            .await;
        assert_eq!(
            rejected.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{label}: {}",
            rejected.raw
        );
        assert_eq!(code(&rejected.body), "validation_error", "{label}");
        assert_eq!(rejected.body["details"]["field"], field, "{label}");
    }
    let untouched = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads the integration");
    assert_eq!(untouched.version, integration.version);
    assert_eq!(untouched.configuration, configuration);
    assert!(agent_change_audits(&c, c.org_a, integration_id).is_empty());

    let synced = c
        .store
        .set_integration_phone_for_instance(
            c.org_a,
            integration_id,
            None,
            "phone-line",
            "55217778888",
        )
        .expect("mirrors the connected number");
    assert!(synced);
    let changed = c
        .ask(
            Method::PATCH,
            &route,
            &c.token_a,
            Some(json!({
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            Some(1),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.raw);
    assert!(changed.body["agent_id"].is_null(), "{}", changed.raw);
    assert_eq!(changed.body["version"], 2);
    assert_eq!(
        changed.body["configuration"]["evolution_instance_name"],
        "phone-line"
    );
    assert_eq!(changed.body["configuration"]["phone"], "55217778888");
    assert_eq!(
        changed.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(agent_change_audits(&c, c.org_a, integration_id).len(), 1);
}

#[tokio::test]
async fn conversation_and_analytics_map_anchor_the_same_way() {
    let c = Scenario::new("mapping").await;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let integration_id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("read anchor")
        .expect("anchor exists");
    let anchor_conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990000".to_owned()),
                target_department: Some(c.department_a),
            },
        )
        .expect("anchor conversation");
    let assistant_conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: Some("assistant-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("assistant conversation");

    let list = c
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{}/conversations", c.org_a),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.raw);
    let items = list.body["items"].as_array().expect("items");
    let anchor_item = items
        .iter()
        .find(|item| item["id"] == anchor_conversation.id.to_string())
        .expect("anchor conversation in list");
    assert!(anchor_item["agent_id"].is_null(), "{}", anchor_item);
    assert!(anchor_item["agent_name"].is_null(), "{}", anchor_item);
    assert!(anchor_item["agent_avatar_version"].is_null());
    assert!(anchor_item["agent_avatar_border_color"].is_null());
    let assistant_item = items
        .iter()
        .find(|item| item["id"] == assistant_conversation.id.to_string())
        .expect("assistant conversation in list");
    assert_eq!(assistant_item["agent_id"], c.agent_a.to_string());
    assert_eq!(assistant_item["agent_name"], "Attendant");

    let anchor_detail = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}",
                c.org_a, anchor_conversation.id
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        anchor_detail.status,
        StatusCode::OK,
        "{}",
        anchor_detail.raw
    );
    assert!(
        anchor_detail.body["agent_id"].is_null(),
        "{}",
        anchor_detail.raw
    );
    assert!(anchor_detail.body["agent_name"].is_null());
    assert!(anchor_detail.body["agent_avatar_version"].is_null());
    assert!(anchor_detail.body["agent_avatar_border_color"].is_null());

    let assistant_detail = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}",
                c.org_a, assistant_conversation.id
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        assistant_detail.status,
        StatusCode::OK,
        "{}",
        assistant_detail.raw
    );
    assert_eq!(assistant_detail.body["agent_id"], c.agent_a.to_string());
    assert_eq!(assistant_detail.body["agent_name"], "Attendant");

    let report = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/analytics/conversations?from=0&to=4000000000000",
                c.org_a
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(report.status, StatusCode::OK, "{}", report.raw);
    let rows = report.body["by_agent"].as_array().expect("by_agent");
    let anchor_row = rows
        .iter()
        .find(|row| row["agent_id"].is_null())
        .expect("anchor row in analytics");
    assert!(anchor_row["agent_name"].is_null(), "{}", anchor_row);
    assert_eq!(anchor_row["total"], 1);
    let assistant_row = rows
        .iter()
        .find(|row| row["agent_id"] == c.agent_a.to_string())
        .expect("assistant row in analytics");
    assert_eq!(assistant_row["agent_name"], "Attendant");
    assert_eq!(assistant_row["total"], 1);
}

#[tokio::test]
async fn other_org_token_is_forbidden_on_org_integration_routes() {
    let c = Scenario::new("isolation").await;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let own = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_a),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.raw);
    for (method, path, body, if_match) in [
        (Method::GET, c.org_integrations(c.org_a), None, None),
        (
            Method::POST,
            c.org_integrations(c.org_a),
            Some(json!({"kind": "sms"})),
            None,
        ),
        (Method::GET, c.org_integration(c.org_a, id), None, None),
        (
            Method::PATCH,
            c.org_integration(c.org_a, id),
            Some(json!({"status": "inactive"})),
            Some(1),
        ),
        (Method::DELETE, c.org_integration(c.org_a, id), None, None),
        (
            Method::POST,
            c.org_whatsapp(c.org_a, id, "qrcode"),
            None,
            Some(1),
        ),
        (
            Method::GET,
            c.org_whatsapp(c.org_a, id, "state"),
            None,
            None,
        ),
        (
            Method::POST,
            c.org_whatsapp(c.org_a, id, "disconnect"),
            None,
            Some(1),
        ),
    ] {
        let response = c
            .ask(method.clone(), &path, &c.token_b, body.clone(), if_match)
            .await;
        assert_eq!(
            response.status,
            StatusCode::FORBIDDEN,
            "{method} {path}: {}",
            response.raw
        );
    }
    let reverse = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_b),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(reverse.status, StatusCode::FORBIDDEN, "{}", reverse.raw);
}

#[tokio::test]
async fn canonical_kind_and_foreign_instance_names_do_not_cross_orgs() {
    let c = Scenario::new("kind-ownership").await;
    let first = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "  WhAtSaPp  ",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": "cross-owner-one"},
            })),
            None,
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.raw);
    assert_eq!(first.body["kind"], "whatsapp");
    assert_eq!(first.body["agent_id"], c.agent_a.to_string());
    let first_id: IntegrationId = first.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert_eq!(c.evo.read(|state| state.created), 1);

    let conflict_b = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "cross-owner-one"},
            })),
            None,
        )
        .await;
    assert_eq!(
        conflict_b.status,
        StatusCode::CONFLICT,
        "{}",
        conflict_b.raw
    );
    assert_eq!(code(&conflict_b.body), "instance_name_taken");
    assert!(
        conflict_b.body["details"].get("integration_id").is_none(),
        "{}",
        conflict_b.raw
    );
    assert!(!conflict_b.raw.contains(&first_id.to_string()));
    assert_eq!(c.evo.read(|state| state.created), 1);
    assert_eq!(c.evo.read(|state| state.logouts), 0);
    let list_b = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_b),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(list_b.status, StatusCode::OK, "{}", list_b.raw);
    assert!(list_b.body["items"].as_array().expect("items").is_empty());

    let second = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "  WhatsApp  ",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "cross-owner-two"},
            })),
            None,
        )
        .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.raw);
    assert_eq!(second.body["kind"], "whatsapp");
    let second_id: IntegrationId = second.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert_eq!(c.evo.read(|state| state.created), 2);
    let conflict_a = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": "cross-owner-two"},
            })),
            None,
        )
        .await;
    assert_eq!(
        conflict_a.status,
        StatusCode::CONFLICT,
        "{}",
        conflict_a.raw
    );
    assert_eq!(code(&conflict_a.body), "instance_name_taken");
    assert!(
        conflict_a.body["details"].get("integration_id").is_none(),
        "{}",
        conflict_a.raw
    );
    assert!(!conflict_a.raw.contains(&second_id.to_string()));
    assert_eq!(c.evo.read(|state| state.created), 2);
    assert_eq!(c.evo.read(|state| state.logouts), 0);

    let legacy = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_c),
            &c.token_c,
            Some(json!({
                "kind": "WhatsApp",
                "status": "active",
                "config_json": {"evolution_instance_name": "legacy-mixed"},
            })),
            None,
        )
        .await;
    assert_eq!(legacy.status, StatusCode::CREATED, "{}", legacy.raw);
    assert_eq!(legacy.body["kind"], "whatsapp");
    let legacy_id: IntegrationId = legacy.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert_eq!(c.evo.read(|state| state.created), 3);
    let connection = rusqlite::Connection::open(c.store.harness_path()).expect("database");
    let requests_before = c.evo.read(|state| {
        (
            state.create_requests,
            state.pairing_requests,
            state.logout_requests,
            state.delete_requests,
            state.states,
        )
    });
    for kind in ["  WhAtSaPp  ", "\tWhatsApp\n", "\u{00a0}WhatsApp"] {
        connection
            .execute(
                "UPDATE integrations SET kind = ?1 WHERE id = ?2",
                rusqlite::params![kind, legacy_id.to_string()],
            )
            .expect("legacy mixed-case kind");
        let channel = c
            .store
            .channel_integration(c.org_c, legacy_id)
            .expect("read channel")
            .expect("channel exists");
        assert_eq!(channel.kind, "whatsapp", "kind {kind:?}");
        let shown = c
            .ask(
                Method::GET,
                &c.org_integration(c.org_c, legacy_id),
                &c.token_c,
                None,
                None,
            )
            .await;
        assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
        assert_eq!(shown.body["kind"], "whatsapp", "kind {kind:?}");
        let legacy_conflict = c
            .ask(
                Method::POST,
                &c.org_integrations(c.org_a),
                &c.token_a,
                Some(json!({
                    "kind": "whatsapp",
                    "status": "active",
                    "agent_id": c.agent_a.to_string(),
                    "config_json": {"evolution_instance_name": "legacy-mixed"},
                })),
                None,
            )
            .await;
        assert_eq!(
            legacy_conflict.status,
            StatusCode::CONFLICT,
            "kind {kind:?}: {}",
            legacy_conflict.raw
        );
        assert_eq!(code(&legacy_conflict.body), "instance_name_taken");
        assert!(
            legacy_conflict.body["details"]
                .get("integration_id")
                .is_none(),
            "{}",
            legacy_conflict.raw
        );
        assert!(!legacy_conflict.raw.contains(&legacy_id.to_string()));
    }
    assert_eq!(c.evo.read(|state| state.created), 3);
    let requests_after = c.evo.read(|state| {
        (
            state.create_requests,
            state.pairing_requests,
            state.logout_requests,
            state.delete_requests,
            state.states,
        )
    });
    assert_eq!(requests_after, requests_before);
}

#[tokio::test]
async fn same_org_instance_conflict_keeps_the_diagnostic_id() {
    let c = Scenario::new("same-org-conflict").await;
    let first = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "WhatsApp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": "same-org-name"},
            })),
            None,
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.raw);
    let first_id = first.body["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    let conflict = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": "same-org-name"},
            })),
            None,
        )
        .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT, "{}", conflict.raw);
    assert_eq!(code(&conflict.body), "instance_name_taken");
    assert_eq!(conflict.body["details"]["integration_id"], first_id);
    assert_eq!(c.evo.read(|state| state.created), 1);
}

#[tokio::test]
async fn case_list_detail_and_close_hide_the_anchor_id() {
    let c = Scenario::new("cases-anchor").await;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"department_id": c.department_a.to_string()},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let integration_id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("read anchor")
        .expect("anchor exists");
    let anchor_conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990000".to_owned()),
                target_department: Some(c.department_a),
            },
        )
        .expect("anchor conversation");
    let assistant_conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: Some("assistant-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("assistant conversation");
    let cases = c
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{}/cases?limit=200", c.org_a),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(cases.status, StatusCode::OK, "{}", cases.raw);
    assert!(!cases.raw.contains(&anchor.to_string()), "{}", cases.raw);
    let items = cases.body["items"].as_array().expect("items");
    let anchor_case = items
        .iter()
        .find(|item| item["conversation_id"] == anchor_conversation.id.to_string())
        .expect("anchor case in list");
    assert_eq!(anchor_case.get("agent_id"), Some(&Value::Null));
    let assistant_case = items
        .iter()
        .find(|item| item["conversation_id"] == assistant_conversation.id.to_string())
        .expect("assistant case in list");
    assert_eq!(assistant_case["agent_id"], c.agent_a.to_string());
    let anchor_case_id = anchor_case["id"].as_str().expect("case id").to_owned();
    let anchor_case_version = anchor_case["version"].as_u64().expect("case version");

    let detail = c
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{}/cases/{}", c.org_a, anchor_case_id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(detail.status, StatusCode::OK, "{}", detail.raw);
    assert!(!detail.raw.contains(&anchor.to_string()), "{}", detail.raw);
    assert_eq!(detail.body.get("agent_id"), Some(&Value::Null));
    let assistant_case_id = assistant_case["id"].as_str().expect("case id");
    let assistant_detail = c
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{}/cases/{}", c.org_a, assistant_case_id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        assistant_detail.status,
        StatusCode::OK,
        "{}",
        assistant_detail.raw
    );
    assert_eq!(assistant_detail.body["agent_id"], c.agent_a.to_string());

    let closed = c
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{}/cases/{}/close", c.org_a, anchor_case_id),
            &c.token_a,
            None,
            Some(anchor_case_version),
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert!(!closed.raw.contains(&anchor.to_string()), "{}", closed.raw);
    assert_eq!(closed.body.get("agent_id"), Some(&Value::Null));
    assert_eq!(closed.body["status"], "closed");
}

#[tokio::test]
async fn ambiguous_existing_instance_owners_fail_closed_without_external_calls() {
    let c = Scenario::new("ambiguous-owners").await;
    let connection = rusqlite::Connection::open(c.store.harness_path()).expect("database");
    let mut pairs = Vec::new();
    for (name, kind_a, kind_b) in [
        ("shared-two-a", "\tWhatsApp\n", "whatsapp"),
        ("shared-two-b", "whatsapp", "\u{00a0}WhAtSaPp"),
    ] {
        let row_a = c
            .store
            .create_integration_with_config(
                c.org_a,
                c.agent_a,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": name}),
                None,
            )
            .expect("row a");
        let row_b = c
            .store
            .create_integration_with_config(
                c.org_b,
                c.agent_b,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({"evolution_instance_name": name}),
                None,
            )
            .expect("row b");
        let id_a: IntegrationId = row_a.id.parse().expect("id a");
        let id_b: IntegrationId = row_b.id.parse().expect("id b");
        connection
            .execute(
                "UPDATE integrations SET kind = ?1 WHERE id = ?2",
                rusqlite::params![kind_a, id_a.to_string()],
            )
            .expect("legacy kind a");
        connection
            .execute(
                "UPDATE integrations SET kind = ?1 WHERE id = ?2",
                rusqlite::params![kind_b, id_b.to_string()],
            )
            .expect("legacy kind b");
        pairs.push((name, id_a, id_b));
    }
    let before = c.evo.read(|state| {
        (
            state.create_requests,
            state.pairing_requests,
            state.logout_requests,
            state.delete_requests,
            state.states,
            state.created,
            state.logouts,
            state.deleted,
        )
    });
    for (name, id_a, id_b) in &pairs {
        let create_attempt = c
            .ask(
                Method::POST,
                &c.org_integrations(c.org_c),
                &c.token_c,
                Some(json!({
                    "kind": "whatsapp",
                    "config_json": {"evolution_instance_name": name},
                })),
                None,
            )
            .await;
        assert_eq!(
            create_attempt.status,
            StatusCode::CONFLICT,
            "{name}: {}",
            create_attempt.raw
        );
        assert_eq!(code(&create_attempt.body), "instance_name_taken");
        assert!(
            create_attempt.body["details"]
                .get("integration_id")
                .is_none(),
            "{}",
            create_attempt.raw
        );
        assert!(!create_attempt.raw.contains(&id_a.to_string()));
        assert!(!create_attempt.raw.contains(&id_b.to_string()));
        for (org, token, id, peer_id) in [
            (c.org_a, c.token_a.as_str(), *id_a, *id_b),
            (c.org_b, c.token_b.as_str(), *id_b, *id_a),
        ] {
            let item = c.org_integration(org, id);
            let webhook = c
                .ask(
                    Method::POST,
                    &format!("/webhook/evolution/{org}/{name}"),
                    "",
                    Some(json!({})),
                    None,
                )
                .await;
            assert_eq!(webhook.status, StatusCode::NOT_FOUND, "{}", webhook.raw);
            assert!(!webhook.raw.contains(&id.to_string()));
            assert!(!webhook.raw.contains(&peer_id.to_string()));
            let state = c
                .ask(
                    Method::GET,
                    &c.org_whatsapp(org, id, "state"),
                    token,
                    None,
                    None,
                )
                .await;
            assert_eq!(state.status, StatusCode::CONFLICT, "{}", state.raw);
            assert_eq!(code(&state.body), "instance_name_taken");
            assert!(!state.raw.contains(&peer_id.to_string()));
            let qr = c
                .ask(
                    Method::POST,
                    &c.org_whatsapp(org, id, "qrcode"),
                    token,
                    None,
                    Some(1),
                )
                .await;
            assert_eq!(qr.status, StatusCode::CONFLICT, "{}", qr.raw);
            assert_eq!(code(&qr.body), "instance_name_taken");
            assert!(!qr.raw.contains(&peer_id.to_string()));
            let disconnect = c
                .ask(
                    Method::POST,
                    &c.org_whatsapp(org, id, "disconnect"),
                    token,
                    None,
                    Some(1),
                )
                .await;
            assert_eq!(
                disconnect.status,
                StatusCode::CONFLICT,
                "{}",
                disconnect.raw
            );
            assert_eq!(code(&disconnect.body), "instance_name_taken");
            assert!(!disconnect.raw.contains(&peer_id.to_string()));
            let patch_name = c
                .ask(
                    Method::PATCH,
                    &item,
                    token,
                    Some(json!({
                        "config_json": {"evolution_instance_name": name},
                    })),
                    Some(1),
                )
                .await;
            assert_eq!(
                patch_name.status,
                StatusCode::CONFLICT,
                "{}",
                patch_name.raw
            );
            assert_eq!(code(&patch_name.body), "instance_name_taken");
            assert!(
                patch_name.body["details"].get("integration_id").is_none(),
                "{}",
                patch_name.raw
            );
            assert!(!patch_name.raw.contains(&peer_id.to_string()));
            let patch_status = c
                .ask(
                    Method::PATCH,
                    &item,
                    token,
                    Some(json!({"status": "inactive"})),
                    Some(1),
                )
                .await;
            assert_eq!(
                patch_status.status,
                StatusCode::CONFLICT,
                "{}",
                patch_status.raw
            );
            assert_eq!(code(&patch_status.body), "instance_name_taken");
            assert!(!patch_status.raw.contains(&peer_id.to_string()));
            let deleted = c.ask(Method::DELETE, &item, token, None, None).await;
            assert_eq!(deleted.status, StatusCode::CONFLICT, "{}", deleted.raw);
            assert_eq!(code(&deleted.body), "instance_name_taken");
            assert!(!deleted.raw.contains(&peer_id.to_string()));
            let still_there = c.ask(Method::GET, &item, token, None, None).await;
            assert_eq!(still_there.status, StatusCode::OK, "{}", still_there.raw);
            assert_eq!(still_there.body["version"], 1);
            assert_eq!(still_there.body["status"], "active");
        }
    }
    let after = c.evo.read(|state| {
        (
            state.create_requests,
            state.pairing_requests,
            state.logout_requests,
            state.delete_requests,
            state.states,
            state.created,
            state.logouts,
            state.deleted,
        )
    });
    assert_eq!(after, before, "no external Evolution call on conflict");
}

#[tokio::test]
async fn two_declared_owners_fail_closed_on_shared_instance() {
    let c = Scenario::new_with_shared_declaration("two-declared", "shared-declared").await;
    let (id_a, id_b, name) = c.shared_declaration();
    let before = evolution_calls(&c);
    for (org, id, token) in [
        (c.org_a, id_a, c.token_a.as_str()),
        (c.org_b, id_b, c.token_b.as_str()),
    ] {
        let state = c
            .ask(
                Method::GET,
                &c.org_whatsapp(org, id, "state"),
                token,
                None,
                None,
            )
            .await;
        assert_eq!(state.status, StatusCode::CONFLICT, "{}", state.raw);
        assert_eq!(code(&state.body), "instance_name_taken");
        assert!(state.body["details"].get("integration_id").is_none());
        let qrcode = c
            .ask(
                Method::POST,
                &c.org_whatsapp(org, id, "qrcode"),
                token,
                None,
                Some(1),
            )
            .await;
        assert_eq!(qrcode.status, StatusCode::CONFLICT, "{}", qrcode.raw);
        assert_eq!(code(&qrcode.body), "instance_name_taken");
        let disconnect = c
            .ask(
                Method::POST,
                &c.org_whatsapp(org, id, "disconnect"),
                token,
                None,
                Some(1),
            )
            .await;
        assert_eq!(
            disconnect.status,
            StatusCode::CONFLICT,
            "{}",
            disconnect.raw
        );
        assert_eq!(code(&disconnect.body), "instance_name_taken");
        let status_patch = c
            .ask(
                Method::PATCH,
                &c.org_integration(org, id),
                token,
                Some(json!({"status": "inactive"})),
                Some(1),
            )
            .await;
        assert_eq!(
            status_patch.status,
            StatusCode::CONFLICT,
            "{}",
            status_patch.raw
        );
        assert_eq!(code(&status_patch.body), "instance_name_taken");
        let config_patch = c
            .ask(
                Method::PATCH,
                &c.org_integration(org, id),
                token,
                Some(json!({"config_json": {"evolution_instance_name": name}})),
                Some(1),
            )
            .await;
        assert_eq!(
            config_patch.status,
            StatusCode::CONFLICT,
            "{}",
            config_patch.raw
        );
        assert_eq!(code(&config_patch.body), "instance_name_taken");
        assert!(config_patch.body["details"].get("integration_id").is_none());
        let inbound = c
            .client
            .post(format!("{}/webhook/evolution/{org}/{name}", c.base))
            .header(SECRET_HEADER, "unused-secret")
            .json(&json!({
                "event": "messages.upsert",
                "instance": name,
                "data": {}
            }))
            .send()
            .await
            .expect("inbound webhook");
        assert_eq!(inbound.status(), StatusCode::NOT_FOUND);
        let raw = inbound.text().await.expect("inbound response");
        assert!(!raw.contains(&id_a.to_string()), "{raw}");
        assert!(!raw.contains(&id_b.to_string()), "{raw}");
        let listed = c
            .ask(Method::GET, &c.org_integration(org, id), token, None, None)
            .await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.raw);
        assert_eq!(listed.body["version"], 1);
        assert_eq!(listed.body["configuration"], json!({}));
        assert_eq!(listed.body["status"], "active");
    }
    let conflict = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_c),
            &c.token_c,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT, "{}", conflict.raw);
    assert_eq!(code(&conflict.body), "instance_name_taken");
    assert!(conflict.body["details"].get("integration_id").is_none());
    assert!(!conflict.raw.contains(&id_a.to_string()));
    assert!(!conflict.raw.contains(&id_b.to_string()));
    let local_conflict = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(
        local_conflict.status,
        StatusCode::CONFLICT,
        "{}",
        local_conflict.raw
    );
    assert_eq!(code(&local_conflict.body), "instance_name_taken");
    assert!(
        local_conflict.body["details"]
            .get("integration_id")
            .is_none(),
        "{}",
        local_conflict.raw
    );
    assert!(!local_conflict.raw.contains(&id_a.to_string()));
    assert!(!local_conflict.raw.contains(&id_b.to_string()));
    assert_eq!(evolution_calls(&c), before);
}

#[tokio::test]
async fn live_explicit_instance_cannot_be_released_on_patch() {
    let c = Scenario::new("live-explicit").await;
    let name = "paired-live";
    let renamed = "renamed-live";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {
                    "evolution_instance_name": name,
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert!(created.body["agent_id"].is_null(), "{}", created.raw);
    assert_eq!(
        created.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(
        created.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");

    let before_department = evolution_calls(&c);
    let edited = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"department_id": c.department_a.to_string()}})),
            Some(1),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.raw);
    assert_eq!(edited.body["version"], 2);
    assert_eq!(
        edited.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(
        edited.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert!(edited.body["agent_id"].is_null(), "{}", edited.raw);
    assert_eq!(evolution_calls(&c), before_department);

    let still_connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        still_connected.status,
        StatusCode::OK,
        "{}",
        still_connected.raw
    );
    assert_eq!(still_connected.body["connection_state"], "connected");

    let before_forged = evolution_calls(&c);
    let forged = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"connection_state": "disconnected"})),
            Some(2),
        )
        .await;
    assert_eq!(forged.status, StatusCode::BAD_REQUEST, "{}", forged.raw);
    assert_eq!(code(&forged.body), "validation_error");
    assert_eq!(forged.body["details"]["field"], "connection_state");
    assert_eq!(evolution_calls(&c), before_forged);
    let after_forged = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(after_forged.status, StatusCode::OK, "{}", after_forged.raw);
    assert_eq!(after_forged.body["connection_state"], "connected");
    assert_eq!(after_forged.body["version"], 2);
    assert_eq!(
        after_forged.body["configuration"]["evolution_instance_name"],
        name
    );
    let forged_release = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": null,
                    "department_id": c.department_a.to_string(),
                },
            })),
            Some(2),
        )
        .await;
    assert_eq!(
        forged_release.status,
        StatusCode::CONFLICT,
        "{}",
        forged_release.raw
    );
    assert_eq!(code(&forged_release.body), "conflict");
    assert_eq!(evolution_calls(&c), before_forged);

    let before_conflict = evolution_calls(&c);
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    assert_eq!(evolution_calls(&c), before_conflict);

    let rename = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": renamed,
                    "department_id": c.department_a.to_string(),
                },
            })),
            Some(2),
        )
        .await;
    assert_eq!(rename.status, StatusCode::CONFLICT, "{}", rename.raw);
    assert_eq!(code(&rename.body), "conflict");
    assert_eq!(evolution_calls(&c), before_conflict);
    let unchanged_after_rename = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        unchanged_after_rename.status,
        StatusCode::OK,
        "{}",
        unchanged_after_rename.raw
    );
    assert_eq!(
        unchanged_after_rename.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(unchanged_after_rename.body["version"], 2);

    let remove = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": null,
                    "department_id": c.department_a.to_string(),
                },
            })),
            Some(2),
        )
        .await;
    assert_eq!(remove.status, StatusCode::CONFLICT, "{}", remove.raw);
    assert_eq!(code(&remove.body), "conflict");
    assert_eq!(evolution_calls(&c), before_conflict);

    let disconnected = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &c.token_a,
            None,
            Some(2),
        )
        .await;
    assert_eq!(disconnected.status, StatusCode::OK, "{}", disconnected.raw);
    assert_eq!(disconnected.body["disconnected"], true);
    let after_disconnect = evolution_calls(&c);
    assert_eq!(after_disconnect.2, before_conflict.2 + 1);

    let released = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": null,
                    "department_id": c.department_a.to_string(),
                },
            })),
            Some(2),
        )
        .await;
    assert_eq!(released.status, StatusCode::OK, "{}", released.raw);
    assert_eq!(released.body["version"], 3);
    assert!(
        released.body["configuration"]
            .get("evolution_instance_name")
            .is_none(),
        "{}",
        released.raw
    );
    assert_eq!(
        released.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(evolution_calls(&c), after_disconnect);

    let reclaimer = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(reclaimer.status, StatusCode::CREATED, "{}", reclaimer.raw);
    assert_eq!(
        reclaimer.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(evolution_calls(&c).0, after_disconnect.0 + 1);
}

#[tokio::test]
async fn permissive_plugin_patch_never_provisions_evolution() {
    let c = Scenario::new("permissive-patch").await;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": PERMISSIVE_KIND,
                "agent_id": c.agent_a.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["kind"], PERMISSIVE_KIND);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let before = evolution_calls(&c);
    let patched = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": "permissive-instance",
                    "marker": 1,
                },
            })),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["version"], 2);
    assert_eq!(patched.body["configuration"]["marker"], 1);
    assert_eq!(evolution_calls(&c), before);
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "permissive-instance"},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CREATED, "{}", claim.raw);
    assert_eq!(
        claim.body["configuration"]["evolution_instance_name"],
        "permissive-instance"
    );
    assert_eq!(evolution_calls(&c).0, before.0 + 1);
}

#[tokio::test]
async fn ownership_scan_failure_fails_closed_without_external_calls() {
    let stored = Scenario::new("scan-fail-stored").await;
    stored
        .store
        .create_integration_with_config(
            stored.org_a,
            stored.agent_a,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": "scan-fail-stored"}),
            None,
        )
        .expect("stored competitor");
    let before = evolution_calls(&stored);
    let connection = rusqlite::Connection::open(stored.store.harness_path()).expect("database");
    connection
        .execute(
            "ALTER TABLE integrations RENAME TO integrations_unavailable",
            [],
        )
        .expect("hide integrations table");
    drop(connection);
    let failed = stored
        .ask(
            Method::POST,
            &stored.org_integrations(stored.org_b),
            &stored.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": stored.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "scan-fail-stored"},
            })),
            None,
        )
        .await;
    assert_eq!(
        failed.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        failed.raw
    );
    assert_eq!(evolution_calls(&stored), before);
    let connection = rusqlite::Connection::open(stored.store.harness_path()).expect("database");
    connection
        .execute(
            "ALTER TABLE integrations_unavailable RENAME TO integrations",
            [],
        )
        .expect("restore integrations table");
    drop(connection);

    let declared = Scenario::new_with_declared("scan-fail-declared", "declared-scan").await;
    declared
        .store
        .create_integration_with_config(
            declared.org_b,
            declared.agent_b,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": "declared-scan"}),
            None,
        )
        .expect("stored competitor for declared owner");
    let before = evolution_calls(&declared);
    let connection = rusqlite::Connection::open(declared.store.harness_path()).expect("database");
    connection
        .execute(
            "ALTER TABLE integrations RENAME TO integrations_unavailable",
            [],
        )
        .expect("hide integrations table");
    drop(connection);
    let failed = declared
        .ask(
            Method::POST,
            &declared.org_integrations(declared.org_c),
            &declared.token_c,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": null,
                "config_json": {"evolution_instance_name": "declared-scan"},
            })),
            None,
        )
        .await;
    assert_eq!(
        failed.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        failed.raw
    );
    assert_eq!(evolution_calls(&declared), before);
    let connection = rusqlite::Connection::open(declared.store.harness_path()).expect("database");
    connection
        .execute(
            "ALTER TABLE integrations_unavailable RENAME TO integrations",
            [],
        )
        .expect("restore integrations table");
}

#[tokio::test]
async fn foreign_declaration_with_same_integration_id_is_not_exempt() {
    let c = Scenario::new_with_foreign_declaration("foreign-declaration", "foreign-declared-name")
        .await;
    let (declared_org, id, name) = c.declared[0].clone();
    assert_eq!(declared_org, c.org_a);
    let before = evolution_calls(&c);
    let org_path = c.org_integration(c.org_b, id);
    let agent_path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}",
        c.org_b, c.agent_b, id
    );
    for path in [org_path, agent_path] {
        let patched = c
            .ask(
                Method::PATCH,
                &path,
                &c.token_b,
                Some(json!({"config_json": {"evolution_instance_name": name}})),
                Some(1),
            )
            .await;
        assert_eq!(patched.status, StatusCode::CONFLICT, "{}", patched.raw);
        assert_eq!(code(&patched.body), "instance_name_taken");
        assert!(patched.body["details"].get("integration_id").is_none());
        assert!(!patched.raw.contains(&id.to_string()));
        let shown = c
            .ask(
                Method::GET,
                &c.org_integration(c.org_b, id),
                &c.token_b,
                None,
                None,
            )
            .await;
        assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
        assert_eq!(shown.body["version"], 1);
        assert_eq!(shown.body["configuration"], json!({}));
    }
    assert_eq!(evolution_calls(&c), before);
}

#[tokio::test]
async fn forged_disconnect_patch_is_rejected_on_per_agent_scope() {
    let c = Scenario::new("forged-agent").await;
    let name = "agent-scoped-live";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["agent_id"], c.agent_a.to_string());
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let integration_path = format!(
        "/admin/v1/orgs/{}/agents/{}/integrations/{}",
        c.org_a, c.agent_a, id
    );
    let qrcode_path = format!("{integration_path}/whatsapp/qrcode");
    let state_path = format!("{integration_path}/whatsapp/state");
    let disconnect_path = format!("{integration_path}/whatsapp/disconnect");
    let qr = c
        .ask(Method::POST, &qrcode_path, &c.token_a, None, Some(1))
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(Method::GET, &state_path, &c.token_a, None, None)
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");

    let before_forged = evolution_calls(&c);
    let forged = c
        .ask(
            Method::PATCH,
            &integration_path,
            &c.token_a,
            Some(json!({"connection_state": "disconnected"})),
            Some(1),
        )
        .await;
    assert_eq!(forged.status, StatusCode::BAD_REQUEST, "{}", forged.raw);
    assert_eq!(code(&forged.body), "validation_error");
    assert_eq!(forged.body["details"]["field"], "connection_state");
    assert_eq!(evolution_calls(&c), before_forged);
    let shown = c
        .ask(Method::GET, &integration_path, &c.token_a, None, None)
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["connection_state"], "connected");
    assert_eq!(shown.body["version"], 1);
    let removal = c
        .ask(
            Method::PATCH,
            &integration_path,
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": null}})),
            Some(1),
        )
        .await;
    assert_eq!(removal.status, StatusCode::CONFLICT, "{}", removal.raw);
    assert_eq!(code(&removal.body), "conflict");
    assert_eq!(evolution_calls(&c), before_forged);

    let disconnected = c
        .ask(Method::POST, &disconnect_path, &c.token_a, None, Some(1))
        .await;
    assert_eq!(disconnected.status, StatusCode::OK, "{}", disconnected.raw);
    assert_eq!(disconnected.body["disconnected"], true);
    let closed = c
        .ask(Method::GET, &state_path, &c.token_a, None, None)
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert_eq!(closed.body["connection_state"], "disconnected");
    assert_eq!(evolution_calls(&c).2, before_forged.2 + 1);
}

#[tokio::test]
async fn manifest_whatsapp_secret_edit_preserves_configuration() {
    let c = Scenario::new_with_whatsapp_manifest("manifest-secret").await;
    let name = "manifest-live";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {
                    "evolution_instance_name": name,
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(
        created.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(
        created.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");

    let before = evolution_calls(&c);
    let edited = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {},
                "secrets": {"unused": ""},
            })),
            Some(1),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.raw);
    assert_eq!(edited.body["version"], 2);
    assert_eq!(
        edited.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(
        edited.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(edited.body["connection_state"], "connected");
    assert_eq!(evolution_calls(&c), before);

    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert_eq!(evolution_calls(&c), before);
    let still_connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        still_connected.status,
        StatusCode::OK,
        "{}",
        still_connected.raw
    );
    assert_eq!(still_connected.body["connection_state"], "connected");
}

#[tokio::test]
async fn permissive_plugin_numeric_instance_field_is_plugin_data() {
    let c = Scenario::new("permissive-numeric").await;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": PERMISSIVE_KIND,
                "agent_id": c.agent_a.to_string(),
                "config_json": {
                    "evolution_instance_name": 42,
                    "marker": 1,
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["configuration"]["evolution_instance_name"], 42);
    assert_eq!(created.body["configuration"]["marker"], 1);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert_eq!(evolution_calls(&c), (0, 0, 0, 0, 0, 0, 0, 0));
    let patched = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": 43,
                    "marker": 2,
                },
            })),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["version"], 2);
    assert_eq!(patched.body["configuration"]["evolution_instance_name"], 43);
    assert_eq!(patched.body["configuration"]["marker"], 2);
    assert_eq!(evolution_calls(&c), (0, 0, 0, 0, 0, 0, 0, 0));
}

#[tokio::test]
async fn row_level_ownership_failures_fail_closed_without_external_calls() {
    let stored = Scenario::new("row-scan-stored").await;
    let competitor = stored
        .store
        .create_integration_with_config(
            stored.org_a,
            stored.agent_a,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": "row-scan-stored"}),
            None,
        )
        .expect("stored competitor");
    let connection = rusqlite::Connection::open(stored.store.harness_path()).expect("database");
    connection
        .execute(
            "UPDATE integrations SET id = 'bad-id' WHERE id = ?1",
            rusqlite::params![competitor.id],
        )
        .expect("corrupt competitor id");
    drop(connection);
    let before = evolution_calls(&stored);
    let failed = stored
        .ask(
            Method::POST,
            &stored.org_integrations(stored.org_b),
            &stored.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": stored.agent_b.to_string(),
                "config_json": {"evolution_instance_name": "row-scan-stored"},
            })),
            None,
        )
        .await;
    assert_eq!(
        failed.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        failed.raw
    );
    assert!(!failed.raw.contains("bad-id"), "{}", failed.raw);
    assert_eq!(evolution_calls(&stored), before);

    let declared = Scenario::new_with_declared("row-scan-declared", "declared-row-scan").await;
    let (declared_org, declared_id, name) = declared.declared[0].clone();
    assert_eq!(declared_org, declared.org_a);
    let competitor = declared
        .store
        .create_integration_with_config(
            declared.org_b,
            declared.agent_b,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({"evolution_instance_name": name}),
            None,
        )
        .expect("stored competitor for declared owner");
    let connection = rusqlite::Connection::open(declared.store.harness_path()).expect("database");
    connection
        .execute(
            "UPDATE integrations SET id = 'bad-row-id' WHERE id = ?1",
            rusqlite::params![competitor.id],
        )
        .expect("corrupt competitor id");
    drop(connection);
    let before_declared = evolution_calls(&declared);
    let state = declared
        .ask(
            Method::GET,
            &declared.org_whatsapp(declared.org_a, declared_id, "state"),
            &declared.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        state.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        state.raw
    );
    assert!(!state.raw.contains("bad-row-id"), "{}", state.raw);
    assert!(
        !state.raw.contains(&declared_id.to_string()),
        "{}",
        state.raw
    );
    assert_eq!(evolution_calls(&declared), before_declared);

    let connection = rusqlite::Connection::open(declared.store.harness_path()).expect("database");
    connection
        .execute(
            "UPDATE integrations SET id = ?1, config_json = 'not-json' WHERE id = 'bad-row-id'",
            rusqlite::params![competitor.id],
        )
        .expect("corrupt competitor configuration");
    drop(connection);
    let invalid_configuration = declared
        .ask(
            Method::GET,
            &declared.org_whatsapp(declared.org_a, declared_id, "state"),
            &declared.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        invalid_configuration.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        invalid_configuration.raw
    );
    assert!(
        !invalid_configuration.raw.contains(&declared_id.to_string()),
        "{}",
        invalid_configuration.raw
    );
    assert_eq!(evolution_calls(&declared), before_declared);
}

#[tokio::test]
async fn superseded_declaration_event_cannot_release_active_name() {
    let c = Scenario::new_with_declared_secret(
        "superseded-declaration",
        "declared-b",
        "declared-secret",
    )
    .await;
    let (declared_org, id, declared_name) = c.declared[0].clone();
    assert_eq!(declared_org, c.org_a);
    let active = "active-x";
    let patched = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": active}})),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["version"], 2);
    assert_eq!(
        patched.body["configuration"]["evolution_instance_name"],
        active
    );
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(2),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");
    let before_event = evolution_calls(&c);

    let declared_path = format!("{}/webhook/evolution/{}/{}", c.base, c.org_a, declared_name);
    let declared_event = c
        .client
        .post(&declared_path)
        .header(SECRET_HEADER, "declared-secret")
        .json(&json!({
            "event": "connection.update",
            "instance": declared_name,
            "data": {"state": "close"},
        }))
        .send()
        .await
        .expect("superseded declaration webhook");
    assert_eq!(declared_event.status(), StatusCode::NOT_FOUND);
    let active_path = format!("{}/webhook/evolution/{}/{}", c.base, c.org_a, active);
    let mismatched_event = c
        .client
        .post(&active_path)
        .header(SECRET_HEADER, "declared-secret")
        .json(&json!({
            "event": "connection.update",
            "instance": declared_name,
            "data": {"state": "close"},
        }))
        .send()
        .await
        .expect("mismatched instance webhook");
    assert_eq!(mismatched_event.status(), StatusCode::OK);
    let mismatched_body: Value = mismatched_event.json().await.expect("webhook body");
    assert_eq!(mismatched_body["effect"], "integration_missing");
    let fetch_before_open = c.evo.read(|state| state.fetch_requests);
    let mismatched_open = c
        .client
        .post(&active_path)
        .header(SECRET_HEADER, "declared-secret")
        .json(&json!({
            "event": "connection.update",
            "instance": declared_name,
            "data": {"state": "open"},
        }))
        .send()
        .await
        .expect("mismatched open webhook");
    assert_eq!(mismatched_open.status(), StatusCode::OK);
    let mismatched_open_body: Value = mismatched_open.json().await.expect("webhook body");
    assert_eq!(mismatched_open_body["effect"], "integration_missing");
    assert_eq!(
        c.evo.read(|state| state.fetch_requests),
        fetch_before_open,
        "a rejected connected event does not look up or store the owner phone"
    );
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 2);
    assert_eq!(shown.body["connection_state"], "connected");
    assert_eq!(
        shown.body["configuration"]["evolution_instance_name"],
        active
    );
    assert_eq!(evolution_calls(&c), before_event);

    let removal = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": null}})),
            Some(2),
        )
        .await;
    assert_eq!(removal.status, StatusCode::CONFLICT, "{}", removal.raw);
    assert_eq!(code(&removal.body), "conflict");
    assert_eq!(evolution_calls(&c), before_event);
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": active},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    assert_eq!(evolution_calls(&c), before_event);

    let logout = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &c.token_a,
            None,
            Some(2),
        )
        .await;
    assert_eq!(logout.status, StatusCode::OK, "{}", logout.raw);
    assert_eq!(logout.body["disconnected"], true);
    assert_eq!(evolution_calls(&c).2, before_event.2 + 1);
    let closed = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.raw);
    assert_eq!(closed.body["connection_state"], "disconnected");
    assert_eq!(closed.body["version"], 2);
    assert_eq!(
        closed.body["configuration"]["evolution_instance_name"],
        active
    );
}

#[tokio::test]
async fn rename_race_after_check_rejects_when_pairing_opens_name() {
    let c = Scenario::new("rename-race-patch-first").await;
    let current_name = "race-x";
    let next_name = "race-y";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": current_name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    assert!(c.evo.read(|state| {
        state
            .instances
            .get(current_name)
            .is_some_and(|instance| !instance.open)
    }));
    let (entered, release) = c.evo.block_next_create(next_name);
    let patch_task = tokio::spawn(spawned_patch(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
        json!({"config_json": {"evolution_instance_name": next_name}}),
        1,
    ));
    entered.notified().await;
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    assert_eq!(qr.body["connection_state"], "awaiting_scan");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "connected");
    release.notify_one();
    let (status, raw) = patch_task.await.expect("patch task");
    assert_eq!(status, StatusCode::CONFLICT, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(code(&body), "conflict");
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 1);
    assert_eq!(
        shown.body["configuration"]["evolution_instance_name"],
        current_name
    );
    assert_eq!(shown.body["connection_state"], "connected");
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": current_name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    let still_open = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(still_open.status, StatusCode::OK, "{}", still_open.raw);
    assert_eq!(still_open.body["connection_state"], "connected");
}

#[tokio::test]
async fn in_flight_pairing_blocks_rename_and_rechecks_after_lock() {
    let c = Scenario::new("rename-race-qr-first").await;
    let current_name = "race-x";
    let next_name = "race-y";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": current_name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let (entered, release) = c.evo.block_next_create(current_name);
    let qr_client = c.client.clone();
    let qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, id, "qrcode"));
    let qr_token = c.token_a.clone();
    let qr_task = tokio::spawn(async move {
        let response = qr_client
            .post(qr_url)
            .bearer_auth(qr_token)
            .header("If-Match", "1")
            .send()
            .await
            .expect("qrcode request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        (status, raw)
    });
    entered.notified().await;
    let before_state_write = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        before_state_write.status,
        StatusCode::OK,
        "{}",
        before_state_write.raw
    );
    assert_eq!(
        before_state_write.body["connection_state"], "disconnected",
        "the pairing barrier is held before awaiting_scan is written"
    );
    let patch_task = tokio::spawn(spawned_patch(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
        json!({"config_json": {"evolution_instance_name": next_name}}),
        1,
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !patch_task.is_finished(),
        "the rename waits for the in-flight pairing synchronization"
    );
    release.notify_one();
    let (qr_status, qr_raw) = qr_task.await.expect("qrcode task");
    assert_eq!(qr_status, StatusCode::OK, "{qr_raw}");
    let (status, raw) = patch_task.await.expect("patch task");
    assert_eq!(status, StatusCode::CONFLICT, "{raw}");
    let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    assert_eq!(code(&body), "conflict");
    assert!(
        c.evo.read(|state| !state.instances.contains_key(next_name)),
        "the rejected rename did not provision the next instance"
    );
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 1);
    assert_eq!(
        shown.body["configuration"]["evolution_instance_name"],
        current_name
    );
    assert_eq!(shown.body["connection_state"], "awaiting_scan");
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": current_name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    let still_open = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(still_open.status, StatusCode::OK, "{}", still_open.raw);
    assert_eq!(still_open.body["connection_state"], "connected");
}

#[tokio::test]
async fn connection_state_explicit_null_is_refused_on_both_writes() {
    let c = Scenario::new("null-state").await;
    let rejected = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "connection_state": null,
            })),
            None,
        )
        .await;
    assert_eq!(rejected.status, StatusCode::BAD_REQUEST, "{}", rejected.raw);
    assert_eq!(code(&rejected.body), "validation_error");
    assert_eq!(rejected.body["details"]["field"], "connection_state");
    assert_eq!(evolution_calls(&c), (0, 0, 0, 0, 0, 0, 0, 0));
    let listed = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_a),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.raw);
    assert!(listed.body["items"].as_array().expect("items").is_empty());
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let before = evolution_calls(&c);
    for path in [
        c.org_integration(c.org_a, id),
        format!(
            "/admin/v1/orgs/{}/agents/{}/integrations/{}",
            c.org_a, c.agent_a, id
        ),
    ] {
        let patched = c
            .ask(
                Method::PATCH,
                &path,
                &c.token_a,
                Some(json!({"connection_state": null})),
                Some(1),
            )
            .await;
        assert_eq!(patched.status, StatusCode::BAD_REQUEST, "{}", patched.raw);
        assert_eq!(code(&patched.body), "validation_error");
        assert_eq!(patched.body["details"]["field"], "connection_state");
    }
    assert_eq!(evolution_calls(&c), before);
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 1);
    assert_eq!(shown.body["connection_state"], "disconnected");
}

#[tokio::test]
async fn delete_race_after_provider_removal_blocks_queued_pairing() {
    let c = Scenario::new("delete-race-first").await;
    let name = "delete-race-x";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let (delete_entered, delete_release) = c.evo.block_next_delete(name);
    let delete_task = tokio::spawn(spawned_delete(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
    ));
    delete_entered.notified().await;
    let qr_client = c.client.clone();
    let qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, id, "qrcode"));
    let qr_token = c.token_a.clone();
    let qr_task = tokio::spawn(async move {
        let response = qr_client
            .post(qr_url)
            .bearer_auth(qr_token)
            .header("If-Match", "1")
            .send()
            .await
            .expect("qrcode request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        (status, raw)
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !qr_task.is_finished(),
        "queued QR waits for the in-flight delete synchronization"
    );
    delete_release.notify_one();
    let (delete_status, delete_raw) = delete_task.await.expect("delete task");
    assert_eq!(delete_status, StatusCode::OK, "{delete_raw}");
    let delete_body: Value = serde_json::from_str(&delete_raw).unwrap_or(Value::Null);
    assert_eq!(delete_body["deleted"], true);
    assert_eq!(delete_body["details"]["evolution"], "cleaned");
    let (qr_status, qr_raw) = qr_task.await.expect("qrcode task");
    assert_eq!(qr_status, StatusCode::NOT_FOUND, "{qr_raw}");
    assert!(
        c.evo.read(|state| !state.instances.contains_key(name)),
        "the queued QR did not recreate the deleted instance"
    );
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CREATED, "{}", claim.raw);
    let claim_id: IntegrationId = claim.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, claim_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| !instance.open)),
        "the provider has no open orphan"
    );
}

#[tokio::test]
async fn pairing_wins_before_delete_cleanup_covers_paired_instance() {
    let c = Scenario::new("delete-race-qr-first").await;
    let name = "delete-race-q";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let (connect_entered, connect_release) = c.evo.block_next_connect(name);
    let qr_client = c.client.clone();
    let qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, id, "qrcode"));
    let qr_token = c.token_a.clone();
    let qr_task = tokio::spawn(async move {
        let response = qr_client
            .post(qr_url)
            .bearer_auth(qr_token)
            .header("If-Match", "1")
            .send()
            .await
            .expect("qrcode request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        (status, raw)
    });
    connect_entered.notified().await;
    let delete_task = tokio::spawn(spawned_delete(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !delete_task.is_finished(),
        "delete waits for the in-flight pairing synchronization"
    );
    connect_release.notify_one();
    let (qr_status, qr_raw) = qr_task.await.expect("qrcode task");
    assert_eq!(qr_status, StatusCode::OK, "{qr_raw}");
    let qr_body: Value = serde_json::from_str(&qr_raw).unwrap_or(Value::Null);
    assert_eq!(qr_body["connection_state"], "awaiting_scan");
    let (delete_status, delete_raw) = delete_task.await.expect("delete task");
    assert_eq!(delete_status, StatusCode::OK, "{delete_raw}");
    let delete_body: Value = serde_json::from_str(&delete_raw).unwrap_or(Value::Null);
    assert_eq!(delete_body["deleted"], true);
    assert_eq!(delete_body["details"]["evolution"], "cleaned");
    assert!(
        c.evo.read(|state| !state.instances.contains_key(name)),
        "cleanup covered the paired instance and removed it"
    );
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CREATED, "{}", claim.raw);
    let claim_id: IntegrationId = claim.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, claim_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| !instance.open)),
        "the new owner got a closed instance, never the paired session"
    );
}

#[tokio::test]
async fn cleanup_failure_open_instance_cannot_be_adopted() {
    let c = Scenario::new("cleanup-open").await;
    let name = "cleanup-open-x";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    c.evo.with(|state| {
        state.fail_logout = true;
        state.fail_delete = true;
    });
    let deleted = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.raw);
    assert_eq!(deleted.body["deleted"], true);
    assert_eq!(deleted.body["details"]["evolution"], "failed");
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| instance.open)),
        "the failed cleanup left the provider session open"
    );
    let before = evolution_calls(&c);
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "conflict");
    assert_eq!(claim.body["details"]["field"], "evolution_instance_name");
    assert!(!claim.raw.contains(&id.to_string()));
    assert_eq!(evolution_calls(&c).5, before.5, "no new owner was created");
    let listed = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_b),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.raw);
    assert!(listed.body["items"].as_array().expect("items").is_empty());
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| instance.open)),
        "the open instance stayed unowned instead of being adopted"
    );
}

#[tokio::test]
async fn cleanup_failure_confirmed_closed_instance_can_be_reused() {
    let c = Scenario::new("cleanup-closed").await;
    let name = "cleanup-closed-x";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    c.evo.with(|state| state.fail_delete = true);
    let deleted = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.raw);
    assert_eq!(deleted.body["deleted"], true);
    assert_eq!(deleted.body["details"]["evolution"], "failed");
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| !instance.open)),
        "logout disconnected the provider before the delete failed"
    );
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CREATED, "{}", claim.raw);
    let claim_id: IntegrationId = claim.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, claim_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
}

#[tokio::test]
async fn empty_pairing_with_provider_open_blocks_release_and_adoption() {
    let c = Scenario::new("empty-pairing-open").await;
    let name = "empty-open-x";
    let renamed = "empty-open-y";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    c.evo.with(|state| state.empty_connect_replies = 3);
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::BAD_GATEWAY, "{}", qr.raw);
    assert_eq!(code(&qr.body), "evolution_without_qr");
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 1);
    assert_eq!(shown.body["connection_state"], "awaiting_scan");
    assert_eq!(shown.body["configuration"]["evolution_instance_name"], name);
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| instance.open)),
        "the unsuccessful pairing left the provider instance open"
    );
    let before = evolution_calls(&c);
    let rename = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {"evolution_instance_name": renamed},
            })),
            Some(1),
        )
        .await;
    assert_eq!(rename.status, StatusCode::CONFLICT, "{}", rename.raw);
    assert_eq!(code(&rename.body), "conflict");
    let removal = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": null}})),
            Some(1),
        )
        .await;
    assert_eq!(removal.status, StatusCode::CONFLICT, "{}", removal.raw);
    assert_eq!(code(&removal.body), "conflict");
    assert_eq!(evolution_calls(&c), before);
    assert!(
        c.evo.read(|state| !state.instances.contains_key(renamed)),
        "a denied rename did not provision the next instance"
    );
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    assert_eq!(evolution_calls(&c).5, before.5, "no new owner was created");
    let disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(disconnect.status, StatusCode::OK, "{}", disconnect.raw);
    let released = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": null}})),
            Some(1),
        )
        .await;
    assert_eq!(released.status, StatusCode::OK, "{}", released.raw);
    assert_eq!(released.body["version"], 2);
    assert!(
        released.body["configuration"]
            .get("evolution_instance_name")
            .is_none(),
        "{}",
        released.raw
    );
    let reclaimer = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(reclaimer.status, StatusCode::CREATED, "{}", reclaimer.raw);
    let reclaimer_id: IntegrationId = reclaimer.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, reclaimer_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
}

#[tokio::test]
async fn offline_runtime_refuses_deferred_explicit_name_across_restart() {
    let mut c = Scenario::new_with_webhook("offline-restart").await;
    let name = "offline-open-x";
    let control = "offline-control";
    let control_created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": control},
            })),
            None,
        )
        .await;
    assert_eq!(
        control_created.status,
        StatusCode::CREATED,
        "{}",
        control_created.raw
    );
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");
    c.evo.with(|state| {
        state.fail_logout = true;
        state.fail_delete = true;
    });
    let deleted = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.raw);
    assert_eq!(deleted.body["deleted"], true);
    assert_eq!(deleted.body["details"]["evolution"], "failed");
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| instance.open)),
        "the failed cleanup left the provider session open"
    );

    c.restart(false).await;
    let before = evolution_calls(&c);
    let fetch_before = c.evo.read(|state| state.fetch_requests);
    let webhook_before = c.evo.read(|state| state.webhook_requests);
    let webhook_registered_before = c.evo.read(|state| {
        state
            .webhook_instances
            .iter()
            .filter(|instance| instance.as_str() == name)
            .count()
    });
    let refused = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.raw);
    assert_eq!(code(&refused.body), "whatsapp_not_configured");
    assert!(!refused.raw.contains(&id.to_string()));
    assert_eq!(
        evolution_calls(&c),
        before,
        "the offline refusal did not call or provision Evolution"
    );
    assert_eq!(c.evo.read(|state| state.fetch_requests), fetch_before);
    assert_eq!(c.evo.read(|state| state.webhook_requests), webhook_before);
    let listed = c
        .ask(
            Method::GET,
            &c.org_integrations(c.org_b),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.raw);
    assert!(listed.body["items"].as_array().expect("items").is_empty());

    c.restart(true).await;
    let started = Instant::now();
    loop {
        if c.evo.read(|state| {
            state
                .webhook_instances
                .iter()
                .any(|instance| instance == control)
        }) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the eligible control channel webhook did not register on restart"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after_restart = evolution_calls(&c);
    assert_eq!(
        (
            after_restart.0,
            after_restart.1,
            after_restart.2,
            after_restart.3,
            after_restart.5,
            after_restart.6,
            after_restart.7
        ),
        (
            before.0, before.1, before.2, before.3, before.5, before.6, before.7
        ),
        "runtime restart did not reconcile the unowned name"
    );
    assert_eq!(
        c.evo.read(|state| state.webhook_requests),
        webhook_before + 1,
        "only the eligible control channel registered its webhook"
    );
    assert_eq!(
        c.evo.read(|state| {
            state
                .webhook_instances
                .iter()
                .filter(|instance| instance.as_str() == name)
                .count()
        }),
        webhook_registered_before,
        "the refused deferred name was not registered on restart"
    );
    assert_eq!(
        c.evo.read(|state| state.fetch_requests),
        fetch_before,
        "no phone lookup ran for the refused deferred name"
    );
    let still_refused = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(
        still_refused.status,
        StatusCode::CONFLICT,
        "{}",
        still_refused.raw
    );
    assert_eq!(code(&still_refused.body), "conflict");
    assert_eq!(evolution_calls(&c).5, before.5);

    c.evo.with(|state| {
        state
            .instances
            .get_mut(name)
            .expect("provider instance")
            .open = false;
    });
    let reclaimed = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(reclaimed.status, StatusCode::CREATED, "{}", reclaimed.raw);
    let reclaimed_id: IntegrationId = reclaimed.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, reclaimed_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
}

#[tokio::test]
async fn existing_instance_verification_errors_are_redacted_conflict() {
    let c = Scenario::new("verify-errors").await;
    let name = "verify-errors-x";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    c.evo.with(|state| {
        state.fail_logout = true;
        state.fail_delete = true;
    });
    let deleted = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::OK, "{}", deleted.raw);
    assert_eq!(deleted.body["details"]["evolution"], "failed");

    let cases = [
        (Some(""), false),
        (Some("connecting"), false),
        (Some("banana"), false),
        (None, true),
    ];
    for (override_state, fail_state) in cases {
        c.evo.with(|state| {
            state.state_override = override_state.map(str::to_owned);
            state.fail_state = fail_state;
        });
        let created_before = c.evo.read(|state| state.created);
        let claim = c
            .ask(
                Method::POST,
                &c.org_integrations(c.org_b),
                &c.token_b,
                Some(json!({
                    "kind": "whatsapp",
                    "status": "active",
                    "agent_id": c.agent_b.to_string(),
                    "config_json": {"evolution_instance_name": name},
                })),
                None,
            )
            .await;
        assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
        assert_eq!(code(&claim.body), "conflict");
        assert_eq!(claim.body["details"]["field"], "evolution_instance_name");
        assert!(!claim.raw.contains(&id.to_string()));
        assert!(!claim.raw.contains("banana"), "{}", claim.raw);
        assert!(!claim.raw.contains("state refused"), "{}", claim.raw);
        assert!(!claim.raw.contains("invalid_response"), "{}", claim.raw);
        assert_eq!(c.evo.read(|state| state.created), created_before);
        let listed = c
            .ask(
                Method::GET,
                &c.org_integrations(c.org_b),
                &c.token_b,
                None,
                None,
            )
            .await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.raw);
        assert!(listed.body["items"].as_array().expect("items").is_empty());
    }
}

#[tokio::test]
async fn unchanged_explicit_name_patch_skips_provisioning() {
    let c = Scenario::new("unchanged-name").await;
    let name = "unchanged-x";
    let new_department = c
        .store
        .departments()
        .create(
            c.org_a,
            NewDepartment {
                name: "Sales".to_owned(),
                description: String::new(),
            },
        )
        .expect("new department")
        .id;
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {
                    "evolution_instance_name": name,
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(qr.status, StatusCode::OK, "{}", qr.raw);
    let connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.raw);
    assert_eq!(connected.body["connection_state"], "connected");
    let before = evolution_calls(&c);
    let edited = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({
                "config_json": {
                    "evolution_instance_name": name,
                    "department_id": new_department.to_string(),
                },
            })),
            Some(1),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.raw);
    assert_eq!(edited.body["version"], 2);
    assert_eq!(
        edited.body["configuration"]["evolution_instance_name"],
        name
    );
    assert_eq!(
        edited.body["configuration"]["department_id"],
        new_department.to_string()
    );
    assert_eq!(edited.body["connection_state"], "connected");
    assert_eq!(evolution_calls(&c), before);

    let agent_name = "unchanged-agent";
    let agent_created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": agent_name},
            })),
            None,
        )
        .await;
    assert_eq!(
        agent_created.status,
        StatusCode::CREATED,
        "{}",
        agent_created.raw
    );
    let agent_id: IntegrationId = agent_created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let agent_qr = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, agent_id, "qrcode"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(agent_qr.status, StatusCode::OK, "{}", agent_qr.raw);
    let agent_connected = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_a, agent_id, "state"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        agent_connected.status,
        StatusCode::OK,
        "{}",
        agent_connected.raw
    );
    assert_eq!(agent_connected.body["connection_state"], "connected");
    let before_agent = evolution_calls(&c);
    let agent_edited = c
        .ask(
            Method::PATCH,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{}",
                c.org_a, c.agent_a, agent_id
            ),
            &c.token_a,
            Some(json!({
                "config_json": {"evolution_instance_name": agent_name},
            })),
            Some(1),
        )
        .await;
    assert_eq!(agent_edited.status, StatusCode::OK, "{}", agent_edited.raw);
    assert_eq!(agent_edited.body["version"], 2);
    assert_eq!(
        agent_edited.body["configuration"]["evolution_instance_name"],
        agent_name
    );
    assert_eq!(agent_edited.body["connection_state"], "connected");
    assert_eq!(evolution_calls(&c), before_agent);
}

#[tokio::test]
async fn waiting_rename_with_failed_pairing_reply_is_rejected() {
    let c = Scenario::new("waiting-rename-empty").await;
    let name = "waiting-empty-x";
    let renamed = "waiting-empty-y";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    c.evo.with(|state| state.empty_connect_replies = 3);
    let (create_entered, create_release) = c.evo.block_next_create(name);
    let qr_client = c.client.clone();
    let qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, id, "qrcode"));
    let qr_token = c.token_a.clone();
    let qr_task = tokio::spawn(async move {
        let response = qr_client
            .post(qr_url)
            .bearer_auth(qr_token)
            .header("If-Match", "1")
            .send()
            .await
            .expect("qrcode request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        (status, raw)
    });
    create_entered.notified().await;
    let patch_task = tokio::spawn(spawned_patch(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
        json!({"config_json": {"evolution_instance_name": renamed}}),
        1,
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !patch_task.is_finished(),
        "the rename waits before the pairing writes awaiting_scan"
    );
    create_release.notify_one();
    let (qr_status, qr_raw) = qr_task.await.expect("qrcode task");
    assert_eq!(qr_status, StatusCode::BAD_GATEWAY, "{qr_raw}");
    let qr_body: Value = serde_json::from_str(&qr_raw).unwrap_or(Value::Null);
    assert_eq!(code(&qr_body), "evolution_without_qr");
    let (patch_status, patch_raw) = patch_task.await.expect("patch task");
    assert_eq!(patch_status, StatusCode::CONFLICT, "{patch_raw}");
    let patch_body: Value = serde_json::from_str(&patch_raw).unwrap_or(Value::Null);
    assert_eq!(code(&patch_body), "conflict");
    assert!(
        c.evo.read(|state| !state.instances.contains_key(renamed)),
        "the rejected rename did not provision the next instance"
    );
    assert!(
        c.evo.read(|state| state
            .instances
            .get(name)
            .is_some_and(|instance| instance.open)),
        "the failed pairing left the provider instance open"
    );
    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 1);
    assert_eq!(shown.body["connection_state"], "awaiting_scan");
    assert_eq!(shown.body["configuration"]["evolution_instance_name"], name);
    let claim = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(claim.status, StatusCode::CONFLICT, "{}", claim.raw);
    assert_eq!(code(&claim.body), "instance_name_taken");
    assert!(claim.body["details"].get("integration_id").is_none());
    assert!(!claim.raw.contains(&id.to_string()));
    let disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &c.token_a,
            None,
            Some(1),
        )
        .await;
    assert_eq!(disconnect.status, StatusCode::OK, "{}", disconnect.raw);
    let released = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            Some(json!({"config_json": {"evolution_instance_name": null}})),
            Some(1),
        )
        .await;
    assert_eq!(released.status, StatusCode::OK, "{}", released.raw);
    assert_eq!(released.body["version"], 2);
    assert!(
        released.body["configuration"]
            .get("evolution_instance_name")
            .is_none(),
        "{}",
        released.raw
    );
    let reclaimer = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_b.to_string(),
                "config_json": {"evolution_instance_name": name},
            })),
            None,
        )
        .await;
    assert_eq!(reclaimer.status, StatusCode::CREATED, "{}", reclaimer.raw);
    let reclaimer_id: IntegrationId = reclaimer.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, reclaimer_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.raw);
    assert_eq!(state.body["connection_state"], "disconnected");
}

async fn assert_premature_binding_rejected(label: &str, include_instance_name: bool) {
    let c = Scenario::new(label).await;
    let name = "premature-x";
    let first_hold = "premature-hold-one";
    let second_hold = "premature-hold-two";
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {
                    "evolution_instance_name": name,
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    let id: IntegrationId = created.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let first = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": first_hold},
            })),
            None,
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.raw);
    let first_id: IntegrationId = first.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");
    let second = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": c.agent_a.to_string(),
                "config_json": {"evolution_instance_name": second_hold},
            })),
            None,
        )
        .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.raw);
    let second_id: IntegrationId = second.body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");

    let (first_entered, first_release) = c.evo.block_next_connect(first_hold);
    let first_qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, first_id, "qrcode"));
    let first_qr = tokio::spawn(spawned_qr(
        c.client.clone(),
        first_qr_url,
        c.token_a.clone(),
        1,
    ));
    first_entered.notified().await;

    let removal = tokio::spawn(spawned_patch(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
        json!({
            "config_json": {
                "evolution_instance_name": null,
                "department_id": c.department_a.to_string(),
            },
        }),
        1,
    ));

    let retained = if include_instance_name {
        json!({
            "config_json": {
                "evolution_instance_name": name,
                "department_id": c.department_a.to_string(),
            },
        })
    } else {
        json!({
            "config_json": {"department_id": c.department_a.to_string()},
        })
    };
    let premature = tokio::spawn(spawned_patch(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integration(c.org_a, id)),
        c.token_a.clone(),
        retained,
        2,
    ));

    let (premature_status, premature_raw) =
        tokio::time::timeout(Duration::from_secs(15), premature)
            .await
            .expect("the premature edit is rejected without waiting for the released binding")
            .expect("premature patch task");
    assert_eq!(
        premature_status,
        StatusCode::PRECONDITION_FAILED,
        "{premature_raw}"
    );
    let premature_body: Value = serde_json::from_str(&premature_raw).unwrap_or(Value::Null);
    assert_eq!(code(&premature_body), "version_conflict");
    assert!(
        !first_qr.is_finished(),
        "the first pairing still holds the mutation lock when the premature edit is rejected"
    );

    first_release.notify_one();
    let (first_status, first_raw) = first_qr.await.expect("first qr task");
    assert_eq!(first_status, StatusCode::OK, "{first_raw}");
    let (removal_status, removal_raw) = tokio::time::timeout(Duration::from_secs(15), removal)
        .await
        .expect("removal queued before the second pairing")
        .expect("removal task");
    assert_eq!(removal_status, StatusCode::OK, "{removal_raw}");
    let removal_body: Value = serde_json::from_str(&removal_raw).unwrap_or(Value::Null);
    assert_eq!(removal_body["version"], 2);
    assert!(
        removal_body["configuration"]
            .get("evolution_instance_name")
            .is_none(),
        "{removal_raw}"
    );

    let (second_entered, second_release) = c.evo.block_next_connect(second_hold);
    let second_qr_url = format!("{}{}", c.base, c.org_whatsapp(c.org_a, second_id, "qrcode"));
    let second_qr = tokio::spawn(spawned_qr(
        c.client.clone(),
        second_qr_url,
        c.token_a.clone(),
        1,
    ));
    second_entered.notified().await;

    let (create_entered, create_release) = c.evo.block_next_create(name);
    let claim = tokio::spawn(spawned_post(
        c.client.clone(),
        format!("{}{}", c.base, c.org_integrations(c.org_b)),
        c.token_b.clone(),
        json!({
            "kind": "whatsapp",
            "status": "active",
            "agent_id": c.agent_b.to_string(),
            "config_json": {"evolution_instance_name": name},
        }),
    ));
    create_entered.notified().await;

    second_release.notify_one();
    let (second_status, second_raw) = second_qr.await.expect("second qr task");
    assert_eq!(second_status, StatusCode::OK, "{second_raw}");

    create_release.notify_one();
    let (claim_status, claim_raw) = claim.await.expect("claim task");
    assert_eq!(claim_status, StatusCode::CREATED, "{claim_raw}");
    let claim_body: Value = serde_json::from_str(&claim_raw).unwrap_or(Value::Null);
    assert_eq!(claim_body["configuration"]["evolution_instance_name"], name);
    let claim_id: IntegrationId = claim_body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id");

    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, id),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["version"], 2);
    assert!(
        shown.body["configuration"]
            .get("evolution_instance_name")
            .is_none(),
        "{}",
        shown.raw
    );
    assert_eq!(
        shown.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    let rows = c
        .store
        .list_whatsapp_integrations()
        .expect("lists whatsapp rows");
    let named_owners = rows
        .iter()
        .filter(|row| {
            row.config_json
                .get("evolution_instance_name")
                .and_then(Value::as_str)
                == Some(name)
        })
        .count();
    assert_eq!(named_owners, 1, "exactly the new owner holds the name");
    let claim_state = c
        .ask(
            Method::GET,
            &c.org_whatsapp(c.org_b, claim_id, "state"),
            &c.token_b,
            None,
            None,
        )
        .await;
    assert_eq!(claim_state.status, StatusCode::OK, "{}", claim_state.raw);
    assert_eq!(claim_state.body["connection_state"], "disconnected");
}

#[tokio::test]
async fn premature_same_name_patch_does_not_restore_released_binding() {
    assert_premature_binding_rejected("premature-same-name", true).await;
}

#[tokio::test]
async fn premature_omitted_name_patch_does_not_restore_released_binding() {
    assert_premature_binding_rejected("premature-omitted-name", false).await;
}

fn id_of_body(body: &Value) -> IntegrationId {
    body["id"]
        .as_str()
        .expect("integration id")
        .parse()
        .expect("integration id")
}

fn integrations_count(c: &Scenario, org: OrgId) -> usize {
    c.store
        .list_org_integrations(org, poph_store::Page::with_limit(200), None)
        .expect("lists integrations")
        .len()
}

fn list_owner_query(org: OrgId, query: &str) -> String {
    format!("/admin/v1/orgs/{org}/integrations?{query}")
}

#[tokio::test]
async fn member_owned_channel_is_created_with_owner_fields_and_filtered_listing() {
    let c = Scenario::new("owner-create").await;
    let manager = c.external_token(TENANT_A, "mgr_alice", &["manager"]);
    let route = c.org_integrations(c.org_a);
    let created = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({
                "kind": "whatsapp",
                "owner_actor_id": "user:alice",
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["owner_kind"], "member");
    assert_eq!(created.body["owner_actor_id"], "user:alice");
    assert_eq!(created.body["agent_id"], Value::Null);
    assert_eq!(created.body["configuration"], json!({}));
    let alice_one = id_of_body(&created.body);
    let stored = c
        .store
        .get_org_integration(c.org_a, alice_one)
        .expect("reads the created integration");
    assert_eq!(stored.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(stored.owner_kind(), "member");
    let channel = c
        .store
        .channel_integration(c.org_a, alice_one)
        .expect("reads the channel")
        .expect("channel exists");
    assert_eq!(channel.owner_kind(), "member");
    assert_eq!(channel.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(channel.department_id, None);

    let shown = c
        .ask(
            Method::GET,
            &c.org_integration(c.org_a, alice_one),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.raw);
    assert_eq!(shown.body["owner_kind"], "member");
    assert_eq!(shown.body["owner_actor_id"], "user:alice");
    assert_eq!(shown.body["agent_id"], Value::Null);

    let mut alice_ids = vec![alice_one];
    for _ in 0..2 {
        let extra = c
            .ask(
                Method::POST,
                &route,
                &manager,
                Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
                None,
            )
            .await;
        assert_eq!(extra.status, StatusCode::CREATED, "{}", extra.raw);
        alice_ids.push(id_of_body(&extra.body));
    }
    let bob = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:bob" })),
            None,
        )
        .await;
    assert_eq!(bob.status, StatusCode::CREATED, "{}", bob.raw);
    let bob_id = id_of_body(&bob.body);
    let assisted = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({ "kind": "whatsapp", "agent_id": c.agent_a.to_string() })),
            None,
        )
        .await;
    assert_eq!(assisted.status, StatusCode::CREATED, "{}", assisted.raw);
    assert_eq!(assisted.body["owner_kind"], "agent");
    assert_eq!(assisted.body["owner_actor_id"], Value::Null);
    assert_eq!(assisted.body["agent_id"], c.agent_a.to_string());
    let assisted_id = id_of_body(&assisted.body);
    let unowned = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            None,
        )
        .await;
    assert_eq!(unowned.status, StatusCode::CREATED, "{}", unowned.raw);
    assert_eq!(unowned.body["owner_kind"], "none");
    assert_eq!(unowned.body["owner_actor_id"], Value::Null);
    assert_eq!(unowned.body["agent_id"], Value::Null);

    let all = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.raw);
    let items = all.body["items"].as_array().expect("items");
    assert_eq!(items.len(), 6);
    for item in items {
        assert!(item.get("owner_kind").is_some(), "{}", all.raw);
        assert!(item.get("owner_actor_id").is_some(), "{}", all.raw);
        let kind = item["owner_kind"].as_str().expect("owner kind");
        match kind {
            "member" => assert!(item["owner_actor_id"].is_string(), "{}", all.raw),
            "agent" | "none" => assert_eq!(item["owner_actor_id"], Value::Null),
            other => panic!("unexpected owner kind {other}"),
        }
    }

    let filtered = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Aalice&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(filtered.status, StatusCode::OK, "{}", filtered.raw);
    let filtered_items = filtered.body["items"].as_array().expect("filtered items");
    assert_eq!(filtered_items.len(), 3, "{}", filtered.raw);
    let mut filtered_ids: Vec<IntegrationId> = filtered_items.iter().map(id_of_body).collect();
    filtered_ids.sort();
    let mut expected = alice_ids.clone();
    expected.sort();
    assert_eq!(filtered_ids, expected);
    for item in filtered_items {
        assert_eq!(item["owner_kind"], "member");
        assert_eq!(item["owner_actor_id"], "user:alice");
        assert_eq!(item["agent_id"], Value::Null);
    }
    assert_eq!(filtered.body["next_cursor"], Value::Null);

    let trimmed = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=%20user%3Aalice%20&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(trimmed.status, StatusCode::OK, "{}", trimmed.raw);
    assert_eq!(
        trimmed.body["items"]
            .as_array()
            .expect("trimmed items")
            .len(),
        3
    );

    let bob_list = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Abob&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(bob_list.status, StatusCode::OK, "{}", bob_list.raw);
    let bob_items = bob_list.body["items"].as_array().expect("bob items");
    assert_eq!(bob_items.len(), 1);
    assert_eq!(id_of_body(&bob_items[0]), bob_id);

    let unknown = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Anobody&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(unknown.status, StatusCode::OK, "{}", unknown.raw);
    assert!(
        unknown.body["items"]
            .as_array()
            .expect("unknown items")
            .is_empty()
    );
    assert_eq!(unknown.body["next_cursor"], Value::Null);

    let empty = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST, "{}", empty.raw);
    assert_eq!(code(&empty.body), "validation_error");
    assert_eq!(empty.body["details"]["field"], "owner_actor_id");

    let page_one = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Aalice&limit=2"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(page_one.status, StatusCode::OK, "{}", page_one.raw);
    let first_items = page_one.body["items"].as_array().expect("first page");
    assert_eq!(first_items.len(), 2);
    let cursor = page_one.body["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    let page_two = c
        .ask(
            Method::GET,
            &list_owner_query(
                c.org_a,
                &format!("owner_actor_id=user%3Aalice&limit=2&cursor={cursor}"),
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(page_two.status, StatusCode::OK, "{}", page_two.raw);
    let second_items = page_two.body["items"].as_array().expect("second page");
    assert_eq!(second_items.len(), 1);
    assert_eq!(page_two.body["next_cursor"], Value::Null);
    let mut paged_ids: Vec<IntegrationId> = first_items
        .iter()
        .chain(second_items.iter())
        .map(id_of_body)
        .collect();
    paged_ids.sort();
    assert_eq!(paged_ids, expected);

    let patched = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, alice_one),
            &manager,
            Some(json!({ "status": "inactive" })),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["status"], "inactive");
    assert_eq!(patched.body["owner_kind"], "member");
    assert_eq!(patched.body["owner_actor_id"], "user:alice");
    let renamed = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, alice_one),
            &manager,
            Some(json!({ "config_json": { "evolution_instance_name": null } })),
            Some(2),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.raw);
    assert_eq!(renamed.body["owner_kind"], "member");
    assert_eq!(renamed.body["owner_actor_id"], "user:alice");
    assert_eq!(renamed.body["version"], 3);
    assert_eq!(renamed.body["configuration"], json!({}));
    let department_patch = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, alice_one),
            &manager,
            Some(json!({
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(3),
        )
        .await;
    assert_eq!(
        department_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        department_patch.raw
    );
    assert_eq!(code(&department_patch.body), "validation_error");
    assert_eq!(department_patch.body["details"]["field"], "department_id");
    let unchanged_owner = c
        .store
        .get_org_integration(c.org_a, alice_one)
        .expect("reads the patched integration");
    assert_eq!(unchanged_owner.version, 3);
    assert_eq!(
        unchanged_owner.owner_actor_id.as_deref(),
        Some("user:alice")
    );

    let per_agent_list = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations?limit=200",
                c.org_a, c.agent_a
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        per_agent_list.status,
        StatusCode::OK,
        "{}",
        per_agent_list.raw
    );
    let per_agent_items = per_agent_list.body["items"].as_array().expect("items");
    assert_eq!(per_agent_items.len(), 1);
    assert_eq!(id_of_body(&per_agent_items[0]), assisted_id);
    assert_eq!(per_agent_items[0]["owner_kind"], "agent");
    assert_eq!(per_agent_items[0]["owner_actor_id"], Value::Null);
    assert_eq!(per_agent_items[0]["agent_id"], c.agent_a.to_string());
    let per_agent_show = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{assisted_id}",
                c.org_a, c.agent_a
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        per_agent_show.status,
        StatusCode::OK,
        "{}",
        per_agent_show.raw
    );
    assert_eq!(per_agent_show.body["owner_kind"], "agent");
    assert_eq!(per_agent_show.body["owner_actor_id"], Value::Null);
    let anchor_show = c
        .ask(
            Method::GET,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{alice_one}",
                c.org_a, c.agent_a
            ),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(
        anchor_show.status,
        StatusCode::NOT_FOUND,
        "{}",
        anchor_show.raw
    );

    let foreign = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_b),
            &c.token_b,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(foreign.status, StatusCode::CREATED, "{}", foreign.raw);
    let foreign_id = id_of_body(&foreign.body);
    let scoped = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Aalice&limit=200"),
            &c.token_a,
            None,
            None,
        )
        .await;
    assert_eq!(scoped.status, StatusCode::OK, "{}", scoped.raw);
    let scoped_ids: Vec<IntegrationId> = scoped.body["items"]
        .as_array()
        .expect("scoped items")
        .iter()
        .map(id_of_body)
        .collect();
    assert!(!scoped_ids.contains(&foreign_id));
    assert_eq!(scoped_ids.len(), 3);
    let foreign_manager = c.external_token(TENANT_B, "mgr_org_b", &["manager"]);
    let cross_org = c
        .ask(
            Method::GET,
            &list_owner_query(c.org_a, "owner_actor_id=user%3Aalice&limit=200"),
            &foreign_manager,
            None,
            None,
        )
        .await;
    assert_eq!(cross_org.status, StatusCode::FORBIDDEN, "{}", cross_org.raw);
    assert_eq!(code(&cross_org.body), "forbidden");
}

#[tokio::test]
async fn member_owner_create_requires_manager_and_rejects_invalid_owner_or_department() {
    let c = Scenario::new("owner-validation").await;
    let route = c.org_integrations(c.org_a);
    let operator = c.external_token(TENANT_A, "oper_1", &["operator"]);
    let viewer = c.external_token(TENANT_A, "view_1", &["viewer"]);
    let manager = c.external_token(TENANT_A, "mgr_2", &["manager"]);

    let operator_owner = c
        .ask(
            Method::POST,
            &route,
            &operator,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(
        operator_owner.status,
        StatusCode::FORBIDDEN,
        "{}",
        operator_owner.raw
    );
    assert_eq!(code(&operator_owner.body), "forbidden");
    assert_eq!(integrations_count(&c, c.org_a), 0);

    let ownerless_operator = c
        .ask(
            Method::POST,
            &route,
            &operator,
            Some(json!({
                "kind": "whatsapp",
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            None,
        )
        .await;
    assert_eq!(
        ownerless_operator.status,
        StatusCode::CREATED,
        "{}",
        ownerless_operator.raw
    );
    assert_eq!(ownerless_operator.body["owner_kind"], "none");
    assert_eq!(integrations_count(&c, c.org_a), 1);

    let viewer_owner = c
        .ask(
            Method::POST,
            &route,
            &viewer,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(
        viewer_owner.status,
        StatusCode::FORBIDDEN,
        "{}",
        viewer_owner.raw
    );
    assert_eq!(code(&viewer_owner.body), "forbidden");
    let viewer_ownerless = c
        .ask(
            Method::POST,
            &route,
            &viewer,
            Some(json!({ "kind": "whatsapp" })),
            None,
        )
        .await;
    assert_eq!(
        viewer_ownerless.status,
        StatusCode::FORBIDDEN,
        "{}",
        viewer_ownerless.raw
    );
    assert_eq!(integrations_count(&c, c.org_a), 1);

    for roles in [&["admin"][..], &["owner"][..], &["manager"][..]] {
        let token = c.external_token(TENANT_A, "privileged", roles);
        let response = c
            .ask(
                Method::POST,
                &route,
                &token,
                Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
                None,
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::CREATED,
            "{roles:?}: {}",
            response.raw
        );
        assert_eq!(response.body["owner_kind"], "member");
        assert_eq!(response.body["owner_actor_id"], "user:alice");
    }
    let org_token_owner = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(
        org_token_owner.status,
        StatusCode::CREATED,
        "{}",
        org_token_owner.raw
    );
    let baseline = integrations_count(&c, c.org_a);

    let both = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": c.agent_a.to_string(),
                "owner_actor_id": "user:alice",
            })),
            None,
        )
        .await;
    assert_eq!(
        both.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        both.raw
    );
    assert_eq!(code(&both.body), "validation_error");
    assert_eq!(both.body["details"]["field"], "owner_actor_id");
    assert_eq!(integrations_count(&c, c.org_a), baseline);

    for configuration in [
        json!({ "department_id": c.department_a.to_string() }),
        json!({ "department_id": null }),
    ] {
        let with_department = c
            .ask(
                Method::POST,
                &route,
                &manager,
                Some(json!({
                    "kind": "whatsapp",
                    "owner_actor_id": "user:alice",
                    "config_json": configuration,
                })),
                None,
            )
            .await;
        assert_eq!(
            with_department.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            with_department.raw
        );
        assert_eq!(code(&with_department.body), "validation_error");
        assert_eq!(with_department.body["details"]["field"], "department_id");
        assert_eq!(integrations_count(&c, c.org_a), baseline);
    }

    let calls_before = evolution_calls(&c);
    for invalid in ["", "   ", &"u".repeat(201)] {
        let response = c
            .ask(
                Method::POST,
                &route,
                &manager,
                Some(json!({
                    "kind": "whatsapp",
                    "owner_actor_id": invalid,
                    "config_json": { "evolution_instance_name": "never-created" },
                })),
                None,
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{invalid:?}: {}",
            response.raw
        );
        assert_eq!(code(&response.body), "validation_error");
        assert_eq!(response.body["details"]["field"], "owner_actor_id");
        assert_eq!(integrations_count(&c, c.org_a), baseline);
    }
    let non_text = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": 42 })),
            None,
        )
        .await;
    assert_eq!(
        non_text.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        non_text.raw
    );
    assert_eq!(code(&non_text.body), "validation_error");
    assert_eq!(non_text.body["details"]["field"], "owner_actor_id");
    assert_eq!(evolution_calls(&c), calls_before);

    let trimmed = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "  user:spacey  " })),
            None,
        )
        .await;
    assert_eq!(trimmed.status, StatusCode::CREATED, "{}", trimmed.raw);
    assert_eq!(trimmed.body["owner_actor_id"], "user:spacey");
    let longest = "u".repeat(200);
    let longest_created = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": longest })),
            None,
        )
        .await;
    assert_eq!(
        longest_created.status,
        StatusCode::CREATED,
        "{}",
        longest_created.raw
    );
    assert_eq!(longest_created.body["owner_actor_id"], longest);
    assert_eq!(longest_created.body["owner_kind"], "member");
    let baseline = integrations_count(&c, c.org_a);

    c.store
        .actor_offboarding()
        .apply(c.org_a, "evt-offboard-owner", "user:gone", 1_000)
        .expect("offboards the actor");
    let offboarded = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({
                "kind": "whatsapp",
                "owner_actor_id": "user:gone",
                "config_json": { "evolution_instance_name": "never-created" },
            })),
            None,
        )
        .await;
    assert_eq!(
        offboarded.status,
        StatusCode::CONFLICT,
        "{}",
        offboarded.raw
    );
    assert_eq!(code(&offboarded.body), "conflict");
    assert_eq!(integrations_count(&c, c.org_a), baseline);
    assert_eq!(evolution_calls(&c), calls_before);

    let per_agent = c
        .ask(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations",
                c.org_a, c.agent_a
            ),
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(
        per_agent.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        per_agent.raw
    );
    assert_eq!(code(&per_agent.body), "validation_error");
    assert_eq!(per_agent.body["details"]["field"], "owner_actor_id");

    let target = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(target.status, StatusCode::CREATED, "{}", target.raw);
    let target_id = id_of_body(&target.body);
    let per_agent_patch = c
        .ask(
            Method::PATCH,
            &format!(
                "/admin/v1/orgs/{}/agents/{}/integrations/{target_id}",
                c.org_a, c.agent_a
            ),
            &manager,
            Some(json!({ "owner_actor_id": "user:bob" })),
            Some(1),
        )
        .await;
    assert_eq!(
        per_agent_patch.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        per_agent_patch.raw
    );
    assert_eq!(code(&per_agent_patch.body), "validation_error");
    assert_eq!(per_agent_patch.body["details"]["field"], "owner_actor_id");
    let unchanged = c
        .store
        .get_org_integration(c.org_a, target_id)
        .expect("reads the unchanged integration");
    assert_eq!(unchanged.version, 1);
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:alice"));
}

fn audit_count(c: &Scenario, org: OrgId) -> usize {
    c.store
        .audit()
        .list(org, poph_store::Page::with_limit(200))
        .expect("lists audit")
        .len()
}

#[tokio::test]
async fn member_owned_channel_owner_change_disconnect_and_delete_require_manager() {
    let c = Scenario::new("owner-guard").await;
    let manager = c.external_token(TENANT_A, "mgr_guard", &["manager"]);
    let operator = c.external_token(TENANT_A, "oper_guard", &["operator"]);
    let route = c.org_integrations(c.org_a);

    let created = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({
                "kind": "whatsapp",
                "owner_actor_id": "user:alice",
                "config_json": { "evolution_instance_name": "guard-member" },
            })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["owner_kind"], "member");
    assert_eq!(created.body["owner_actor_id"], "user:alice");
    let id = id_of_body(&created.body);
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("reads anchor")
        .expect("anchor exists");
    let conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("guard-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("anchor conversation");
    let conversation_before = c
        .store
        .conversations()
        .get(c.org_a, conversation.id)
        .expect("conversation before");
    let evo_before = evolution_calls(&c);
    let audit_before = audit_count(&c, c.org_a);
    let events_before = conversation_updated_events(&c, c.org_a, conversation.id);

    for body in [
        json!({ "agent_id": c.agent_a.to_string() }),
        json!({ "agent_id": null }),
    ] {
        let response = c
            .ask(
                Method::PATCH,
                &c.org_integration(c.org_a, id),
                &operator,
                Some(body),
                Some(1),
            )
            .await;
        assert_eq!(response.status, StatusCode::FORBIDDEN, "{}", response.raw);
        assert_eq!(code(&response.body), "forbidden");
    }
    let disconnect_denied = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &operator,
            None,
            Some(1),
        )
        .await;
    assert_eq!(
        disconnect_denied.status,
        StatusCode::FORBIDDEN,
        "{}",
        disconnect_denied.raw
    );
    assert_eq!(code(&disconnect_denied.body), "forbidden");
    let delete_denied = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, id),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(
        delete_denied.status,
        StatusCode::FORBIDDEN,
        "{}",
        delete_denied.raw
    );
    assert_eq!(code(&delete_denied.body), "forbidden");
    assert_eq!(evolution_calls(&c), evo_before);
    assert_eq!(audit_count(&c, c.org_a), audit_before);
    assert_eq!(agent_change_audits(&c, c.org_a, id).len(), 0);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, conversation.id),
        events_before
    );
    let conversation_after = c
        .store
        .conversations()
        .get(c.org_a, conversation.id)
        .expect("conversation after");
    assert_eq!(conversation_after.version, conversation_before.version);
    assert_eq!(conversation_after.agent_id, conversation_before.agent_id);
    assert_eq!(conversation_after.status, conversation_before.status);
    let stored = c
        .store
        .get_org_integration(c.org_a, id)
        .expect("reads the member-owned channel");
    assert_eq!(stored.version, 1);
    assert_eq!(stored.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(stored.owner_kind(), "member");
    assert!(!stored.has_assistant);

    let changed = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, id),
            &manager,
            Some(json!({ "agent_id": c.agent_a.to_string() })),
            Some(1),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.raw);
    assert_eq!(changed.body["agent_id"], c.agent_a.to_string());
    assert_eq!(changed.body["owner_kind"], "agent");
    assert_eq!(changed.body["owner_actor_id"], Value::Null);
    assert_eq!(changed.body["version"], 2);
    let changed_stored = c
        .store
        .get_org_integration(c.org_a, id)
        .expect("reads the changed channel");
    assert_eq!(changed_stored.owner_actor_id, None);
    assert_eq!(changed_stored.version, 2);

    let second = c
        .ask(
            Method::POST,
            &route,
            &manager,
            Some(json!({
                "kind": "whatsapp",
                "owner_actor_id": "user:bob",
                "config_json": { "evolution_instance_name": "guard-member-two" },
            })),
            None,
        )
        .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.raw);
    assert_eq!(second.body["owner_kind"], "member");
    let second_id = id_of_body(&second.body);
    let before_manager_disconnect = evolution_calls(&c);
    let manager_disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, second_id, "disconnect"),
            &manager,
            None,
            Some(1),
        )
        .await;
    assert_eq!(
        manager_disconnect.status,
        StatusCode::OK,
        "{}",
        manager_disconnect.raw
    );
    assert_eq!(manager_disconnect.body["disconnected"], true);
    let after_manager_disconnect = evolution_calls(&c);
    assert_eq!(
        after_manager_disconnect.2,
        before_manager_disconnect.2 + 1,
        "manager disconnect calls Evolution"
    );
    let disconnected_row = c
        .store
        .get_org_integration(c.org_a, second_id)
        .expect("reads disconnected channel");
    assert_eq!(disconnected_row.connection_state, "disconnected");
    assert_eq!(disconnected_row.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(disconnected_row.owner_kind(), "member");
    let manager_delete = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, second_id),
            &manager,
            None,
            None,
        )
        .await;
    assert_eq!(
        manager_delete.status,
        StatusCode::OK,
        "{}",
        manager_delete.raw
    );
    assert_eq!(manager_delete.body["deleted"], true);
    assert!(matches!(
        c.store.get_org_integration(c.org_a, second_id),
        Err(poph_store::StoreError::Domain(
            poph_types::DomainError::NotFound { .. }
        ))
    ));

    let second_agent = c
        .store
        .agents()
        .create(
            c.org_a,
            NewAgent {
                name: "Second attendant".to_owned(),
                slug: "second-attendant".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("second agent")
        .id;
    let assisted = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "agent_id": c.agent_a.to_string(),
                "config_json": { "evolution_instance_name": "reg-assisted" },
            })),
            None,
        )
        .await;
    assert_eq!(assisted.status, StatusCode::CREATED, "{}", assisted.raw);
    assert_eq!(assisted.body["owner_kind"], "agent");
    let assisted_id = id_of_body(&assisted.body);
    let assisted_patch = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, assisted_id),
            &operator,
            Some(json!({ "agent_id": second_agent.to_string() })),
            Some(1),
        )
        .await;
    assert_eq!(
        assisted_patch.status,
        StatusCode::OK,
        "{}",
        assisted_patch.raw
    );
    assert_eq!(assisted_patch.body["agent_id"], second_agent.to_string());
    assert_eq!(assisted_patch.body["owner_kind"], "agent");
    let assisted_disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, assisted_id, "disconnect"),
            &operator,
            None,
            Some(2),
        )
        .await;
    assert_eq!(
        assisted_disconnect.status,
        StatusCode::OK,
        "{}",
        assisted_disconnect.raw
    );
    assert_eq!(assisted_disconnect.body["disconnected"], true);
    let assisted_delete = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, assisted_id),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(
        assisted_delete.status,
        StatusCode::OK,
        "{}",
        assisted_delete.raw
    );
    assert_eq!(assisted_delete.body["deleted"], true);

    let assistant_less = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "config_json": {
                    "evolution_instance_name": "reg-none",
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(
        assistant_less.status,
        StatusCode::CREATED,
        "{}",
        assistant_less.raw
    );
    assert_eq!(assistant_less.body["owner_kind"], "none");
    let assistant_less_id = id_of_body(&assistant_less.body);
    let none_patch = c
        .ask(
            Method::PATCH,
            &c.org_integration(c.org_a, assistant_less_id),
            &operator,
            Some(json!({ "agent_id": second_agent.to_string() })),
            Some(1),
        )
        .await;
    assert_eq!(none_patch.status, StatusCode::OK, "{}", none_patch.raw);
    assert_eq!(none_patch.body["agent_id"], second_agent.to_string());
    assert_eq!(none_patch.body["owner_kind"], "agent");
    let none_disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, assistant_less_id, "disconnect"),
            &operator,
            None,
            Some(2),
        )
        .await;
    assert_eq!(
        none_disconnect.status,
        StatusCode::OK,
        "{}",
        none_disconnect.raw
    );
    assert_eq!(none_disconnect.body["disconnected"], true);
    let none_delete = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, assistant_less_id),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(none_delete.status, StatusCode::OK, "{}", none_delete.raw);
    assert_eq!(none_delete.body["deleted"], true);

    let ownerless_direct = c
        .ask(
            Method::POST,
            &route,
            &c.token_a,
            Some(json!({
                "kind": "whatsapp",
                "config_json": {
                    "evolution_instance_name": "reg-none-direct",
                    "department_id": c.department_a.to_string(),
                },
            })),
            None,
        )
        .await;
    assert_eq!(
        ownerless_direct.status,
        StatusCode::CREATED,
        "{}",
        ownerless_direct.raw
    );
    assert_eq!(ownerless_direct.body["owner_kind"], "none");
    assert_eq!(ownerless_direct.body["owner_actor_id"], Value::Null);
    assert_eq!(ownerless_direct.body["agent_id"], Value::Null);
    let ownerless_direct_id = id_of_body(&ownerless_direct.body);
    let ownerless_direct_disconnect = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, ownerless_direct_id, "disconnect"),
            &operator,
            None,
            Some(1),
        )
        .await;
    assert_eq!(
        ownerless_direct_disconnect.status,
        StatusCode::OK,
        "{}",
        ownerless_direct_disconnect.raw
    );
    assert_eq!(ownerless_direct_disconnect.body["disconnected"], true);
    let ownerless_direct_delete = c
        .ask(
            Method::DELETE,
            &c.org_integration(c.org_a, ownerless_direct_id),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(
        ownerless_direct_delete.status,
        StatusCode::OK,
        "{}",
        ownerless_direct_delete.raw
    );
    assert_eq!(ownerless_direct_delete.body["deleted"], true);
}

#[tokio::test]
async fn unconfigured_member_disconnect_checks_manager_authority_before_target_resolution() {
    let mut c = Scenario::new("owner-unconfigured").await;
    c.restart(false).await;
    let manager = c.external_token(TENANT_A, "mgr_unconf", &["manager"]);
    let operator = c.external_token(TENANT_A, "oper_unconf", &["operator"]);
    let created = c
        .ask(
            Method::POST,
            &c.org_integrations(c.org_a),
            &manager,
            Some(json!({ "kind": "whatsapp", "owner_actor_id": "user:alice" })),
            None,
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.raw);
    assert_eq!(created.body["owner_kind"], "member");
    assert_eq!(created.body["owner_actor_id"], "user:alice");
    assert_eq!(created.body["agent_id"], Value::Null);
    let id = id_of_body(&created.body);
    let before = c
        .store
        .get_org_integration(c.org_a, id)
        .expect("reads the member-owned channel");
    let audit_before = audit_count(&c, c.org_a);
    let evo_before = evolution_calls(&c);

    let denied = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &operator,
            None,
            Some(1),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.raw);
    assert_eq!(code(&denied.body), "forbidden");
    let unchanged = c
        .store
        .get_org_integration(c.org_a, id)
        .expect("reads after the operator refusal");
    assert_eq!(unchanged.version, before.version);
    assert_eq!(unchanged.connection_state, before.connection_state);
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(unchanged.owner_kind(), "member");
    assert_eq!(audit_count(&c, c.org_a), audit_before);
    assert_eq!(evolution_calls(&c), evo_before);

    let managed = c
        .ask(
            Method::POST,
            &c.org_whatsapp(c.org_a, id, "disconnect"),
            &manager,
            None,
            Some(1),
        )
        .await;
    assert_eq!(managed.status, StatusCode::CONFLICT, "{}", managed.raw);
    assert_eq!(code(&managed.body), "whatsapp_not_configured");
    let after_manager = c
        .store
        .get_org_integration(c.org_a, id)
        .expect("reads after the manager refusal");
    assert_eq!(after_manager.version, before.version);
    assert_eq!(after_manager.connection_state, before.connection_state);
    assert_eq!(after_manager.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(audit_count(&c, c.org_a), audit_before);
    assert_eq!(evolution_calls(&c), evo_before);
}

#[tokio::test]
async fn org_patch_owner_change_repoints_conversations_without_calling_evolution() {
    let c = Scenario::new("owner-change").await;
    let manager = c.external_token(TENANT_A, "mgr_owner_change", &["manager"]);
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({
                "evolution_instance_name": "owner-change-line",
                "phone": "55219990010",
            }),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    c.store
        .set_integration_connection_state(c.org_a, integration_id, "connected")
        .expect("sets connected");
    let route = c.org_integration(c.org_a, integration_id);

    let open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-open".to_owned()),
                target_department: None,
            },
        )
        .expect("open conversation");
    let queued = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-queued".to_owned()),
                target_department: None,
            },
        )
        .expect("queued conversation");
    c.store
        .conversations()
        .transfer(
            c.org_a,
            queued.id,
            None,
            Some("user:system".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers to queue");
    let assigned = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-assigned".to_owned()),
                target_department: None,
            },
        )
        .expect("assigned conversation");
    c.store
        .conversations()
        .takeover_audited(c.org_a, assigned.id, "user:handler".to_owned())
        .expect("takeover");
    let closed = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-closed".to_owned()),
                target_department: None,
            },
        )
        .expect("closed conversation");
    let closed_version = c
        .store
        .conversations()
        .get(c.org_a, closed.id)
        .expect("reads closed")
        .version;
    c.store
        .conversations()
        .close_audited(c.org_a, closed.id, closed_version, "token-close".to_owned())
        .expect("closes conversation");

    let open_before = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open before");
    let queued_before = c
        .store
        .conversations()
        .get(c.org_a, queued.id)
        .expect("queued before");
    let assigned_before = c
        .store
        .conversations()
        .get(c.org_a, assigned.id)
        .expect("assigned before");
    let closed_before = c
        .store
        .conversations()
        .get(c.org_a, closed.id)
        .expect("closed before");
    let assigned_assignment_before = c
        .store
        .conversations()
        .assignments(c.org_a, &[assigned.id])
        .expect("assignment")
        .remove(&assigned.id)
        .expect("assignment row");
    let open_updated_events = conversation_updated_events(&c, c.org_a, open.id);
    let queued_updated_events = conversation_updated_events(&c, c.org_a, queued.id);
    let assigned_updated_events = conversation_updated_events(&c, c.org_a, assigned.id);
    let open_assignment_events = assignment_changed_events(&c, c.org_a, open.id);
    let queued_assignment_events = assignment_changed_events(&c, c.org_a, queued.id);
    let assigned_assignment_events = assignment_changed_events(&c, c.org_a, assigned.id);
    let evo_before = evolution_calls(&c);

    let member = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": "user:alice" })),
            Some(1),
        )
        .await;
    assert_eq!(member.status, StatusCode::OK, "{}", member.raw);
    assert_eq!(member.body["owner_kind"], "member");
    assert_eq!(member.body["owner_actor_id"], "user:alice");
    assert!(member.body["agent_id"].is_null(), "{}", member.raw);
    assert_eq!(member.body["version"], 2);
    assert_eq!(
        member.body["configuration"]["evolution_instance_name"],
        "owner-change-line"
    );
    assert_eq!(member.body["configuration"]["phone"], "55219990010");
    assert_eq!(evolution_calls(&c), evo_before);
    let anchor = c
        .store
        .agents()
        .no_assistant_anchor(c.org_a)
        .expect("reads anchor")
        .expect("anchor exists");

    let open_after = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open after");
    assert_eq!(open_after.agent_id, anchor);
    assert_eq!(open_after.status, ConversationStatus::Transferred);
    assert_eq!(open_after.version, open_before.version + 1);
    assert_eq!(open_after.target_department, None);
    let open_assignment_after = c
        .store
        .conversations()
        .assignments(c.org_a, &[open.id])
        .expect("assignment")
        .remove(&open.id)
        .expect("assignment row");
    assert_eq!(
        open_assignment_after.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert!(open_assignment_after.assigned_at.is_some());
    assert_eq!(
        conversation_updated_events(&c, c.org_a, open.id),
        open_updated_events + 1
    );
    assert_eq!(
        assignment_changed_events(&c, c.org_a, open.id),
        open_assignment_events + 1
    );

    let queued_after = c
        .store
        .conversations()
        .get(c.org_a, queued.id)
        .expect("queued after");
    assert_eq!(queued_after.agent_id, anchor);
    assert_eq!(queued_after.status, ConversationStatus::Transferred);
    assert_eq!(queued_after.version, queued_before.version + 1);
    let queued_assignment_after = c
        .store
        .conversations()
        .assignments(c.org_a, &[queued.id])
        .expect("assignment")
        .remove(&queued.id)
        .expect("assignment row");
    assert_eq!(
        queued_assignment_after.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        conversation_updated_events(&c, c.org_a, queued.id),
        queued_updated_events + 1
    );
    assert_eq!(
        assignment_changed_events(&c, c.org_a, queued.id),
        queued_assignment_events + 1
    );

    let assigned_after = c
        .store
        .conversations()
        .get(c.org_a, assigned.id)
        .expect("assigned after");
    assert_eq!(assigned_after.agent_id, anchor);
    assert_eq!(assigned_after.status, ConversationStatus::Transferred);
    assert_eq!(assigned_after.version, assigned_before.version + 1);
    let assigned_assignment_after = c
        .store
        .conversations()
        .assignments(c.org_a, &[assigned.id])
        .expect("assignment")
        .remove(&assigned.id)
        .expect("assignment row");
    assert_eq!(assigned_assignment_after, assigned_assignment_before);
    assert_eq!(
        conversation_updated_events(&c, c.org_a, assigned.id),
        assigned_updated_events + 1
    );
    assert_eq!(
        assignment_changed_events(&c, c.org_a, assigned.id),
        assigned_assignment_events
    );

    let closed_after = c
        .store
        .conversations()
        .get(c.org_a, closed.id)
        .expect("closed after");
    assert_eq!(closed_after, closed_before);

    let owner_audits = owner_change_audits(&c, c.org_a, integration_id);
    assert_eq!(owner_audits.len(), 1);
    let detail = audit_detail(&owner_audits[0]);
    assert!(detail["previous_owner_actor_id"].is_null());
    assert_eq!(detail["owner_actor_id"], "user:alice");
    assert_eq!(detail["owner_kind"], "member");
    assert_eq!(detail["conversations_changed"], 3);
    assert_eq!(agent_change_audits(&c, c.org_a, integration_id).len(), 1);

    let refused_release = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": null })),
            Some(2),
        )
        .await;
    assert_eq!(
        refused_release.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused_release.raw
    );
    assert_eq!(code(&refused_release.body), "department_required");
    assert_eq!(
        c.store
            .get_org_integration(c.org_a, integration_id)
            .expect("reads integration")
            .version,
        2
    );

    let released = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "owner_actor_id": null,
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(2),
        )
        .await;
    assert_eq!(released.status, StatusCode::OK, "{}", released.raw);
    assert_eq!(released.body["owner_kind"], "none");
    assert!(released.body["owner_actor_id"].is_null());
    assert!(released.body["agent_id"].is_null(), "{}", released.raw);
    assert_eq!(released.body["version"], 3);
    assert_eq!(
        released.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    assert_eq!(evolution_calls(&c), evo_before);

    let back_to_member = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": "user:bob" })),
            Some(3),
        )
        .await;
    assert_eq!(
        back_to_member.status,
        StatusCode::OK,
        "{}",
        back_to_member.raw
    );
    assert_eq!(back_to_member.body["owner_kind"], "member");
    assert_eq!(back_to_member.body["owner_actor_id"], "user:bob");
    assert_eq!(back_to_member.body["version"], 4);
    assert!(
        back_to_member.body["configuration"]
            .as_object()
            .expect("configuration object")
            .get("department_id")
            .is_none()
    );

    let as_assistant = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "agent_id": c.agent_a.to_string() })),
            Some(4),
        )
        .await;
    assert_eq!(as_assistant.status, StatusCode::OK, "{}", as_assistant.raw);
    assert_eq!(as_assistant.body["owner_kind"], "agent");
    assert!(as_assistant.body["owner_actor_id"].is_null());
    assert_eq!(as_assistant.body["agent_id"], c.agent_a.to_string());
    assert_eq!(as_assistant.body["version"], 5);
    assert_eq!(evolution_calls(&c), evo_before);
    let open_final = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open final");
    assert_eq!(open_final.agent_id, c.agent_a);
    assert_eq!(open_final.status, ConversationStatus::Transferred);
    let open_final_assignment = c
        .store
        .conversations()
        .assignments(c.org_a, &[open.id])
        .expect("assignment")
        .remove(&open.id)
        .expect("assignment row");
    assert_eq!(
        open_final_assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
}

#[tokio::test]
async fn org_patch_owner_change_authz_validation_and_both_null() {
    let c = Scenario::new("owner-authz").await;
    let manager = c.external_token(TENANT_A, "mgr_owner_authz", &["manager"]);
    let operator = c.external_token(TENANT_A, "oper_owner_authz", &["operator"]);
    let viewer = c.external_token(TENANT_A, "view_owner_authz", &["viewer"]);
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "owner-authz-line" }),
            None,
        )
        .expect("integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    c.store
        .set_integration_connection_state(c.org_a, integration_id, "connected")
        .expect("sets connected");
    let route = c.org_integration(c.org_a, integration_id);
    let open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-authz-open".to_owned()),
                target_department: None,
            },
        )
        .expect("open conversation");
    let open_before = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open before");
    let evo_before = evolution_calls(&c);
    let audits_before = audit_count(&c, c.org_a);
    let events_before = c
        .store
        .org_events()
        .list_since(c.org_a, None, 1_000)
        .expect("reads events")
        .len();

    for (label, token) in [("operator", &operator), ("viewer", &viewer)] {
        for (body, version) in [
            (json!({ "owner_actor_id": "user:bob" }), 1),
            (json!({ "owner_actor_id": "user:bob" }), 99),
        ] {
            let response = c
                .ask(Method::PATCH, &route, token, Some(body), Some(version))
                .await;
            assert_eq!(
                response.status,
                StatusCode::FORBIDDEN,
                "{label}: {}",
                response.raw
            );
            assert_eq!(code(&response.body), "forbidden", "{label}");
        }
    }
    let unchanged = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads integration");
    assert_eq!(unchanged.version, 1);
    assert_eq!(unchanged.owner_actor_id, None);
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, open.id)
            .expect("open unchanged"),
        open_before
    );
    assert_eq!(evolution_calls(&c), evo_before);
    assert_eq!(audit_count(&c, c.org_a), audits_before);
    assert_eq!(
        c.store
            .org_events()
            .list_since(c.org_a, None, 1_000)
            .expect("reads events")
            .len(),
        events_before
    );

    for body in [
        json!({ "owner_actor_id": "user:bob", "agent_id": c.agent_a.to_string() }),
        json!({ "owner_actor_id": "user:bob", "agent_id": null }),
        json!({ "owner_actor_id": null, "agent_id": c.agent_a.to_string() }),
    ] {
        let response = c
            .ask(Method::PATCH, &route, &manager, Some(body), Some(1))
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            response.raw
        );
        assert_eq!(code(&response.body), "validation_error");
        assert_eq!(response.body["details"]["field"], "owner_actor_id");
    }
    let with_department = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "owner_actor_id": "user:bob",
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        with_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        with_department.raw
    );
    assert_eq!(with_department.body["details"]["field"], "department_id");
    for invalid in [json!("   "), json!(42)] {
        let response = c
            .ask(
                Method::PATCH,
                &route,
                &manager,
                Some(json!({ "owner_actor_id": invalid })),
                Some(1),
            )
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            response.raw
        );
        assert_eq!(code(&response.body), "validation_error");
        assert_eq!(response.body["details"]["field"], "owner_actor_id");
    }
    c.store
        .actor_offboarding()
        .apply(c.org_a, "evt-mch08-offboard", "user:gone", 1_000)
        .expect("offboards the actor");
    let audits_after_offboard = audit_count(&c, c.org_a);
    let offboarded = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": "user:gone" })),
            Some(1),
        )
        .await;
    assert_eq!(
        offboarded.status,
        StatusCode::CONFLICT,
        "{}",
        offboarded.raw
    );
    assert_eq!(code(&offboarded.body), "conflict");
    let stale = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": "user:bob" })),
            Some(99),
        )
        .await;
    assert_eq!(
        stale.status,
        StatusCode::PRECONDITION_FAILED,
        "{}",
        stale.raw
    );
    assert_eq!(code(&stale.body), "version_conflict");
    let unchanged = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads integration");
    assert_eq!(unchanged.version, 1);
    assert_eq!(unchanged.owner_actor_id, None);
    assert_eq!(evolution_calls(&c), evo_before);
    assert_eq!(audit_count(&c, c.org_a), audits_after_offboard);
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, open.id)
            .expect("open unchanged"),
        open_before
    );

    let patched = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({ "owner_actor_id": "user:bob" })),
            Some(1),
        )
        .await;
    assert_eq!(patched.status, StatusCode::OK, "{}", patched.raw);
    assert_eq!(patched.body["owner_kind"], "member");
    assert_eq!(patched.body["owner_actor_id"], "user:bob");
    assert!(patched.body["agent_id"].is_null(), "{}", patched.raw);
    assert_eq!(patched.body["version"], 2);
    assert_eq!(evolution_calls(&c), evo_before);

    let member = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "owner-authz-member" }),
            None,
        )
        .expect("member integration");
    let member_id: IntegrationId = member.id.parse().expect("member id");
    c.store
        .set_integration_connection_state(c.org_a, member_id, "connected")
        .expect("sets connected");
    let member_route = c.org_integration(c.org_a, member_id);
    let member_open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: member.agent_id,
                integration_id: Some(member_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("owner-authz-member-open".to_owned()),
                target_department: None,
            },
        )
        .expect("member conversation");
    let member_open_before = c
        .store
        .conversations()
        .get(c.org_a, member_open.id)
        .expect("member open before");
    let evo_member = evolution_calls(&c);
    let audits_member = audit_count(&c, c.org_a);

    for (label, token) in [("operator", &operator), ("viewer", &viewer)] {
        for body in [
            json!({ "owner_actor_id": "user:bob" }),
            json!({
                "owner_actor_id": null,
                "config_json": { "department_id": c.department_a.to_string() },
            }),
            json!({ "agent_id": c.agent_a.to_string() }),
            json!({
                "agent_id": null,
                "config_json": { "department_id": c.department_a.to_string() },
            }),
        ] {
            let response = c
                .ask(Method::PATCH, &member_route, token, Some(body), Some(1))
                .await;
            assert_eq!(
                response.status,
                StatusCode::FORBIDDEN,
                "{label}: {}",
                response.raw
            );
            assert_eq!(code(&response.body), "forbidden", "{label}");
        }
    }
    let member_unchanged = c
        .store
        .get_org_integration(c.org_a, member_id)
        .expect("reads member");
    assert_eq!(member_unchanged.version, 1);
    assert_eq!(
        member_unchanged.owner_actor_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, member_open.id)
            .expect("member open unchanged"),
        member_open_before
    );
    assert_eq!(evolution_calls(&c), evo_member);
    assert_eq!(audit_count(&c, c.org_a), audits_member);

    let both_null = c
        .ask(
            Method::PATCH,
            &member_route,
            &manager,
            Some(json!({
                "agent_id": null,
                "owner_actor_id": null,
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(1),
        )
        .await;
    assert_eq!(both_null.status, StatusCode::OK, "{}", both_null.raw);
    assert_eq!(both_null.body["owner_kind"], "none");
    assert!(both_null.body["owner_actor_id"].is_null());
    assert!(both_null.body["agent_id"].is_null(), "{}", both_null.raw);
    assert_eq!(both_null.body["version"], 2);
    assert_eq!(
        both_null.body["configuration"]["department_id"],
        c.department_a.to_string()
    );
    let member_open_after = c
        .store
        .conversations()
        .get(c.org_a, member_open.id)
        .expect("member open after");
    assert_eq!(member_open_after.status, ConversationStatus::Transferred);
    assert_eq!(member_open_after.target_department, Some(c.department_a));
    assert_eq!(evolution_calls(&c), evo_member);

    let re_member = c
        .ask(
            Method::PATCH,
            &member_route,
            &manager,
            Some(json!({ "owner_actor_id": "user:alice" })),
            Some(2),
        )
        .await;
    assert_eq!(re_member.status, StatusCode::OK, "{}", re_member.raw);
    assert_eq!(re_member.body["owner_kind"], "member");
    assert_eq!(re_member.body["owner_actor_id"], "user:alice");
    assert_eq!(re_member.body["version"], 3);
    let released = c
        .ask(
            Method::PATCH,
            &member_route,
            &manager,
            Some(json!({
                "owner_actor_id": null,
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(3),
        )
        .await;
    assert_eq!(released.status, StatusCode::OK, "{}", released.raw);
    assert_eq!(released.body["owner_kind"], "none");
    assert!(released.body["owner_actor_id"].is_null());
    assert_eq!(released.body["version"], 4);
    assert_eq!(evolution_calls(&c), evo_member);
}

#[tokio::test]
async fn org_patch_mixed_target_and_instance_name_is_refused_on_a_derived_line() {
    let c = Scenario::new("mixed-derived").await;
    let manager = c.external_token(TENANT_A, "mgr_mixed_derived", &["manager"]);
    let integration = c
        .store
        .create_org_integration(
            c.org_a,
            IntegrationOwner::Agent(c.agent_a),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("derived integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    c.store
        .set_integration_connection_state(c.org_a, integration_id, "connected")
        .expect("sets connected");
    let route = c.org_integration(c.org_a, integration_id);
    let open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("derived-open".to_owned()),
                target_department: None,
            },
        )
        .expect("open conversation");
    let open_before = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open before");
    let evo_before = evolution_calls(&c);
    let audits_before = audit_count(&c, c.org_a);
    let events_before = c
        .store
        .org_events()
        .list_since(c.org_a, None, 1_000)
        .expect("reads events")
        .len();

    for body in [
        json!({
            "owner_actor_id": "user:bob",
            "config_json": { "evolution_instance_name": "fresh-unused" },
        }),
        json!({
            "owner_actor_id": "user:bob",
            "config_json": { "evolution_instance_name": null },
        }),
        json!({
            "agent_id": c.agent_a.to_string(),
            "config_json": { "evolution_instance_name": "fresh-unused" },
        }),
        json!({
            "owner_actor_id": null,
            "config_json": {
                "evolution_instance_name": "fresh-unused",
                "department_id": c.department_a.to_string(),
            },
        }),
        json!({
            "agent_id": null,
            "config_json": {
                "evolution_instance_name": "fresh-unused",
                "department_id": c.department_a.to_string(),
            },
        }),
    ] {
        let response = c
            .ask(Method::PATCH, &route, &manager, Some(body), Some(1))
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            response.raw
        );
        assert_eq!(code(&response.body), "validation_error");
        assert_eq!(response.body["details"]["field"], "evolution_instance_name");
    }
    let with_department = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "owner_actor_id": "user:bob",
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        with_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        with_department.raw
    );
    assert_eq!(with_department.body["details"]["field"], "department_id");
    let assistant_department = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "agent_id": c.agent_a.to_string(),
                "config_json": { "department_id": c.department_a.to_string() },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        assistant_department.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        assistant_department.raw
    );
    assert_eq!(
        assistant_department.body["details"]["field"],
        "department_id"
    );

    let live_change = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "config_json": { "evolution_instance_name": "fresh-unused" },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        live_change.status,
        StatusCode::CONFLICT,
        "{}",
        live_change.raw
    );
    assert_eq!(code(&live_change.body), "conflict");
    assert_eq!(
        live_change.body["details"]["field"],
        "evolution_instance_name"
    );

    let unchanged = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads integration");
    assert_eq!(unchanged.version, 1);
    assert_eq!(unchanged.configuration, json!({}));
    assert_eq!(unchanged.agent_id, c.agent_a);
    assert_eq!(unchanged.owner_actor_id, None);
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, open.id)
            .expect("open unchanged"),
        open_before
    );
    assert_eq!(evolution_calls(&c), evo_before);
    assert_eq!(audit_count(&c, c.org_a), audits_before);
    assert_eq!(
        c.store
            .org_events()
            .list_since(c.org_a, None, 1_000)
            .expect("reads events")
            .len(),
        events_before
    );

    c.store
        .set_integration_connection_state(c.org_a, integration_id, "disconnected")
        .expect("sets disconnected");
    let mixed_disconnected = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "owner_actor_id": "user:bob",
                "config_json": { "evolution_instance_name": "fresh-unused" },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        mixed_disconnected.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        mixed_disconnected.raw
    );
    assert_eq!(evolution_calls(&c), evo_before);
    let after_disconnect = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "config_json": { "evolution_instance_name": "fresh-after-disconnect" },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        after_disconnect.status,
        StatusCode::OK,
        "{}",
        after_disconnect.raw
    );
    assert_eq!(
        after_disconnect.body["configuration"]["evolution_instance_name"],
        "fresh-after-disconnect"
    );
    assert_eq!(after_disconnect.body["version"], 2);
    assert!(evolution_calls(&c).0 > evo_before.0);
}

#[tokio::test]
async fn org_patch_mixed_target_and_instance_name_is_refused_on_a_declared_line() {
    let c = Scenario::new_with_declared("mixed-declared", "declared-mixed-line").await;
    let manager = c.external_token(TENANT_A, "mgr_mixed_declared", &["manager"]);
    let (declared_org, integration_id, declared_name) = c.declared[0].clone();
    assert_eq!(declared_org, c.org_a);
    c.store
        .set_integration_connection_state(c.org_a, integration_id, "connected")
        .expect("sets connected");
    let route = c.org_integration(c.org_a, integration_id);
    let open = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("declared-open".to_owned()),
                target_department: None,
            },
        )
        .expect("open conversation");
    let open_before = c
        .store
        .conversations()
        .get(c.org_a, open.id)
        .expect("open before");
    let row_before = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("integration before");
    let evo_before = evolution_calls(&c);
    let audits_before = audit_count(&c, c.org_a);

    for body in [
        json!({
            "owner_actor_id": "user:bob",
            "config_json": { "evolution_instance_name": "declared-fresh" },
        }),
        json!({
            "owner_actor_id": "user:bob",
            "config_json": { "evolution_instance_name": declared_name },
        }),
        json!({
            "agent_id": null,
            "config_json": {
                "evolution_instance_name": "declared-fresh",
                "department_id": c.department_a.to_string(),
            },
        }),
    ] {
        let response = c
            .ask(Method::PATCH, &route, &manager, Some(body), Some(1))
            .await;
        assert_eq!(
            response.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            response.raw
        );
        assert_eq!(code(&response.body), "validation_error");
        assert_eq!(response.body["details"]["field"], "evolution_instance_name");
    }
    let live_change = c
        .ask(
            Method::PATCH,
            &route,
            &manager,
            Some(json!({
                "config_json": { "evolution_instance_name": "declared-fresh" },
            })),
            Some(1),
        )
        .await;
    assert_eq!(
        live_change.status,
        StatusCode::CONFLICT,
        "{}",
        live_change.raw
    );
    assert_eq!(code(&live_change.body), "conflict");
    assert_eq!(
        live_change.body["details"]["field"],
        "evolution_instance_name"
    );

    let unchanged = c
        .store
        .get_org_integration(c.org_a, integration_id)
        .expect("reads integration");
    assert_eq!(unchanged.version, row_before.version);
    assert_eq!(unchanged.configuration, row_before.configuration);
    assert_eq!(unchanged.owner_actor_id, None);
    assert_eq!(unchanged.agent_id, c.agent_a);
    assert_eq!(
        c.store
            .conversations()
            .get(c.org_a, open.id)
            .expect("open unchanged"),
        open_before
    );
    assert_eq!(evolution_calls(&c), evo_before);
    assert_eq!(audit_count(&c, c.org_a), audits_before);
}
