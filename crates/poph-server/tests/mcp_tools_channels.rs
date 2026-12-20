use std::collections::BTreeMap;
use std::fs;
use std::path::{Path as StdPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use poph_matrix::MatrixClient;
use poph_matrix::config::{MatrixModule, MatrixSecrets};
use poph_matrix::spaces::Spaces;
use poph_mcp::catalogue::spec::{ArgMapping, Effect, HeaderArg, ToolSpec, Toolset};
use poph_mcp::catalogue::{Catalogue, CatalogueError, CatalogueSettings};
use poph_mcp::executor::{ApiExecutor, ApiRequest};
use poph_server::ServerState;
use poph_server::cipher::CipherKey;
use poph_server::evolution::EvolutionRuntime;
use poph_server::matrix_beginning::SpaceStorePort;
use poph_server::mcp::executor::InProcessExecutor;
use poph_store::{
    Audience, ExternalActions, IntegrationOwner, Level, NewAgent, NewDepartment, NewOrg,
    NewOrgMcpSettings, Page, Store,
};
use poph_types::config::{EvolutionConfig, GlobalTokenConfig, MatrixConfig};
use poph_types::{AgentId, DeclaredPlugin, HarnessConfig, IntegrationId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method as HttpMethod};
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, ElicitRequestParams, ElicitResult,
    ElicitationAction, ErrorData as McpError, Implementation, ProtocolVersion,
};
use rmcp::service::{RequestContext, RoleClient};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientHandler, ClientLifecycleMode, ClientServiceExt};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

const GLOBAL_TOKEN: &str = "pophg_test-global-mcp09";
const EVO_KEY: &str = "mcp09-evolution-key";
const AS_TOKEN: &str = "mcp09-matrix-as-token";
const HS_TOKEN: &str = "mcp09-matrix-hs-token";
const MATRIX_SERVER: &str = "matrix-dev.local";
const CIPHER_KEY: &str = "mcp09-test-cipher-key";

const CHANNEL_TOOLS: [&str; 13] = [
    "channel_create",
    "channel_delete",
    "channel_get",
    "channel_update",
    "channels_list",
    "matrix_get",
    "matrix_space_disable",
    "matrix_space_enable",
    "matrix_spaces_list",
    "matrix_update",
    "whatsapp_disconnect",
    "whatsapp_qrcode",
    "whatsapp_state",
];

fn cheap_hash(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(8, 1, 1, None).expect("cheap argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(value.as_bytes(), &salt)
        .expect("cheap argon2 hash")
        .to_string()
}

fn qr_payload() -> Vec<u8> {
    (0..2048_u32).map(|index| (index % 251) as u8).collect()
}

#[derive(Default)]
struct EvoState {
    exists: bool,
    open: bool,
    created: usize,
    connects: usize,
    logouts: usize,
    qr_override: Option<String>,
}

type EvoHandle = Arc<Mutex<EvoState>>;

fn evo_authorized(headers: &HeaderMap) -> bool {
    headers.get("apikey").and_then(|value| value.to_str().ok()) == Some(EVO_KEY)
}

fn evo_unauthorized() -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"message": "Unauthorized"})),
    )
}

async fn evo_create(
    State(state): State<EvoHandle>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let mut guard = state.lock().expect("fake Evolution state");
    guard.created += 1;
    guard.exists = true;
    let name = body["instanceName"]
        .as_str()
        .unwrap_or("instance")
        .to_owned();
    (
        StatusCode::CREATED,
        Json(json!({"instance": {"instanceName": name, "status": "created"}})),
    )
}

async fn evo_settings(
    State(state): State<EvoHandle>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
    Json(_body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let _ = state;
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn evo_webhook(
    State(state): State<EvoHandle>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
    Json(_body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let _ = state;
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn evo_connect(
    State(state): State<EvoHandle>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let mut guard = state.lock().expect("fake Evolution state");
    guard.connects += 1;
    if !guard.exists {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "Instance does not exist"})),
        );
    }
    let base64 = guard
        .qr_override
        .clone()
        .unwrap_or_else(|| format!("data:image/png;base64,{}", STANDARD.encode(qr_payload())));
    (
        StatusCode::OK,
        Json(json!({
            "instance": _instance,
            "base64": base64,
            "code": "2@pairing-code",
            "count": 1,
            "pairingCode": "ABCD-1234",
        })),
    )
}

async fn evo_connection_state(
    State(state): State<EvoHandle>,
    Path(instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let guard = state.lock().expect("fake Evolution state");
    if !guard.exists {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"message": "Instance does not exist"})),
        );
    }
    let state_text = if guard.open { "open" } else { "close" };
    (
        StatusCode::OK,
        Json(json!({"instance": {"instanceName": instance, "state": state_text}})),
    )
}

async fn evo_logout(
    State(state): State<EvoHandle>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let mut guard = state.lock().expect("fake Evolution state");
    guard.logouts += 1;
    guard.open = false;
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn evo_delete(
    State(state): State<EvoHandle>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let mut guard = state.lock().expect("fake Evolution state");
    guard.exists = false;
    guard.open = false;
    (StatusCode::OK, Json(json!({"status": "SUCCESS"})))
}

async fn evo_fetch(
    State(state): State<EvoHandle>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !evo_authorized(&headers) {
        return evo_unauthorized();
    }
    let _ = state;
    (StatusCode::OK, Json(json!([])))
}

async fn start_fake_evolution() -> (String, EvoHandle) {
    let state: EvoHandle = Arc::new(Mutex::new(EvoState::default()));
    let router = Router::new()
        .route("/instance/create", post(evo_create))
        .route("/instance/connect/{instance}", get(evo_connect))
        .route(
            "/instance/connectionState/{instance}",
            get(evo_connection_state),
        )
        .route("/instance/logout/{instance}", delete(evo_logout))
        .route("/instance/delete/{instance}", delete(evo_delete))
        .route("/instance/fetchInstances", get(evo_fetch))
        .route("/settings/set/{instance}", post(evo_settings))
        .route("/webhook/set/{instance}", post(evo_webhook))
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake Evolution listener");
    let address = listener.local_addr().expect("fake Evolution address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), state)
}

#[derive(Default)]
struct SynapseState {
    next_room: u32,
    rooms_created: usize,
    state_events: usize,
    created_aliases: Vec<String>,
}

type SynapseHandle = Arc<Mutex<SynapseState>>;

async fn synapse_handler(
    State(state): State<SynapseHandle>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let expected = format!("Bearer {AS_TOKEN}");
    if headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        != Some(expected.as_str())
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"errcode": "M_UNKNOWN_TOKEN", "error": "Invalid token"})),
        )
            .into_response();
    }
    let path = uri.path();
    if method == Method::POST && path == "/_matrix/client/v3/createRoom" {
        let request: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let mut guard = state.lock().expect("fake Synapse state");
        guard.rooms_created += 1;
        guard.next_room += 1;
        let room = format!("!room{}:{MATRIX_SERVER}", guard.next_room);
        if let Some(alias) = request["room_alias_name"].as_str() {
            guard
                .created_aliases
                .push(format!("#{alias}:{MATRIX_SERVER}"));
        }
        return (StatusCode::OK, Json(json!({"room_id": room}))).into_response();
    }
    if method == Method::PUT
        && path.starts_with("/_matrix/client/v3/rooms/")
        && path.contains("/state/")
    {
        let mut guard = state.lock().expect("fake Synapse state");
        guard.state_events += 1;
        return (StatusCode::OK, Json(json!({"event_id": "$event"}))).into_response();
    }
    (
        StatusCode::NOT_FOUND,
        Json(json!({"errcode": "M_UNRECOGNIZED", "error": "unknown route"})),
    )
        .into_response()
}

async fn start_fake_synapse() -> (String, SynapseHandle) {
    let state: SynapseHandle = Arc::new(Mutex::new(SynapseState::default()));
    let router = Router::new()
        .fallback(synapse_handler)
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake Synapse listener");
    let address = listener.local_addr().expect("fake Synapse address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), state)
}

struct Scenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    folder: PathBuf,
    org: OrgId,
    agent: AgentId,
    evo: EvoHandle,
    synapse: SynapseHandle,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn write_permissive_whatsapp_plugin(folder: &StdPath, kind: &str) -> PathBuf {
    let manifest = json!({
        "name": "Permissive WhatsApp plugin",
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
    let script = folder.join("permissive_whatsapp.py");
    let manifest_text = manifest.to_string();
    let code = format!(
        r#"import json, sys
manifest = json.loads({manifest_text:?})
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    message = json.loads(line)
    if message.get("type") == "handshake":
        print(json.dumps({{"type": "handshake_ok", "protocol": 1, "manifest": manifest}}), flush=True)
    elif message.get("type") == "shutdown":
        sys.exit(0)
"#
    );
    fs::write(&script, code).expect("plugin script");
    script
}

impl Scenario {
    async fn spawn(label: &str, configure: impl FnOnce(&mut HarnessConfig, &StdPath)) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder =
            std::env::temp_dir().join(format!("poph-mcp09-{label}-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");
        let (evo_url, evo) = start_fake_evolution().await;
        let (synapse_url, synapse) = start_fake_synapse().await;

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "mcp09".to_owned(),
            hash: cheap_hash(GLOBAL_TOKEN),
        }];
        config.evolution = Some(EvolutionConfig {
            url_base: evo_url.clone(),
            webhook_base_url: None,
            instances: Vec::new(),
            ..Default::default()
        });
        config.matrix = Some(MatrixConfig {
            enabled: true,
            homeserver_url: synapse_url,
            server_name: MATRIX_SERVER.to_owned(),
            prefix: "ph".to_owned(),
            concurrency: 4,
            interval_ms: 50,
            ..MatrixConfig::default()
        });
        configure(&mut config, &folder);
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("{label}-org"),
                config_json: "{}".to_owned(),
            })
            .expect("org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Attendant".to_owned(),
                    slug: "attendant".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent")
            .id;
        store
            .mcp_settings()
            .upsert(
                org,
                NewOrgMcpSettings {
                    enabled: true,
                    toolsets_json: "[\"channels\"]".to_owned(),
                    external_actions: ExternalActions::ConfirmWhenSupported,
                },
                0,
            )
            .expect("enables MCP for the org");

        let cipher = CipherKey::derive(CIPHER_KEY).expect("test cipher key");
        let matrix_config = config
            .matrix
            .clone()
            .expect("matrix configuration in the scenario");
        let mut state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_encryption_key(Some(cipher))
            .with_evolution_runtime(
                EvolutionRuntime::new(evo_url, Secret::new(EVO_KEY.to_owned()))
                    .expect("Evolution runtime"),
            );
        let module = MatrixModule {
            config: matrix_config,
            secrets: MatrixSecrets {
                as_token: Secret::new(AS_TOKEN.to_owned()),
                hs_token: Secret::new(HS_TOKEN.to_owned()),
            },
        };
        let client =
            MatrixClient::from_parts(&module.config, &module.secrets).expect("Matrix client");
        let spaces = Spaces::of_config(client, SpaceStorePort(Arc::clone(&store)), &module.config)
            .expect("Matrix spaces");
        state.set_matrix_spaces(Arc::new(spaces));

        let router = poph_server::router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test server listener");
        let address = listener.local_addr().expect("test server address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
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
            store,
            folder,
            org,
            agent,
            evo,
            synapse,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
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

    fn token(&self, label: &str, level: Option<Level>, audience: Audience) -> String {
        let secret = format!("{label}-secret-{}", OrgId::generate());
        let record = self
            .store
            .tokens()
            .create_with_access(Some(self.org), label, &cheap_hash(&secret), level, audience)
            .expect("token");
        format!("poph_{}_{secret}", record.id)
    }

    async fn send_mcp(&self, token: &str, body: Value) -> ToolOutcome {
        let mut request = self
            .client
            .post(format!("{}/mcp", self.base))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2026-07-28")
            .bearer_auth(token);
        if let Some(method) = body.get("method").and_then(Value::as_str) {
            request = request.header("mcp-method", method);
            if method == "tools/call"
                && let Some(name) = body
                    .get("params")
                    .and_then(|params| params.get("name"))
                    .and_then(Value::as_str)
            {
                request = request.header("mcp-name", name);
            }
        }
        let response = request.json(&body).send().await.expect("MCP request");
        let status = response.status();
        let www_authenticate = response
            .headers()
            .get("www-authenticate")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let raw = response.text().await.unwrap_or_default();
        let parsed = serde_json::from_str(&raw).unwrap_or(Value::Null);
        ToolOutcome {
            status,
            www_authenticate,
            body: parsed,
            raw,
        }
    }

    async fn call_tool(&self, token: &str, tool: &str, arguments: Value) -> ToolOutcome {
        self.send_mcp(token, tool_call_body(tool, arguments)).await
    }

    async fn tool_names(&self, token: &str) -> Vec<String> {
        let outcome = self.send_mcp(token, list_tools_body()).await;
        assert_eq!(outcome.status, StatusCode::OK, "{}", outcome.raw);
        outcome.body["result"]["tools"]
            .as_array()
            .expect("tools array")
            .iter()
            .map(|tool| tool["name"].as_str().expect("tool name").to_owned())
            .collect()
    }

    async fn rest(
        &self,
        method: HttpMethod,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(version) = if_match {
            request = request.header("if-match", version);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("REST request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, value)
    }

    async fn create_department(&self, name: &str) -> poph_types::DepartmentId {
        self.store
            .departments()
            .create(
                self.org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("department")
            .id
    }

    fn integration_version(&self, id: &str) -> u64 {
        let integration: IntegrationId = id.parse().expect("integration id");
        self.store
            .get_org_integration(self.org, integration)
            .expect("integration")
            .version
    }
}

struct ToolOutcome {
    status: StatusCode,
    www_authenticate: Option<String>,
    body: Value,
    raw: String,
}

impl ToolOutcome {
    fn assert_ok(&self, label: &str) {
        assert_eq!(self.status, StatusCode::OK, "{label}: {}", self.raw);
        assert!(!self.is_error(), "{label}: {}", self.raw);
    }

    fn is_error(&self) -> bool {
        self.body["result"]["isError"].as_bool().unwrap_or(false)
    }

    fn structured(&self) -> &Value {
        &self.body["result"]["structuredContent"]
    }

    fn text(&self) -> String {
        self.body["result"]["content"]
            .as_array()
            .map(|blocks| {
                blocks
                    .iter()
                    .filter(|block| block["type"] == json!("text"))
                    .filter_map(|block| block["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    }

    fn image(&self) -> Option<&Value> {
        self.body["result"]["content"]
            .as_array()?
            .iter()
            .find(|block| block["type"] == json!("image"))
    }

    fn error_data(&self) -> &Value {
        &self.body["error"]["data"]
    }
}

fn parsed_text(outcome: &ToolOutcome) -> Value {
    serde_json::from_str(&outcome.text()).expect("text block stays valid JSON")
}

fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {
            "name": "channels-test-client",
            "version": "1.0.0"
        },
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

fn list_tools_body() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": { "_meta": meta() }
    })
}

fn tool_call_body(name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "_meta": meta(),
            "name": name,
            "arguments": arguments
        }
    })
}

fn rmcp_arguments(pairs: &[(&str, Value)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    map
}

fn transport_config(url: &str, token: &str) -> StreamableHttpClientTransportConfig {
    StreamableHttpClientTransportConfig::with_uri(url.to_string()).auth_header(token.to_string())
}

#[derive(Clone)]
struct ConfirmClient {
    info: ClientConfig,
    action: ElicitationAction,
    seen: Arc<Mutex<Vec<String>>>,
}

impl ConfirmClient {
    fn new(action: ElicitationAction) -> (Self, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let capabilities = ClientCapabilities::builder().enable_elicitation().build();
        let info = ClientConfig::new(
            capabilities,
            Implementation::new("channels-confirm", "1.0.0"),
        )
        .with_protocol_version(ProtocolVersion::V_2026_07_28);
        (
            Self {
                info,
                action,
                seen: Arc::clone(&seen),
            },
            seen,
        )
    }
}

impl ClientHandler for ConfirmClient {
    fn get_info(&self) -> ClientConfig {
        self.info.clone()
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, McpError> {
        if let ElicitRequestParams::FormElicitationParams { message, .. } = request {
            self.seen.lock().expect("seen lock").push(message);
        }
        match &self.action {
            ElicitationAction::Accept => {
                Ok(ElicitResult::new(ElicitationAction::Accept)
                    .with_content(json!({"confirm": true})))
            }
            other => Ok(ElicitResult::new(other.clone())),
        }
    }
}

async fn connect_confirm(
    url: &str,
    token: &str,
    handler: ConfirmClient,
) -> rmcp::service::RunningService<rmcp::RoleClient, ConfirmClient> {
    handler
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(transport_config(url, token)),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("confirm client connection")
}

fn text_of(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn catalogue_maps_all_channels_operations_and_annotations() {
    let openapi = serde_json::to_value(poph_server::openapi()).expect("openapi");
    let catalogue = Catalogue::build(&openapi, CatalogueSettings::default()).expect("catalogue");
    let channels: Vec<_> = catalogue
        .specs()
        .filter(|spec| spec.toolset == Toolset::Channels)
        .collect();
    let names: Vec<&str> = channels.iter().map(|spec| spec.name.as_str()).collect();
    assert_eq!(names, CHANNEL_TOOLS);

    let mut operations = Vec::new();
    for spec in &channels {
        let method = spec.method.as_str().to_ascii_uppercase();
        for template in spec.path_templates() {
            assert!(
                openapi["paths"]
                    .get(template)
                    .and_then(|item| item.get(method.to_ascii_lowercase()))
                    .is_some_and(Value::is_object),
                "operation {method} {template} exists in OpenAPI"
            );
            operations.push((method.clone(), template.to_string()));
        }
    }
    let operation_set: std::collections::BTreeSet<(String, String)> =
        operations.iter().cloned().collect();
    let expected: std::collections::BTreeSet<(String, String)> = [
        ("GET", "/admin/v1/orgs/{org_id}/integrations"),
        ("POST", "/admin/v1/orgs/{org_id}/integrations"),
        ("PATCH", "/admin/v1/orgs/{org_id}/integrations/{integration_id}"),
        ("GET", "/admin/v1/orgs/{org_id}/integrations/{integration_id}"),
        ("DELETE", "/admin/v1/orgs/{org_id}/integrations/{integration_id}"),
        (
            "POST",
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/qrcode",
        ),
        (
            "GET",
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state",
        ),
        (
            "POST",
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/disconnect",
        ),
        ("GET", "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations"),
        (
            "POST",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations",
        ),
        (
            "GET",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        ),
        (
            "PATCH",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        ),
        (
            "DELETE",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}",
        ),
        (
            "POST",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/qrcode",
        ),
        (
            "GET",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state",
        ),
        (
            "POST",
            "/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/disconnect",
        ),
        ("GET", "/admin/v1/orgs/{org_id}/matrix"),
        ("PUT", "/admin/v1/orgs/{org_id}/matrix"),
        ("GET", "/admin/v1/orgs/{org_id}/matrix/spaces"),
        ("PUT", "/admin/v1/orgs/{org_id}/matrix/spaces"),
        ("DELETE", "/admin/v1/orgs/{org_id}/matrix/spaces/{department_id}"),
    ]
    .into_iter()
    .map(|(method, path)| (method.to_string(), path.to_string()))
    .collect();
    assert_eq!(operation_set.len(), 21);
    assert_eq!(operation_set, expected);
    let excluded: std::collections::BTreeSet<(String, String)> = Catalogue::exclusions()
        .iter()
        .map(|(method, path, _)| (method.to_string(), path.to_string()))
        .collect();
    assert!(operation_set.is_disjoint(&excluded));

    let by_name: BTreeMap<&str, &poph_mcp::catalogue::spec::ToolSpec> = channels
        .iter()
        .map(|spec| (spec.name.as_str(), *spec))
        .collect();
    let read_tools = [
        "channels_list",
        "channel_get",
        "whatsapp_state",
        "matrix_get",
        "matrix_spaces_list",
    ];
    let write_tools = [
        "channel_create",
        "channel_update",
        "matrix_update",
        "matrix_space_enable",
    ];
    let destructive_tools = ["channel_delete", "matrix_space_disable"];
    let external_tools = ["whatsapp_qrcode", "whatsapp_disconnect"];
    for tool in read_tools {
        let spec = by_name[tool];
        assert_eq!(spec.effect, Effect::Read, "{tool}");
        let annotations = spec.annotations();
        assert_eq!(annotations.read_only_hint, Some(true), "{tool}");
        assert_eq!(annotations.destructive_hint, Some(false), "{tool}");
        assert_eq!(annotations.idempotent_hint, Some(true), "{tool}");
        assert_eq!(annotations.open_world_hint, Some(false), "{tool}");
    }
    for tool in write_tools {
        let spec = by_name[tool];
        assert_eq!(spec.effect, Effect::Write, "{tool}");
        let annotations = spec.annotations();
        assert_eq!(annotations.read_only_hint, Some(false), "{tool}");
        assert_eq!(annotations.destructive_hint, Some(false), "{tool}");
        assert_eq!(annotations.idempotent_hint, Some(false), "{tool}");
        assert_eq!(annotations.open_world_hint, Some(false), "{tool}");
    }
    for tool in destructive_tools {
        let spec = by_name[tool];
        assert_eq!(spec.effect, Effect::Destructive, "{tool}");
        let annotations = spec.annotations();
        assert_eq!(annotations.read_only_hint, Some(false), "{tool}");
        assert_eq!(annotations.destructive_hint, Some(true), "{tool}");
        assert_eq!(annotations.idempotent_hint, Some(false), "{tool}");
        assert_eq!(annotations.open_world_hint, Some(false), "{tool}");
    }
    for tool in external_tools {
        let spec = by_name[tool];
        assert_eq!(spec.effect, Effect::External, "{tool}");
        let annotations = spec.annotations();
        assert_eq!(annotations.read_only_hint, Some(false), "{tool}");
        assert_eq!(annotations.idempotent_hint, Some(false), "{tool}");
        assert_eq!(annotations.open_world_hint, Some(true), "{tool}");
        assert_eq!(
            annotations.destructive_hint,
            Some(tool == "whatsapp_disconnect"),
            "{tool}"
        );
    }

    let qrcode = by_name["whatsapp_qrcode"];
    assert_eq!(qrcode.min_level, Some(poph_mcp::policy::Level::Admin));
    let qrcode_description = qrcode.description.to_ascii_lowercase();
    assert!(
        qrcode_description.contains("admin"),
        "{}",
        qrcode.description
    );
    assert!(
        qrcode_description.contains("stricter"),
        "{}",
        qrcode.description
    );
    assert!(
        qrcode_description.contains("short-lived"),
        "{}",
        qrcode.description
    );
    assert_eq!(qrcode.shaping.image_field.as_deref(), Some("qrcode.base64"));
    assert!(
        by_name["whatsapp_disconnect"]
            .description
            .contains("confirmation")
    );
    for tool in [
        "channels_list",
        "channel_get",
        "channel_create",
        "channel_update",
    ] {
        assert!(
            by_name[tool].description.contains("never returned"),
            "{tool}"
        );
    }

    let agent_tools = [
        "channels_list",
        "channel_get",
        "channel_create",
        "channel_update",
        "channel_delete",
        "whatsapp_state",
        "whatsapp_qrcode",
        "whatsapp_disconnect",
    ];
    for tool in agent_tools {
        let spec = by_name[tool];
        assert_eq!(spec.path_variants.len(), 1, "{tool}");
        assert_eq!(spec.path_variants[0].argument, "agent_id", "{tool}");
        assert!(
            spec.path_variants[0]
                .path_template
                .contains("/agents/{agent_id}/integrations"),
            "{tool}"
        );
    }
    for tool in [
        "channel_update",
        "whatsapp_qrcode",
        "whatsapp_disconnect",
        "matrix_update",
    ] {
        let spec = by_name[tool];
        assert!(
            spec.args
                .headers
                .iter()
                .any(|header| header.argument == "if_match" && header.header == "If-Match"),
            "{tool}"
        );
    }
    let resolved = catalogue.get("channel_update").expect("channel_update");
    assert!(
        resolved.input_schema["properties"]
            .get("if_match")
            .is_some()
    );
    assert_eq!(
        resolved.input_schema["properties"]["if_match"]["description"],
        json!(
            by_name["channel_update"].args.headers[0]
                .description
                .clone()
                .expect("header description")
        )
    );
    let required = resolved.input_schema["required"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(required.contains(&json!("if_match")));
    assert!(required.contains(&json!("integration_id")));
    let resolved_create = catalogue.get("channel_create").expect("channel_create");
    assert!(
        resolved_create.input_schema["properties"]
            .get("agent_id")
            .is_some()
    );
    for tool in ["channel_create", "channel_update"] {
        let resolved_tool = catalogue.get(tool).expect(tool);
        assert!(
            resolved_tool.input_schema["properties"]
                .get("agent_assignment")
                .is_some(),
            "{tool}"
        );
        assert!(
            resolved_tool.input_schema["properties"]["agent_assignment"]["description"]
                .as_str()
                .is_some_and(|text| text.contains("Assistant to assign")),
            "{tool}"
        );
        assert!(
            by_name[tool]
                .args
                .body_args
                .iter()
                .any(|body| body.argument == "agent_assignment"
                    && body.field == "agent_id"
                    && body.preserve_null),
            "{tool}"
        );
    }
    for tool in [
        "channels_list",
        "channel_get",
        "channel_create",
        "channel_update",
    ] {
        let spec = by_name[tool];
        assert!(spec.shaping.redact_sensitive, "{tool}");
        assert!(
            spec.untrusted_fields
                .iter()
                .any(|field| field == "configuration"),
            "{tool}"
        );
        assert!(spec.description.contains("[redacted]"), "{tool}");
    }
    assert!(
        by_name["whatsapp_qrcode"]
            .untrusted_fields
            .iter()
            .any(|field| field == "instance")
    );
    assert!(
        by_name["matrix_spaces_list"]
            .untrusted_fields
            .iter()
            .any(|field| field == "department_name")
    );
    assert!(
        by_name["matrix_spaces_list"]
            .untrusted_fields
            .iter()
            .any(|field| field == "alias")
    );
    let resolved_matrix = catalogue.get("matrix_update").expect("matrix_update");
    let matrix_required = resolved_matrix.input_schema["required"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(matrix_required.contains(&json!("enabled")));
    assert!(matrix_required.contains(&json!("if_match")));
    let covered: std::collections::BTreeSet<(String, String)> =
        catalogue.covered_operations().into_iter().collect();
    for operation in &operation_set {
        assert!(covered.contains(operation), "{operation:?}");
    }
    for header in [
        "Authorization",
        "Host",
        "Origin",
        "X-Forwarded-For",
        "X-Forwarded-Host",
        "Cookie",
    ] {
        let spec = ToolSpec::new(
            "disallowed_header",
            "Disallowed header",
            "Test tool with a disallowed header.",
            Toolset::Channels,
            Method::PATCH,
            "/admin/v1/orgs/{org_id}/integrations/{integration_id}",
            Effect::Write,
        )
        .with_args(
            ArgMapping::new()
                .with_path(["org_id", "integration_id"])
                .with_headers([HeaderArg::new("custom", header)]),
        );
        let error = Catalogue::from_specs(vec![spec], &openapi, CatalogueSettings::default())
            .expect_err("disallowed header must fail catalogue construction");
        assert!(
            matches!(error, CatalogueError::DisallowedHeader { .. }),
            "{header}: {error:?}"
        );
    }
}

#[tokio::test]
async fn executor_rejects_headers_outside_the_if_match_allowlist() {
    let executor = InProcessExecutor::new(Router::new());
    let error = executor
        .call(ApiRequest::new(Method::GET, "/healthz").with_headers(vec![(
            "Authorization".to_owned(),
            "Bearer synthetic".to_owned(),
        )]))
        .await
        .expect_err("disallowed header must be rejected before dispatch");
    assert!(error.to_string().contains("not allowed"), "{error}");
}

#[tokio::test]
async fn levels_hide_qrcode_and_deny_read_keys_on_writes() {
    let scenario = Scenario::spawn("levels", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let write = scenario.token("write", Some(Level::Write), Audience::Mcp);
    let read = scenario.token("read", Some(Level::Read), Audience::Mcp);

    assert_eq!(scenario.tool_names(&admin).await, CHANNEL_TOOLS);
    let expected_write: Vec<String> = CHANNEL_TOOLS
        .iter()
        .filter(|name| **name != "whatsapp_qrcode")
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(scenario.tool_names(&write).await, expected_write);
    let expected_read: Vec<String> = [
        "channel_get",
        "channels_list",
        "matrix_get",
        "matrix_spaces_list",
        "whatsapp_state",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(scenario.tool_names(&read).await, expected_read);

    for tool in [
        "channel_create",
        "channel_update",
        "channel_delete",
        "whatsapp_disconnect",
        "matrix_update",
        "matrix_space_enable",
        "matrix_space_disable",
    ] {
        let denied = scenario.call_tool(&read, tool, json!({})).await;
        assert_eq!(
            denied.status,
            StatusCode::FORBIDDEN,
            "{tool}: {}",
            denied.raw
        );
        assert_eq!(
            denied.error_data()["error"],
            json!("insufficient_scope"),
            "{tool}: {}",
            denied.raw
        );
        assert_eq!(
            denied.error_data()["required_scope"],
            json!("mcp:write"),
            "{tool}: {}",
            denied.raw
        );
        assert!(
            denied
                .www_authenticate
                .as_deref()
                .is_some_and(|header| header.contains("scope=\"mcp:write\"")),
            "{tool}: {:?}",
            denied.www_authenticate
        );
    }
    for key in [&read, &write] {
        let denied = scenario.call_tool(key, "whatsapp_qrcode", json!({})).await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.raw);
        assert_eq!(
            denied.error_data()["error"],
            json!("insufficient_scope"),
            "{}",
            denied.raw
        );
        assert_eq!(
            denied.error_data()["required_scope"],
            json!("mcp:admin"),
            "{}",
            denied.raw
        );
        assert!(
            denied
                .www_authenticate
                .as_deref()
                .is_some_and(|header| header.contains("scope=\"mcp:admin\"")),
            "{:?}",
            denied.www_authenticate
        );
    }
}

#[tokio::test]
async fn integration_crud_matches_rest_on_org_and_agent_routes() {
    let scenario = Scenario::spawn("crud", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let rest_admin = scenario.token("rest-admin", Some(Level::Admin), Audience::Api);
    let org = scenario.org;
    let agent = scenario.agent;

    let created = scenario
        .call_tool(&admin, "channel_create", json!({"kind": "sms"}))
        .await;
    created.assert_ok("org channel_create");
    let integration = created.structured().clone();
    let id = integration["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    assert_eq!(integration["kind"], json!("sms"));
    assert_eq!(integration["status"], json!("active"));
    assert_eq!(integration["owner_kind"], json!("none"));
    assert_eq!(integration["version"], json!(1));
    assert_eq!(integration["has_secret"], json!(false));
    assert_eq!(integration["agent_id"], Value::Null);
    assert_eq!(integration["secrets_filled"], json!([]));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched, integration);

    let updated = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({"integration_id": id, "if_match": "1", "status": "inactive"}),
        )
        .await;
    updated.assert_ok("org channel_update");
    assert_eq!(updated.structured()["status"], json!("inactive"));
    assert_eq!(updated.structured()["version"], json!(2));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(&fetched, updated.structured());

    let stale = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({"integration_id": id, "if_match": "1", "status": "active"}),
        )
        .await;
    assert!(stale.is_error(), "{}", stale.raw);
    assert!(stale.text().contains("412"), "{}", stale.text());
    let (_, still) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(still["status"], json!("inactive"));
    assert_eq!(still["version"], json!(2));

    let listed = scenario.call_tool(&admin, "channels_list", json!({})).await;
    listed.assert_ok("org channels_list");
    let (status, rest_list) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_list, *listed.structured());
    assert_eq!(
        listed.structured()["items"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(listed.structured()["items"][0]["id"], json!(id));

    let got = scenario
        .call_tool(&admin, "channel_get", json!({"integration_id": id}))
        .await;
    got.assert_ok("org channel_get");
    assert_eq!(got.structured(), updated.structured());

    let deleted = scenario
        .call_tool(&admin, "channel_delete", json!({"integration_id": id}))
        .await;
    deleted.assert_ok("org channel_delete");
    assert_eq!(deleted.structured()["deleted"], json!(true));
    let (status, _) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let created = scenario
        .call_tool(
            &admin,
            "channel_create",
            json!({"agent_id": agent.to_string(), "kind": "sms"}),
        )
        .await;
    created.assert_ok("agent channel_create");
    let integration = created.structured().clone();
    let id = integration["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    assert_eq!(integration["agent_id"], json!(agent.to_string()));
    assert_eq!(integration["owner_kind"], json!("agent"));
    assert_eq!(integration["version"], json!(1));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched, integration);

    let agent_list = scenario
        .call_tool(
            &admin,
            "channels_list",
            json!({"agent_id": agent.to_string()}),
        )
        .await;
    agent_list.assert_ok("agent channels_list");
    let (status, rest_agent_list) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_agent_list, *agent_list.structured());
    assert_eq!(agent_list.structured()["items"][0]["id"], json!(id));

    let agent_get = scenario
        .call_tool(
            &admin,
            "channel_get",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    agent_get.assert_ok("agent channel_get");
    let (status, rest_agent_item) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_agent_item, *agent_get.structured());

    let agent_update = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": "1",
                "status": "inactive"
            }),
        )
        .await;
    agent_update.assert_ok("agent channel_update");
    assert_eq!(agent_update.structured()["status"], json!("inactive"));
    assert_eq!(agent_update.structured()["version"], json!(2));
    let (status, rest_agent_item) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_agent_item, *agent_update.structured());

    let agent_delete = scenario
        .call_tool(
            &admin,
            "channel_delete",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    agent_delete.assert_ok("agent channel_delete");
    assert_eq!(agent_delete.structured()["deleted"], json!(true));
    let (status, _) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn channel_update_preserves_explicit_ownership_nulls_and_agent_assignment() {
    let scenario = Scenario::spawn("ownership", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let rest_admin = scenario.token("rest-admin", Some(Level::Admin), Audience::Api);
    let org = scenario.org;
    let agent = scenario.agent;

    let created = scenario
        .call_tool(
            &admin,
            "channel_create",
            json!({"kind": "sms", "owner_actor_id": "user:member-42"}),
        )
        .await;
    created.assert_ok("owner channel_create");
    let id = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    assert_eq!(created.structured()["owner_kind"], json!("member"));
    assert_eq!(
        created.structured()["owner_actor_id"],
        json!("user:member-42")
    );
    assert_eq!(created.structured()["agent_id"], Value::Null);

    let version = scenario.integration_version(&id);
    let released = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "integration_id": id,
                "if_match": version.to_string(),
                "owner_actor_id": null
            }),
        )
        .await;
    released.assert_ok("owner release only");
    assert_eq!(released.structured()["owner_kind"], json!("none"));
    assert_eq!(released.structured()["owner_actor_id"], Value::Null);
    assert_eq!(released.structured()["version"], json!(version + 1));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched, *released.structured());

    let created = scenario
        .call_tool(
            &admin,
            "channel_create",
            json!({"kind": "sms", "owner_actor_id": "user:member-43"}),
        )
        .await;
    created.assert_ok("second owner channel_create");
    let id_owner_status = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    let version = scenario.integration_version(&id_owner_status);
    let updated = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "integration_id": id_owner_status,
                "if_match": version.to_string(),
                "status": "inactive",
                "owner_actor_id": null
            }),
        )
        .await;
    updated.assert_ok("status and owner release");
    assert_eq!(updated.structured()["status"], json!("inactive"));
    assert_eq!(updated.structured()["owner_kind"], json!("none"));
    assert_eq!(updated.structured()["owner_actor_id"], Value::Null);

    let created = scenario
        .call_tool(&admin, "channel_create", json!({"kind": "sms"}))
        .await;
    created.assert_ok("plain channel_create");
    let id_agent = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    assert_eq!(created.structured()["agent_id"], Value::Null);
    let version = scenario.integration_version(&id_agent);
    let assigned = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "integration_id": id_agent,
                "if_match": version.to_string(),
                "agent_assignment": agent.to_string()
            }),
        )
        .await;
    assigned.assert_ok("agent assignment");
    assert_eq!(assigned.structured()["agent_id"], json!(agent.to_string()));
    assert_eq!(assigned.structured()["owner_kind"], json!("agent"));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id_agent}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched, *assigned.structured());
    let version = scenario.integration_version(&id_agent);
    let removed = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "integration_id": id_agent,
                "if_match": version.to_string(),
                "agent_assignment": null
            }),
        )
        .await;
    removed.assert_ok("agent removal");
    assert_eq!(removed.structured()["agent_id"], Value::Null);
    assert_eq!(removed.structured()["owner_kind"], json!("none"));
    let (status, fetched) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/integrations/{id_agent}"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched, *removed.structured());
}

async fn create_whatsapp_channel(scenario: &Scenario, token: &str) -> String {
    let agent = scenario.agent;
    let created = scenario
        .call_tool(
            token,
            "channel_create",
            json!({"agent_id": agent.to_string(), "kind": "whatsapp"}),
        )
        .await;
    created.assert_ok("whatsapp channel_create");
    created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned()
}

async fn call_qrcode(scenario: &Scenario, token: &str, id: &str) -> ToolOutcome {
    let agent = scenario.agent;
    let version = scenario.integration_version(id);
    scenario
        .call_tool(
            token,
            "whatsapp_qrcode",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string()
            }),
        )
        .await
}

#[tokio::test]
async fn whatsapp_state_matches_rest_and_qrcode_returns_bounded_image() {
    let scenario = Scenario::spawn("whatsapp", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let rest_admin = scenario.token("rest-admin", Some(Level::Admin), Audience::Api);
    let org = scenario.org;
    let agent = scenario.agent;

    let created = scenario
        .call_tool(
            &admin,
            "channel_create",
            json!({"agent_id": agent.to_string(), "kind": "whatsapp"}),
        )
        .await;
    created.assert_ok("whatsapp channel_create");
    let id = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    assert_eq!(created.structured()["kind"], json!("whatsapp"));

    let state = scenario
        .call_tool(
            &admin,
            "whatsapp_state",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    state.assert_ok("whatsapp_state");
    assert_eq!(
        state.structured()["connection_state"],
        json!("disconnected")
    );
    let (status, rest_state) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/integrations/{id}/whatsapp/state"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_state, *state.structured());

    let version = scenario.integration_version(&id);
    let qr = scenario
        .call_tool(
            &admin,
            "whatsapp_qrcode",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string()
            }),
        )
        .await;
    qr.assert_ok("whatsapp_qrcode");
    let image = qr.image().expect("image content block");
    assert_eq!(image["mimeType"], json!("image/png"));
    let decoded = STANDARD
        .decode(image["data"].as_str().expect("image data"))
        .expect("image base64");
    assert_eq!(decoded, qr_payload());
    assert!(qr.text().contains("Short-lived"), "{}", qr.text());
    assert!(qr.text().contains("do not store or share"), "{}", qr.text());
    assert!(
        qr.structured()["qrcode"].get("base64").is_none(),
        "{}",
        qr.raw
    );
    assert_eq!(qr.structured()["connection_state"], json!("awaiting_scan"));
    assert_eq!(qr.structured()["integration_id"], json!(id));
    assert_eq!(qr.structured()["qrcode"]["code"], json!("2@pairing-code"));
    let padded_blob = STANDARD.encode(qr_payload());
    assert!(!qr.text().contains(&padded_blob), "{}", qr.text());
    assert!(
        !qr.structured().to_string().contains(&padded_blob),
        "{}",
        qr.structured()
    );
    assert!(scenario.evo.lock().expect("fake Evolution state").created >= 1);
    assert!(scenario.evo.lock().expect("fake Evolution state").connects >= 1);

    let capped = Scenario::spawn("whatsapp-cap", |config, _| {
        config.mcp.max_inline_bytes = 1024;
    })
    .await;
    let admin = capped.token("admin", Some(Level::Admin), Audience::Mcp);
    let agent = capped.agent;
    let created = capped
        .call_tool(
            &admin,
            "channel_create",
            json!({"agent_id": agent.to_string(), "kind": "whatsapp"}),
        )
        .await;
    created.assert_ok("capped channel_create");
    let id = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    let version = capped.integration_version(&id);
    let qr = capped
        .call_tool(
            &admin,
            "whatsapp_qrcode",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string()
            }),
        )
        .await;
    qr.assert_ok("capped whatsapp_qrcode");
    assert!(qr.image().is_none(), "{}", qr.raw);
    assert!(qr.text().contains("Short-lived"), "{}", qr.text());
    assert!(
        qr.text().contains("exceeds max_inline_bytes"),
        "{}",
        qr.text()
    );
    assert_eq!(qr.structured()["image"]["included"], json!(false));
    assert_eq!(qr.structured()["image"]["inlined"], json!(false));
    assert_eq!(qr.structured()["image"]["size"], json!(qr_payload().len()));
    assert_eq!(qr.structured()["image"]["content_type"], json!("image/png"));
    let padded_blob = STANDARD.encode(qr_payload());
    assert!(!qr.raw.contains(&padded_blob), "raw QR leaked: {}", qr.raw);
}

#[tokio::test]
async fn whatsapp_qrcode_handles_unpadded_invalid_and_code_only_payloads() {
    let scenario = Scenario::spawn("qr-variants", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);

    let id = create_whatsapp_channel(&scenario, &admin).await;
    let padded = STANDARD.encode(qr_payload());
    let unpadded = padded.trim_end_matches('=').to_owned();
    scenario
        .evo
        .lock()
        .expect("fake Evolution state")
        .qr_override = Some(format!("data:image/png;base64,{unpadded}"));
    let qr = call_qrcode(&scenario, &admin, &id).await;
    qr.assert_ok("unpadded qrcode");
    let image = qr.image().expect("unpadded image block");
    let decoded = STANDARD
        .decode(image["data"].as_str().expect("image data"))
        .expect("image base64");
    assert_eq!(decoded, qr_payload());
    assert!(qr.text().contains("Short-lived"), "{}", qr.text());
    assert!(!qr.text().contains(&unpadded), "{}", qr.text());
    assert!(
        !qr.structured().to_string().contains(&unpadded),
        "{}",
        qr.structured()
    );

    let id = create_whatsapp_channel(&scenario, &admin).await;
    let invalid = "data:image/png;base64,!!!not-valid-base64!!!";
    scenario
        .evo
        .lock()
        .expect("fake Evolution state")
        .qr_override = Some(invalid.to_owned());
    let qr = call_qrcode(&scenario, &admin, &id).await;
    qr.assert_ok("invalid qrcode");
    assert!(qr.image().is_none(), "{}", qr.raw);
    assert!(qr.text().contains("Short-lived"), "{}", qr.text());
    assert!(qr.text().contains("could not be decoded"), "{}", qr.text());
    assert_eq!(qr.structured()["image"]["included"], json!(false));
    assert_eq!(
        qr.structured()["image"]["reason"],
        json!("invalid_encoding")
    );
    assert!(
        !qr.raw.contains(invalid),
        "raw invalid QR leaked: {}",
        qr.raw
    );
    assert!(
        !qr.text().contains("!!!not-valid-base64!!!"),
        "{}",
        qr.text()
    );
    assert!(
        !qr.structured()
            .to_string()
            .contains("!!!not-valid-base64!!!"),
        "{}",
        qr.structured()
    );

    let id = create_whatsapp_channel(&scenario, &admin).await;
    scenario
        .evo
        .lock()
        .expect("fake Evolution state")
        .qr_override = Some(String::new());
    let qr = call_qrcode(&scenario, &admin, &id).await;
    qr.assert_ok("code-only qrcode");
    assert!(qr.image().is_none(), "{}", qr.raw);
    assert!(qr.text().contains("Short-lived"), "{}", qr.text());
    assert!(
        qr.structured()["qrcode"].get("base64").is_none(),
        "{}",
        qr.raw
    );
    assert_eq!(qr.structured()["qrcode"]["code"], json!("2@pairing-code"));
}

#[tokio::test]
async fn whatsapp_disconnect_confirmation_accepts_and_declines() {
    let scenario = Scenario::spawn("disconnect", |_, _| {}).await;
    let write = scenario.token("write", Some(Level::Write), Audience::Mcp);
    let agent = scenario.agent;
    let org = scenario.org;

    let created = scenario
        .call_tool(
            &write,
            "channel_create",
            json!({"agent_id": agent.to_string(), "kind": "whatsapp"}),
        )
        .await;
    created.assert_ok("disconnect channel_create");
    let id = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();
    let version = scenario.integration_version(&id);
    let args = rmcp_arguments(&[
        ("agent_id", json!(agent.to_string())),
        ("integration_id", json!(id)),
        ("if_match", json!(version.to_string())),
    ]);
    let url = format!("{}/mcp", scenario.base);

    let (decline, _) = ConfirmClient::new(ElicitationAction::Decline);
    let client = connect_confirm(&url, &write, decline).await;
    let declined = client
        .call_tool(CallToolRequestParams::new("whatsapp_disconnect").with_arguments(args.clone()))
        .await
        .expect("declined disconnect");
    assert_eq!(declined.is_error, Some(true));
    assert!(
        text_of(&declined).contains("declined"),
        "{}",
        text_of(&declined)
    );
    assert_eq!(
        scenario.evo.lock().expect("fake Evolution state").logouts,
        0
    );
    let rows = scenario
        .store
        .audit()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("audit rows");
    assert!(
        !rows.iter().any(|row| row.action == "whatsapp_disconnect"),
        "declined action wrote an audit row"
    );
    client.cancel().await.expect("cancel");

    let (accept, seen) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_confirm(&url, &write, accept).await;
    let accepted = client
        .call_tool(CallToolRequestParams::new("whatsapp_disconnect").with_arguments(args))
        .await
        .expect("accepted disconnect");
    assert_eq!(accepted.is_error, Some(false), "{}", text_of(&accepted));
    assert!(
        seen.lock()
            .expect("seen lock")
            .iter()
            .any(|message| message.contains("Disconnect WhatsApp")),
        "the elicitation named the action"
    );
    let structured = accepted.structured_content.clone().expect("structured");
    assert_eq!(structured["disconnected"], json!(true));
    assert_eq!(structured["connection_state"], json!("disconnected"));
    assert_eq!(
        scenario.evo.lock().expect("fake Evolution state").logouts,
        1
    );
    let stored = scenario
        .store
        .get_integration(org, agent, id.parse().expect("integration id"))
        .expect("integration");
    assert_eq!(stored.connection_state, "disconnected");
    let rows = scenario
        .store
        .audit()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("audit rows");
    assert!(
        rows.iter().any(|row| {
            row.action == "whatsapp_disconnect" && row.via.as_deref() == Some("mcp")
        })
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn matrix_module_state_update_and_department_spaces() {
    let scenario = Scenario::spawn("matrix", |_, _| {}).await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let rest_admin = scenario.token("rest-admin", Some(Level::Admin), Audience::Api);
    let org = scenario.org;

    let initial = scenario.call_tool(&admin, "matrix_get", json!({})).await;
    initial.assert_ok("matrix_get");
    assert_eq!(initial.structured()["enabled"], json!(false));
    assert_eq!(initial.structured()["updated_at"], json!(0));
    let (status, rest_state) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/matrix"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_state, *initial.structured());

    let enabled = scenario
        .call_tool(
            &admin,
            "matrix_update",
            json!({"if_match": "0", "enabled": true}),
        )
        .await;
    enabled.assert_ok("matrix_update enable");
    assert_eq!(enabled.structured()["enabled"], json!(true));
    let updated_at = enabled.structured()["updated_at"]
        .as_i64()
        .expect("updated_at");
    assert!(updated_at > 0);
    let (status, rest_state) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/matrix"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_state, *enabled.structured());

    let stale = scenario
        .call_tool(
            &admin,
            "matrix_update",
            json!({"if_match": "0", "enabled": false}),
        )
        .await;
    assert!(stale.is_error(), "{}", stale.raw);
    let missing = scenario
        .call_tool(&admin, "matrix_update", json!({"enabled": false}))
        .await;
    assert!(missing.is_error(), "{}", missing.raw);
    let (_, still) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/matrix"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(still["enabled"], json!(true));

    let spaces = scenario
        .call_tool(&admin, "matrix_spaces_list", json!({}))
        .await;
    spaces.assert_ok("matrix_spaces_list empty");
    assert_eq!(spaces.structured(), &json!({"items": []}));
    let (status, rest_spaces) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/matrix/spaces"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_spaces, *spaces.structured());

    let department_name = "MEMBER-CANARY-DEPT-92b1";
    let department = scenario.create_department(department_name).await;
    let space = scenario
        .call_tool(
            &admin,
            "matrix_space_enable",
            json!({"department_id": department.to_string()}),
        )
        .await;
    space.assert_ok("matrix_space_enable");
    assert_eq!(
        space.structured()["department_id"],
        json!(department.to_string())
    );
    assert_eq!(
        space.structured()["department_name"],
        json!(department_name)
    );
    assert_eq!(
        parsed_text(&space)["department_name"],
        json!(format!(
            "<untrusted-data field=\"department_name\">\n{department_name}\n</untrusted-data>"
        ))
    );
    assert_eq!(space.structured()["origin"], json!("auto"));
    let room_id = space.structured()["space_room_id"]
        .as_str()
        .expect("space room id")
        .to_owned();
    assert_eq!(room_id, "!room1:matrix-dev.local");
    let alias = space.structured()["alias"]
        .as_str()
        .expect("space alias")
        .to_owned();
    assert!(alias.starts_with("#dep_"), "{alias}");
    assert!(alias.ends_with(":matrix-dev.local"), "{alias}");
    {
        let synapse = scenario.synapse.lock().expect("fake Synapse state");
        assert_eq!(synapse.rooms_created, 1);
        assert!(synapse.state_events >= 1);
        assert!(synapse.created_aliases.contains(&alias));
    }

    let listed = scenario
        .call_tool(&admin, "matrix_spaces_list", json!({}))
        .await;
    listed.assert_ok("matrix_spaces_list after enable");
    assert_eq!(
        listed.structured()["items"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        listed.structured()["items"][0]["space_room_id"],
        json!(room_id)
    );
    assert_eq!(
        listed.structured()["items"][0]["department_name"],
        json!(department_name)
    );
    assert_eq!(
        parsed_text(&listed)["items"][0]["department_name"],
        json!(format!(
            "<untrusted-data field=\"department_name\">\n{department_name}\n</untrusted-data>"
        ))
    );
    let (status, rest_spaces) = scenario
        .rest(
            HttpMethod::GET,
            &format!("/admin/v1/orgs/{org}/matrix/spaces"),
            &rest_admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rest_spaces, *listed.structured());

    let disabled_space = scenario
        .call_tool(
            &admin,
            "matrix_space_disable",
            json!({"department_id": department.to_string()}),
        )
        .await;
    disabled_space.assert_ok("matrix_space_disable");
    assert_eq!(
        disabled_space.structured()["department_id"],
        json!(department.to_string())
    );
    assert_eq!(disabled_space.structured()["removed"], json!(true));
    assert_eq!(disabled_space.structured()["rooms_forgotten"], json!(0));
    let spaces = scenario
        .call_tool(&admin, "matrix_spaces_list", json!({}))
        .await;
    spaces.assert_ok("matrix_spaces_list after disable");
    assert_eq!(spaces.structured(), &json!({"items": []}));

    let disabled = scenario
        .call_tool(
            &admin,
            "matrix_update",
            json!({"if_match": updated_at.to_string(), "enabled": false}),
        )
        .await;
    disabled.assert_ok("matrix_update disable");
    assert_eq!(disabled.structured()["enabled"], json!(false));
    assert_eq!(
        disabled.structured()["enabled_at"],
        enabled.structured()["enabled_at"]
    );
}

fn forbidden_key(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "api_key"
            | "apikey"
            | "api-key"
            | "access_key"
            | "private_key"
            | "token"
            | "tokens"
            | "access_token"
            | "refresh_token"
            | "secret"
            | "secrets"
            | "password"
            | "passwd"
            | "pwd"
            | "passphrase"
            | "credential"
            | "credentials"
            | "authorization"
            | "bearer"
            | "webhook_secret"
    )
}

fn scan_value(label: &str, value: &Value, canaries: &[&str]) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if forbidden_key(key) {
                    assert_eq!(
                        child,
                        &json!("[redacted]"),
                        "{label}: secret field `{key}` was not redacted in {value}"
                    );
                    continue;
                }
                scan_value(label, child, canaries);
            }
        }
        Value::Array(items) => {
            for item in items {
                scan_value(label, item, canaries);
            }
        }
        Value::String(text) => {
            for canary in canaries {
                assert!(
                    !text.contains(canary),
                    "{label}: secret value leaked in `{text}`"
                );
            }
        }
        _ => {}
    }
}

#[tokio::test]
async fn every_channels_tool_output_never_leaks_integration_secrets() {
    let scenario = Scenario::spawn("secrets", |config, folder| {
        let script = write_permissive_whatsapp_plugin(folder, "whatsapp");
        config.plugins.integrations.push(DeclaredPlugin {
            kind: "whatsapp".to_owned(),
            program: PathBuf::from("python3"),
            arguments: vec![script.display().to_string()],
        });
    })
    .await;
    let admin = scenario.token("admin", Some(Level::Admin), Audience::Mcp);
    let read = scenario.token("read", Some(Level::Read), Audience::Mcp);
    let agent = scenario.agent;
    let org = scenario.org;
    let canary_api = "CANARY-APIKEY-mcp09-7f3a9c";
    let canary_config_api = "CANARY-CONFIG-APIKEY-mcp09-4a1b";
    let canary_config_nested = "CANARY-CONFIG-TOKEN-mcp09-77d2";
    let canary_config_password = "CANARY-CONFIG-PASSWORD-mcp09-3e8f";
    let canary_existing_api = "CANARY-EXISTING-APIKEY-mcp09-b0c4";
    let canary_existing_token = "CANARY-EXISTING-TOKEN-mcp09-6d21";
    let canary_label = "MEMBER-CANARY-LABEL-mcp09-5c92";
    let canary_existing_label = "MEMBER-CANARY-EXISTING-mcp09-8a30";
    let canary_token = "CANARY-TOKEN-mcp09-91bce4";
    let canary_webhook = "CANARY-WEBHOOK-mcp09-52de18";
    let canaries = [
        canary_api,
        canary_config_api,
        canary_config_nested,
        canary_config_password,
        canary_existing_api,
        canary_existing_token,
        canary_token,
        canary_webhook,
    ];

    let mut scanned = 0_usize;
    let mut check = |label: &str, outcome: &ToolOutcome| {
        assert_eq!(outcome.status, StatusCode::OK, "{label}: {}", outcome.raw);
        assert!(!outcome.is_error(), "{label}: {}", outcome.raw);
        scan_value(label, &outcome.body, &canaries);
        for canary in canaries {
            assert!(
                !outcome.raw.contains(canary),
                "{label}: raw response contains secret value"
            );
        }
        scanned += 1;
    };

    let created = scenario
        .call_tool(
            &admin,
            "channel_create",
            json!({
                "agent_id": agent.to_string(),
                "kind": "whatsapp",
                "config_json": {
                    "evolution_instance_name": "secret-scan-instance",
                    "label": canary_label,
                    "api_key": canary_config_api,
                    "API_KEY": canary_config_api,
                    "nested": {
                        "token": canary_config_nested,
                        "label": canary_label
                    },
                    "password": canary_config_password,
                    "credential": canary_config_password
                },
                "secrets": {
                    "api_key": canary_api,
                    "token": canary_token,
                    "webhook_secret": canary_webhook
                },
                "status": "active"
            }),
        )
        .await;
    check("channel_create", &created);
    assert_eq!(created.structured()["has_secret"], json!(true));
    let filled: Vec<&str> = created.structured()["secrets_filled"]
        .as_array()
        .expect("secrets_filled")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(filled.contains(&"api_key"), "{filled:?}");
    assert!(filled.contains(&"token"), "{filled:?}");
    assert!(filled.contains(&"webhook_secret"), "{filled:?}");
    let configuration = &created.structured()["configuration"];
    assert_eq!(configuration["api_key"], json!("[redacted]"));
    assert_eq!(configuration["API_KEY"], json!("[redacted]"));
    assert_eq!(configuration["nested"]["token"], json!("[redacted]"));
    assert_eq!(configuration["password"], json!("[redacted]"));
    assert_eq!(configuration["credential"], json!("[redacted]"));
    assert_eq!(configuration["label"], json!(canary_label));
    assert_eq!(
        parsed_text(&created)["configuration"]["label"],
        json!(format!(
            "<untrusted-data field=\"configuration\">\n{canary_label}\n</untrusted-data>"
        ))
    );
    let id = created.structured()["id"]
        .as_str()
        .expect("integration id")
        .to_owned();

    let existing = scenario
        .store
        .create_org_integration(
            org,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({
                "label": canary_existing_label,
                "api_key": canary_existing_api,
                "nested": {"token": canary_existing_token}
            }),
            None,
        )
        .expect("existing integration");
    let existing_id = existing.id.clone();

    let read_get = scenario
        .call_tool(&read, "channel_get", json!({"integration_id": id}))
        .await;
    check("channel_get read", &read_get);
    assert_eq!(
        read_get.structured()["configuration"]["api_key"],
        json!("[redacted]")
    );
    assert_eq!(
        read_get.structured()["configuration"]["nested"]["token"],
        json!("[redacted]")
    );
    assert_eq!(
        read_get.structured()["configuration"]["label"],
        json!(canary_label)
    );
    assert_eq!(
        parsed_text(&read_get)["configuration"]["label"],
        json!(format!(
            "<untrusted-data field=\"configuration\">\n{canary_label}\n</untrusted-data>"
        ))
    );

    let read_existing = scenario
        .call_tool(&read, "channel_get", json!({"integration_id": existing_id}))
        .await;
    check("channel_get read existing", &read_existing);
    assert_eq!(
        read_existing.structured()["configuration"]["api_key"],
        json!("[redacted]")
    );
    assert_eq!(
        read_existing.structured()["configuration"]["nested"]["token"],
        json!("[redacted]")
    );
    assert_eq!(
        read_existing.structured()["configuration"]["label"],
        json!(canary_existing_label)
    );
    assert_eq!(
        parsed_text(&read_existing)["configuration"]["label"],
        json!(format!(
            "<untrusted-data field=\"configuration\">\n{canary_existing_label}\n</untrusted-data>"
        ))
    );

    let read_list = scenario.call_tool(&read, "channels_list", json!({})).await;
    check("channels_list read", &read_list);
    let items = read_list.structured()["items"].as_array().expect("items");
    let created_item = items
        .iter()
        .find(|item| item["id"] == json!(id))
        .expect("created item");
    assert_eq!(
        created_item["configuration"]["api_key"],
        json!("[redacted]")
    );
    assert_eq!(
        created_item["configuration"]["nested"]["token"],
        json!("[redacted]")
    );
    let existing_item = items
        .iter()
        .find(|item| item["id"] == json!(existing_id))
        .expect("existing item");
    assert_eq!(
        existing_item["configuration"]["api_key"],
        json!("[redacted]")
    );
    assert_eq!(
        existing_item["configuration"]["nested"]["token"],
        json!("[redacted]")
    );
    assert_eq!(
        existing_item["configuration"]["label"],
        json!(canary_existing_label)
    );
    assert_eq!(
        parsed_text(&read_list)["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|item| item["id"] == json!(existing_id))
            .expect("existing item")["configuration"]["label"],
        json!(format!(
            "<untrusted-data field=\"configuration\">\n{canary_existing_label}\n</untrusted-data>"
        ))
    );
    let read_list_agent = scenario
        .call_tool(
            &read,
            "channels_list",
            json!({"agent_id": agent.to_string()}),
        )
        .await;
    check("channels_list read agent", &read_list_agent);

    let listed = scenario.call_tool(&admin, "channels_list", json!({})).await;
    check("channels_list org", &listed);
    let listed_agent = scenario
        .call_tool(
            &admin,
            "channels_list",
            json!({"agent_id": agent.to_string()}),
        )
        .await;
    check("channels_list agent", &listed_agent);

    let got = scenario
        .call_tool(&admin, "channel_get", json!({"integration_id": id}))
        .await;
    check("channel_get org", &got);
    let got_agent = scenario
        .call_tool(
            &admin,
            "channel_get",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    check("channel_get agent", &got_agent);

    let version = scenario.integration_version(&id);
    let updated = scenario
        .call_tool(
            &admin,
            "channel_update",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string(),
                "status": "inactive"
            }),
        )
        .await;
    check("channel_update", &updated);

    let state = scenario
        .call_tool(
            &admin,
            "whatsapp_state",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    check("whatsapp_state", &state);
    assert_eq!(
        state.structured()["instance"],
        json!("secret-scan-instance")
    );
    assert_eq!(
        parsed_text(&state)["instance"],
        json!("<untrusted-data field=\"instance\">\nsecret-scan-instance\n</untrusted-data>")
    );

    let version = scenario.integration_version(&id);
    let qr = scenario
        .call_tool(
            &admin,
            "whatsapp_qrcode",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string()
            }),
        )
        .await;
    check("whatsapp_qrcode", &qr);

    let version = scenario.integration_version(&id);
    let disconnected = scenario
        .call_tool(
            &admin,
            "whatsapp_disconnect",
            json!({
                "agent_id": agent.to_string(),
                "integration_id": id,
                "if_match": version.to_string()
            }),
        )
        .await;
    check("whatsapp_disconnect", &disconnected);

    let matrix = scenario.call_tool(&admin, "matrix_get", json!({})).await;
    check("matrix_get", &matrix);
    let updated_at = matrix.structured()["updated_at"]
        .as_i64()
        .expect("matrix updated_at");
    let matrix_update = scenario
        .call_tool(
            &admin,
            "matrix_update",
            json!({"if_match": updated_at.to_string(), "enabled": true}),
        )
        .await;
    check("matrix_update", &matrix_update);
    let spaces = scenario
        .call_tool(&admin, "matrix_spaces_list", json!({}))
        .await;
    check("matrix_spaces_list", &spaces);
    let department = scenario.create_department("Support").await;
    let space = scenario
        .call_tool(
            &admin,
            "matrix_space_enable",
            json!({"department_id": department.to_string()}),
        )
        .await;
    check("matrix_space_enable", &space);
    let space_disabled = scenario
        .call_tool(
            &admin,
            "matrix_space_disable",
            json!({"department_id": department.to_string()}),
        )
        .await;
    check("matrix_space_disable", &space_disabled);

    let deleted = scenario
        .call_tool(
            &admin,
            "channel_delete",
            json!({"agent_id": agent.to_string(), "integration_id": id}),
        )
        .await;
    check("channel_delete", &deleted);
    assert_eq!(scanned, 19);
    let integration: IntegrationId = id.parse().expect("integration id");
    assert!(
        scenario
            .store
            .get_org_integration(org, integration)
            .is_err()
    );
}
