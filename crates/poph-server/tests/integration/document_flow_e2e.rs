use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use base64::Engine as _;
use poph_agent::Backoff;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsG9, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    DefaultRegistry, NAME_ABANDON, NAME_RUN_ACTION, NAME_TOOL_START, NoopObserver, ToolRegistry,
    TurnEngine, TurnInput, TurnOptions, register_closing_tool, register_flow_tools,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, ToolCall, Usage};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_files::FileConfig;
use poph_flows::{Limits, compile, sha256_of_source};
use poph_jev::{FakeJev, JevEngine};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::flow_effects::{FlowEffectOptions, FlowEffects};
use poph_server::flow_metrics::FlowMetrics;
use poph_server::whatsapp_output::{WhatsAppOutput, WhatsAppOutputOptions};
use poph_store::{
    Direction, NewConversation, NewFlow, NewMessage, Origin, Page, RevisionPublication, Role,
    Store, TurnState,
};
use poph_types::config::{DocumentsConfig, GlobalTokenConfig};
use poph_types::{
    AgentId, ConversationId, FileId, FlowsConfig, HarnessConfig, IntegrationId, JevGates,
    MessageId, OrgId, Registry as MetricsRegistry, RevisionId, Secret,
};
use rand_core::OsRng;
use reqwest::header::HeaderMap as ResponseHeaders;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_test-global-document-flow-e2e";
const PHONE: &str = "5521999990001";
const KEY: &str = "chave-evo-doc27-teste";
const DOCUMENT_NAME: &str = "proposal.pdf";
const PROPOSAL_SLUG: &str = "proposal_document";
const LEGACY_SLUG: &str = "legacy_visit";
const ACCEPTED_NAME: &str = "Jos\u{e9} Ant\u{f4}nio Gon\u{e7}alves";
const LONG_NAME: &str = "Jos\u{e9} Ant\u{f4}nio Gon\u{e7}alves da Concei\u{e7}\u{e3}o";
const FIXED_VALIDITY: &str = "30 days";
const ALL_TOOLS: [&str; 3] = [NAME_RUN_ACTION, NAME_ABANDON, NAME_TOOL_START];

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("hash argon2")
        .to_string()
}

fn fixture(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(relative);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {relative}: {error}"))
}

fn real_extractor_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(target) = std::env::var("CARGO_TARGET_DIR") {
        candidates.push(PathBuf::from(target).join("debug").join("poph-extractor"));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(folder) = executable.parent()
    {
        candidates.push(folder.join("poph-extractor"));
        if let Some(profile) = folder.parent() {
            candidates.push(profile.join("poph-extractor"));
        }
    }
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR")
        && let Some(root) = Path::new(manifest).ancestors().nth(2)
    {
        candidates.push(root.join("target").join("debug").join("poph-extractor"));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "poph-extractor binary not found; build the poph-files crate before running this test"
            )
        })
}

fn ensure_extractor_sibling() {
    let real = real_extractor_path();
    let executable = std::env::current_exe().expect("current executable");
    let Some(folder) = executable.parent() else {
        return;
    };
    let sibling = folder.join("poph-extractor");
    if sibling.is_file() {
        return;
    }
    let temporary = folder.join(format!("poph-extractor.tmp-{}", std::process::id()));
    if fs::copy(&real, &temporary).is_ok() {
        let _ = fs::rename(&temporary, &sibling);
        let _ = fs::remove_file(&temporary);
    }
}

fn cli_poph_exe() -> &'static Path {
    static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    EXE.get_or_init(|| {
        let built = std::process::Command::new(env!("CARGO"))
            .args(["build", "--locked", "-p", "poph"])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .output()
            .expect("compiles the CLI");
        assert!(
            built.status.success(),
            "build CLI: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let target = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .parent()
            .expect("CARGO_TARGET_TMPDIR stays inside the target-dir");
        let exe = target.join("debug").join("poph");
        assert!(exe.is_file(), "CLI binary not found in {}", exe.display());
        exe
    })
}

#[derive(Clone, Debug)]
struct Record {
    route: String,
    body: Value,
}

#[derive(Clone)]
struct FakeEvolution {
    records: Arc<Mutex<Vec<Record>>>,
}

async fn receive_evolution(
    State(evo): State<FakeEvolution>,
    AxumPath((route, _instance)): AxumPath<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, Json<Value>) {
    let parsed = crate::common::evolution_multipart::evolution_body(&headers, &body);
    let mut records = evo.records.lock().unwrap();
    records.push(Record {
        route,
        body: parsed,
    });
    (
        StatusCode::OK,
        Json(json!({"key": {"id": format!("MSG-E2E-{}", records.len())}})),
    )
}

async fn start_fake_evolution() -> (String, FakeEvolution, tokio::task::JoinHandle<()>) {
    let fake = FakeEvolution {
        records: Arc::new(Mutex::new(Vec::new())),
    };
    let router = Router::new()
        .route("/message/{route}/{instance}", post(receive_evolution))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake, task)
}

struct Scenario {
    folder: PathBuf,
    blobs: PathBuf,
    store: Arc<Store>,
    base: String,
    link_base: String,
    client: Client,
    shutdown: Option<oneshot::Sender<()>>,
    link_task: tokio::task::JoinHandle<()>,
    evo: FakeEvolution,
    evo_task: tokio::task::JoinHandle<()>,
    evo_url: String,
    metrics: Arc<FlowMetrics>,
    documents: DocumentsConfig,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-doc-flow-e2e-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");
        ensure_extractor_sibling();

        let link_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral link port");
        let link_address = link_listener.local_addr().expect("link address");
        let link_base = format!("http://{link_address}");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7497;
        config.flows.enabled = false;
        config.documents.public_base_url = link_base.clone();
        config.documents.link_ttl_days = 7;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let documents = config.documents.clone();
        let mut files = FileConfig::default(&blobs);
        files.extractor_path = Some(real_extractor_path());
        let store = Arc::new(Store::open(&config).expect("opens the database"));

        let link_state =
            ServerState::new(Arc::clone(&store), config.clone()).expect("link server state");
        let link_router = poph_server::api::document_links::routes().with_state(link_state);
        let link_task = tokio::spawn(async move {
            let _ = axum::serve(link_listener, link_router).await;
        });

        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_files(files);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let (evo_url, evo, evo_task) = start_fake_evolution().await;
        let registry = MetricsRegistry::new();
        let metrics = Arc::new(FlowMetrics::register(&registry).expect("records the metrics"));

        let scenario = Self {
            folder,
            blobs,
            store,
            base: format!("http://{address}"),
            link_base,
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP client"),
            shutdown: Some(shutdown),
            link_task,
            evo,
            evo_task,
            evo_url,
            metrics,
            documents,
            org: OrgId::generate(),
            agent: AgentId::generate(),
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

    async fn stop_server(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let started = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response)
                    if response.status().is_success()
                        && started.elapsed() < Duration::from_secs(10) =>
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                _ => return,
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (reqwest::StatusCode, ResponseHeaders, Vec<u8>) {
        let mut request = self.client.request(method, self.url(path));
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
        let headers = response.headers().clone();
        let bytes = response.bytes().await.expect("response body").to_vec();
        (status, headers, bytes)
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (reqwest::StatusCode, Value) {
        let (status, _, bytes) = self.send(method, path, token, body, if_match).await;
        (status, json_of(&bytes))
    }

    async fn create_org(&self, name: &str, slug: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": name, "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    async fn create_token(&self, org: &str, label: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": label })),
                None,
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn create_agent(&self, org: &str, token: &str, slug: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/agents"),
                token,
                Some(json!({ "name": "Attendant", "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, reqwest::StatusCode::CREATED, "create agent: {body}");
        body["id"].as_str().expect("agent id").to_owned()
    }

    async fn upload(
        &self,
        org: &str,
        agent: &str,
        token: &str,
        filename: &str,
        bytes: &[u8],
    ) -> Value {
        let response = self
            .client
            .post(self.url(&format!(
                "/admin/v1/orgs/{org}/agents/{agent}/files?filename={filename}"
            )))
            .bearer_auth(token)
            .header("content-type", "application/octet-stream")
            .body(bytes.to_vec())
            .send()
            .await
            .expect("upload HTTP");
        let status = response.status();
        let body: Value = response.json().await.expect("upload JSON");
        assert_eq!(status, reqwest::StatusCode::CREATED, "upload: {body}");
        body
    }

    fn run_cli(&self, args: &[&str]) -> (bool, String, String) {
        let output = std::process::Command::new(cli_poph_exe())
            .args(args)
            .env("POPH_DATA_DIRECTORY", self.folder.join("dados"))
            .output()
            .expect("runs the CLI");
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    fn publish_cli(&self, script: &Path) -> Value {
        let (success, stdout, stderr) = self.run_cli(&[
            "--org",
            &self.org.to_string(),
            "flow",
            "publish",
            &script.to_string_lossy(),
            "--json",
        ]);
        assert!(success, "CLI flow publish failed: {stderr}");
        let body: Value = serde_json::from_str(&stdout).expect("CLI publish JSON");
        assert_eq!(body["created"], json!(true), "CLI publish: {body}");
        assert_eq!(body["revision"]["number"], json!(1), "CLI publish: {body}");
        body
    }

    fn release_cli(&self, slug: &str) {
        let (success, _stdout, stderr) = self.run_cli(&[
            "--org",
            &self.org.to_string(),
            "flow",
            "release",
            &self.agent.to_string(),
            "--flow",
            slug,
        ]);
        assert!(success, "CLI flow release of {slug} failed: {stderr}");
    }

    fn write_script(&self, name: &str, content: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::write(&path, content).expect("writes the flow script");
        path
    }

    fn enable_tools(&self) {
        let structured = json!({
            "tools": ALL_TOOLS
                .iter()
                .map(|name| json!({ "name": name, "enabled": true }))
                .collect::<Vec<_>>(),
            "tone": { "language": "pt-BR" },
        })
        .to_string();
        let expected = match self.store.instructions().version(self.org, self.agent) {
            Ok(Some(version)) => version,
            _ => 0,
        };
        self.store
            .instructions()
            .save(
                self.org,
                self.agent,
                expected,
                &structured,
                "# Assistant\n\nYou are the attendant.",
                true,
            )
            .expect("writes the instructions");
    }

    fn engine(&self, slug: &str, scripts: Vec<Script>) -> TurnEngine {
        let flows = FlowsConfig::default();
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let provider = Arc::new(FakeProvider::with_scripts(scripts));
        let registration = register_closing_tool(
            register_flow_tools(DefaultRegistry::new(), Arc::clone(&self.store), &flows),
            Arc::clone(&self.store),
        );
        let jev = Arc::new(FakeJev::with_choices(BTreeMap::from([(
            "g9_iniciar_fluxo".to_owned(),
            slug.to_owned(),
        )])));
        TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        })
        .with_g9_metrics(MetricsG9::own())
        .with_tools(Arc::new(registration) as Arc<dyn ToolRegistry>)
        .with_flows(&flows)
        .with_jev(jev_engine(jev))
    }

    fn speak(&self, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the message")
            .id
    }

    async fn converse(
        &self,
        slug: &str,
        conversation: ConversationId,
        opening: &str,
        scripts: Vec<Script>,
    ) {
        let engine = self.engine(slug, scripts);
        let trigger = self.speak(conversation, opening);
        let summary = engine
            .run(
                TurnInput::new(self.org, conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("the turn runs");
        assert_eq!(summary.state, TurnState::Completed);
    }

    fn conversation(
        &self,
        channel: &str,
        integration: Option<IntegrationId>,
        peer: Option<&str>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: integration,
                    channel: channel.to_owned(),
                    external_peer: peer.map(str::to_owned),
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn adapter_conversation(&self) -> ConversationId {
        self.store
            .adapter_chat()
            .create_or_resume(
                self.org,
                self.agent,
                "email".to_owned(),
                "thread-e2e-1".to_owned(),
                true,
            )
            .expect("opens the adapter conversation")
            .0
    }

    fn whatsapp_channel(&self, integration: IntegrationId) -> EvolutionChannel {
        let client = EvolutionClient::new(
            ConfigEvolution::new(self.evo_url.clone(), "loja", Secret::new(KEY.to_owned()))
                .expect("fake Evolution configuration"),
        )
        .expect("fake Evolution client");
        EvolutionChannel {
            org: self.org,
            instance: "loja".to_owned(),
            integration,
            secret: None,
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }
    }

    fn effects(&self, channels: &[EvolutionChannel]) -> FlowEffects {
        let mut files = FileConfig::default(&self.blobs);
        files.extractor_path = Some(real_extractor_path());
        FlowEffects::new(
            Arc::clone(&self.store),
            channels,
            self.blobs.clone(),
            Some(Arc::clone(&self.metrics)),
            FlowEffectOptions {
                backoff: Backoff {
                    base: Duration::from_millis(1),
                    factor: 2,
                    cap: Duration::from_millis(5),
                },
                missing_integration_delay: Duration::from_millis(10),
                files: Some(files),
                documents: self.documents.clone(),
                ..FlowEffectOptions::default()
            },
        )
    }

    fn output(&self, channels: &[EvolutionChannel]) -> WhatsAppOutput {
        WhatsAppOutput::new(
            Arc::clone(&self.store),
            channels,
            self.blobs.clone(),
            WhatsAppOutputOptions {
                backoff: Backoff {
                    base: Duration::from_millis(1),
                    factor: 2,
                    cap: Duration::from_millis(5),
                },
                ..WhatsAppOutputOptions::default()
            },
        )
    }

    fn messages(&self, conversation: ConversationId) -> Vec<poph_store::Message> {
        self.store
            .messages()
            .list(self.org, conversation, Page::with_limit(50))
            .expect("reads the messages")
    }

    fn filled_document(&self, conversation: ConversationId) -> (String, Vec<u8>) {
        for message in self.messages(conversation) {
            let attachments = self
                .store
                .messages()
                .attachments(self.org, message.id)
                .expect("reads the attachments");
            if let Some(attachment) = attachments.first() {
                assert_eq!(attachment.name, DOCUMENT_NAME);
                assert_eq!(attachment.mime, "application/pdf");
                return (message.text, self.blob_bytes(&attachment.sha256));
            }
        }
        panic!("conversation {conversation} has no document message");
    }

    fn blob_bytes(&self, sha256: &str) -> Vec<u8> {
        fs::read(self.blobs.join(self.org.to_string()).join(sha256)).expect("reads the blob")
    }

    fn sends(&self) -> Vec<Record> {
        self.evo.records.lock().unwrap().clone()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        self.link_task.abort();
        self.evo_task.abort();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn json_of(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn fields_path(org: &str, agent: &str, file: &str) -> String {
    format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}/fields")
}

fn document_fields() -> Value {
    json!([
        {"key": "nome", "label": "Name", "type": "text", "page": 1, "x": 0.1, "y": 0.08, "w": 0.75, "h": 0.08},
        {"key": "validade", "label": "Validity", "type": "text", "page": 1, "x": 0.1, "y": 0.2, "w": 0.5, "h": 0.06},
        {"key": "aceite", "label": "Accept", "type": "boolean", "page": 1, "x": 0.1, "y": 0.5, "w": 0.05, "h": 0.03},
        {"key": "observacao", "label": "Note", "type": "text", "page": 1, "x": 0.1, "y": 0.6, "w": 0.4, "h": 0.06}
    ])
}

fn extracted_text(pdf: &[u8]) -> String {
    poph_files::readers::extract("pdf", pdf, 20_000)
        .expect("extracts the PDF text")
        .text
}

fn expected_fill(original: &[u8], fields: &Value, name: &str, marked: bool) -> Vec<u8> {
    let request = json!({
        "fields": fields,
        "values": {
            "nome": { "kind": "text", "value": name },
            "validade": { "kind": "text", "value": FIXED_VALIDITY },
            "aceite": { "kind": "mark", "value": marked },
            "observacao": { "kind": "blank" }
        }
    });
    let bytes = serde_json::to_vec(&request).expect("fill request JSON");
    poph_files::document::fill_document_from_json(original, &bytes).expect("fills the document")
}

fn assert_filled_document(pdf: &[u8], original: &[u8], fields: &Value, name: &str) {
    let text = extracted_text(pdf);
    assert!(text.contains(name), "{text}");
    assert!(text.contains(FIXED_VALIDITY), "{text}");
    let marked = expected_fill(original, fields, name, true);
    assert_eq!(
        pdf,
        marked.as_slice(),
        "the delivered document matches the marked fill"
    );
    let unmarked = expected_fill(original, fields, name, false);
    assert_ne!(
        pdf,
        unmarked.as_slice(),
        "the accepted answer marks the boolean field"
    );
}

fn link_code(text: &str, base: &str) -> String {
    let prefix = format!("{base}/d/");
    let start = text.find(&prefix).expect("message contains the link") + prefix.len();
    let code: String = text[start..]
        .chars()
        .take_while(|character| character.is_ascii_hexdigit())
        .collect();
    assert_eq!(code.len(), 64, "the link code has 256 bits in hex");
    code
}

fn gates_with_g9() -> JevGates {
    JevGates {
        g9: true,
        ..JevGates::default()
    }
}

fn jev_engine(jev: Arc<FakeJev>) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates_with_g9(), "jev-latest"))
}

fn text_reply(content: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(content.to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            output: 5,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn tool_call(name: &str, arguments: Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "call-1".to_owned(),
            name: name.to_owned(),
            arguments,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn proposal_script(file_id: &str) -> String {
    format!(
        r#"flow(
    id = "{PROPOSAL_SLUG}",
    name = "Proposal document",
    description = "Collects the data and sends the filled proposal.",
    start = "collect",
    trigger = trigger(
        when = "The customer asks for the proposal.",
        not_when = "The customer only wants to know the price.",
        examples = ["send me the proposal"],
    ),
)

step(
    id = "collect",
    name = "Collect the data",
    instruction = "Ask for the name and whether the customer accepts the terms. One question at a time.",
    fields = [
        field("nome", "Name", kind = "text", required = True),
        field("aceite", "Accepts the terms?", kind = "option", options = ["yes", "no"], required = True),
    ],
    actions = [
        action("next", "Next", requires = ["nome", "aceite"], goes_to = "send_proposal"),
    ],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "{file_id}",
    message = "Here is your proposal.",
    values = [
        document_value("nome", source = "collect.nome"),
        document_value("aceite", source = "collect.aceite", equals = "yes"),
        document_value("validade", fixed = "{FIXED_VALIDITY}"),
        document_value("observacao", blank = True),
    ],
    goes_to = end("completed", result = "Proposal sent"),
)
"#
    )
}

const LEGACY_SCRIPT: &str = r#"flow(
    id = "legacy_visit",
    name = "Legacy visit",
    description = "Books a visit.",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to book a visit.",
        not_when = "The customer only wants the price.",
        examples = ["book a visit"],
    ),
)

step(
    id = "collect",
    name = "Collect the details",
    instruction = "Ask for the address.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
    ],
    actions = [
        action("confirm", "Details complete", requires = ["address"], goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

#[tokio::test]
async fn document_flow_end_to_end_without_pop_flow() {
    let mut scenario = Scenario::new("full").await;
    let org = scenario
        .create_org("Document Flow Org", "document-flow-org")
        .await;
    let token = scenario.create_token(&org, "org").await;
    let agent = scenario.create_agent(&org, &token, "attendant").await;
    let org_id: OrgId = org.parse().expect("org id");
    let agent_id: AgentId = agent.parse().expect("agent id");
    scenario.org = org_id;
    scenario.agent = agent_id;

    let original_pdf = fixture("documents/mixed.pdf");
    let uploaded = scenario
        .upload(&org, &agent, &token, DOCUMENT_NAME, &original_pdf)
        .await;
    let file_text = uploaded["id"].as_str().expect("file id").to_owned();
    let file_sha = uploaded["sha256"].as_str().expect("file sha256").to_owned();
    let file_id: FileId = file_text.parse().expect("file id");

    let path = fields_path(&org, &agent, &file_text);
    let (status, headers, bytes) = scenario.send(Method::GET, &path, &token, None, None).await;
    assert_eq!(
        status,
        reqwest::StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(
        headers.get("etag").expect("etag header"),
        "\"1\"",
        "first read inspects the document"
    );
    let wanted_fields = document_fields();
    let (status, headers, bytes) = scenario
        .send(
            Method::PUT,
            &path,
            &token,
            Some(json!({ "fields": wanted_fields })),
            Some(1),
        )
        .await;
    assert_eq!(
        status,
        reqwest::StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(headers.get("etag").expect("etag header"), "\"2\"");
    let saved = json_of(&bytes);
    assert_eq!(saved["version"], json!(2));
    assert_eq!(saved["status"], json!("ready"));
    let stored_fields = saved["fields"].clone();
    assert_eq!(stored_fields, wanted_fields);
    let template = scenario
        .store
        .document_templates()
        .get(org_id, file_id)
        .expect("reads the template")
        .expect("template stored");
    assert_eq!(template.version, 2);
    assert_eq!(
        serde_json::from_str::<Value>(&template.fields_json).expect("stored fields JSON"),
        wanted_fields
    );

    let legacy_flow = scenario
        .store
        .flows()
        .create(
            org_id,
            NewFlow {
                slug: LEGACY_SLUG.to_owned(),
                name: "Legacy visit".to_owned(),
                description: String::new(),
                draft_source: LEGACY_SCRIPT.to_owned(),
            },
        )
        .expect("creates the legacy flow");
    let legacy_compiled = compile(LEGACY_SCRIPT, &Limits::default());
    assert!(
        !legacy_compiled.has_error(),
        "legacy script compiles: {:?}",
        legacy_compiled.diagnostics
    );
    let legacy_ir = legacy_compiled.ir().expect("legacy IR");
    let legacy_definition = serde_json::to_string(legacy_ir).expect("legacy definition JSON");
    assert!(
        !legacy_definition.contains("\"components\""),
        "legacy definition has no components: {legacy_definition}"
    );
    let legacy_revision = scenario
        .store
        .revisions()
        .publish_revision(
            org_id,
            legacy_flow.id,
            RevisionPublication {
                expected: legacy_flow.version,
                source: LEGACY_SCRIPT.to_owned(),
                definition_json: legacy_definition.clone(),
                schema_version: Some(legacy_ir.schema_version),
                resolutions_json: "{}".to_owned(),
                actor_kind: "system".to_owned(),
                actor_id: None,
            },
        )
        .expect("publishes the legacy revision");
    assert_eq!(
        legacy_revision.source_sha256,
        sha256_of_source(LEGACY_SCRIPT)
    );

    let script_path = scenario.write_script("proposal.star", &proposal_script(&file_text));
    let published = scenario.publish_cli(&script_path);
    let revision_id: RevisionId = published["revision"]["id"]
        .as_str()
        .expect("revision id")
        .parse()
        .expect("revision id");
    let frozen = scenario
        .store
        .flow_documents()
        .get(org_id, revision_id, "send_proposal")
        .expect("frozen document");
    assert_eq!(frozen.file_id, file_id);
    assert_eq!(frozen.sha256, file_sha);
    assert_eq!(frozen.name, DOCUMENT_NAME);
    assert_eq!(
        serde_json::from_str::<Value>(&frozen.fields_json).expect("frozen fields JSON"),
        stored_fields
    );
    scenario.release_cli(PROPOSAL_SLUG);
    scenario.release_cli(LEGACY_SLUG);
    scenario.enable_tools();
    scenario.stop_server().await;

    let channels: Vec<EvolutionChannel> = Vec::new();
    let test_conversation = scenario.conversation("test", None, None);
    scenario
        .converse(
            PROPOSAL_SLUG,
            test_conversation,
            "I would like the proposal",
            vec![
                tool_call(
                    NAME_RUN_ACTION,
                    json!({"action": "next", "fields": {"nome": ACCEPTED_NAME, "aceite": "yes"}}),
                ),
                text_reply("Your proposal is on its way."),
            ],
        )
        .await;
    let report = scenario
        .effects(&channels)
        .cycle_for_org(org_id)
        .await
        .expect("test effects cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let (test_text, test_pdf) = scenario.filled_document(test_conversation);
    assert_eq!(test_text, "Here is your proposal.");
    assert_filled_document(&test_pdf, &original_pdf, &stored_fields, ACCEPTED_NAME);

    let integration: IntegrationId = scenario
        .store
        .create_integration(org_id, agent_id, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let channels = vec![scenario.whatsapp_channel(integration)];
    let whatsapp_conversation = scenario.conversation("whatsapp", Some(integration), Some(PHONE));
    scenario
        .converse(
            PROPOSAL_SLUG,
            whatsapp_conversation,
            "I would like the proposal",
            vec![
                tool_call(
                    NAME_RUN_ACTION,
                    json!({"action": "next", "fields": {"nome": ACCEPTED_NAME, "aceite": "yes"}}),
                ),
                text_reply("Your proposal is on its way."),
            ],
        )
        .await;
    let report = scenario
        .effects(&channels)
        .cycle_for_org(org_id)
        .await
        .expect("whatsapp effects cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let (whatsapp_text, whatsapp_pdf) = scenario.filled_document(whatsapp_conversation);
    assert_eq!(whatsapp_text, "Here is your proposal.");
    assert_filled_document(&whatsapp_pdf, &original_pdf, &stored_fields, ACCEPTED_NAME);
    let sent = scenario
        .output(&channels)
        .cycle()
        .await
        .expect("whatsapp output cycle");
    assert_eq!(sent.sent, 2, "{sent:?}");
    let records = scenario.sends();
    assert_eq!(records.len(), 2, "{records:?}");
    assert!(
        records.iter().any(|record| record.route == "sendText"),
        "{records:?}"
    );
    let media_record = records
        .iter()
        .find(|record| record.route == "sendMedia")
        .expect("media record");
    assert_eq!(media_record.body["mediatype"], json!("document"));
    assert_eq!(media_record.body["mimetype"], json!("application/pdf"));
    assert_eq!(media_record.body["fileName"], json!(DOCUMENT_NAME));
    assert_eq!(media_record.body["number"], json!(PHONE));
    let media = base64::engine::general_purpose::STANDARD
        .decode(media_record.body["media"].as_str().expect("media field"))
        .expect("decodes media");
    assert_eq!(media, whatsapp_pdf);

    let adapter_conversation = scenario.adapter_conversation();
    scenario
        .converse(
            PROPOSAL_SLUG,
            adapter_conversation,
            "I would like the proposal",
            vec![
                tool_call(
                    NAME_RUN_ACTION,
                    json!({"action": "next", "fields": {"nome": LONG_NAME, "aceite": "yes"}}),
                ),
                text_reply("Your proposal is on its way."),
            ],
        )
        .await;
    let report = scenario
        .effects(&channels)
        .cycle_for_org(org_id)
        .await
        .expect("adapter effects cycle");
    assert_eq!(report.sent, 1, "{report:?}");
    let (adapter_text, adapter_pdf) = scenario.filled_document(adapter_conversation);
    assert!(
        adapter_text.starts_with("Here is your proposal.\nAbra se\u{75} documento: "),
        "{adapter_text}"
    );
    let code = link_code(&adapter_text, &scenario.link_base);
    assert_filled_document(&adapter_pdf, &original_pdf, &stored_fields, LONG_NAME);
    let response = scenario
        .client
        .get(format!("{}/d/{code}", scenario.link_base))
        .send()
        .await
        .expect("opens the document link");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/pdf")
    );
    let served = response.bytes().await.expect("link PDF body").to_vec();
    assert_eq!(served, adapter_pdf);
    assert_filled_document(&served, &original_pdf, &stored_fields, LONG_NAME);

    let legacy_conversation = scenario.conversation("cli", None, Some("legacy-customer"));
    scenario
        .converse(
            LEGACY_SLUG,
            legacy_conversation,
            "I would like to book a visit",
            vec![
                tool_call(
                    NAME_RUN_ACTION,
                    json!({"action": "confirm", "fields": {"address": "Example Street 1"}}),
                ),
                text_reply("Visit agreed."),
            ],
        )
        .await;
    let case = scenario
        .store
        .cases()
        .by_conversation(org_id, legacy_conversation)
        .expect("reads the legacy case")
        .expect("legacy conversation has a case");
    let execution = scenario
        .store
        .executions()
        .from_case(org_id, case.id, 20)
        .expect("reads the legacy executions")
        .into_iter()
        .next()
        .expect("legacy execution");
    assert_eq!(execution.result.as_deref(), Some("Visit scheduled"));
    let stored_legacy = scenario
        .store
        .revisions()
        .list(org_id, legacy_flow.id, None, 50)
        .expect("reads the legacy revisions");
    assert_eq!(stored_legacy.len(), 1);
    assert_eq!(stored_legacy[0].definition_json, legacy_definition);
    assert_eq!(
        stored_legacy[0].source_sha256,
        sha256_of_source(LEGACY_SCRIPT)
    );
    let recompiled = compile(LEGACY_SCRIPT, &Limits::default());
    let recompiled_ir = recompiled.ir().expect("recompiled legacy IR");
    assert_eq!(
        serde_json::to_string(recompiled_ir).expect("recompiled definition JSON"),
        legacy_definition
    );
}
