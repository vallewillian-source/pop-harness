use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{HttpToolRegistry, TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, Message, Request, Script, ToolCall,
};
use poph_server::ServerState;
use poph_server::api::assistant::CHANNEL_OF_ASSISTANT;
use poph_server::api::assistant::CONSOLE_MAP;
use poph_store::{NewConversation, NewDepartment, NewOrg, Page, Store};
use poph_types::config::{
    AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig, HttpToolConfig, HttpToolMethod,
};
use poph_types::{HarnessConfig, OrgId, Secret, StructuredInstructions, ToolConfig, TurnId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_assistant-global";
const CLIENT_MESSAGE_ID: &str = "client-message-1";
const EXTERNAL_ISSUER: &str = "https://auth.example.test";
const EXTERNAL_AUDIENCE: &str = "test-harness";
const EXTERNAL_TENANT: &str = "assistant-tenant";
const HTTP_TOOL_SECRET: &str = "POPH_HTTP_TOOL_TEST";
const HTTP_TOOL_AUTH: &str = "Bearer test-token";
const HTTP_TOOL_NAME: &str = "lookup_order";
const TOOL_CATEGORIES: [&str; 9] = [
    "query",
    "knowledge",
    "products",
    "cart",
    "files",
    "flow",
    "transfer",
    "http",
    "other",
];
const TOOL_STATES: [&str; 4] = ["ok", "failed", "timeout", "cancelled"];

#[derive(Debug, Clone)]
struct SseEvent {
    name: String,
    data: Value,
}

fn events(text: &str) -> Vec<SseEvent> {
    let mut output = Vec::new();
    let mut name: Option<String> = None;
    let mut data = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(name) = name.take() {
                output.push(SseEvent {
                    name,
                    data: serde_json::from_str(&data).unwrap_or(Value::Null),
                });
                data.clear();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            name = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("data:") {
            data.push_str(rest.trim_start());
        }
    }
    output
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
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519");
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

    fn token(&self, subject: &str, roles: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": EXTERNAL_ISSUER,
            "aud": [EXTERNAL_AUDIENCE],
            "sub": subject,
            "org_id": EXTERNAL_TENANT,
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
        issuer: EXTERNAL_ISSUER.to_owned(),
        audience: EXTERNAL_AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
            ("owner".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

fn request_text(request: &Request) -> String {
    let mut text = String::new();
    for message in &request.messages {
        match message {
            poph_core::llm::Message::User(parts) => {
                for part in parts {
                    if let poph_core::llm::Part::Text(excerpt) = part {
                        text.push_str(excerpt);
                        text.push('\n');
                    }
                }
            }
            poph_core::llm::Message::System(instructions) => text.push_str(instructions),
            _ => {}
        }
    }
    text
}

struct Scenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    org: OrgId,
    llm: Arc<FakeProvider>,
    signer: Signer,
    folder: PathBuf,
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

impl Scenario {
    async fn new(label: &str, scripts: Vec<Script>, enabled: bool) -> Self {
        Self::build(
            label,
            scripts,
            enabled,
            false,
            TurnOptions::default(),
            Vec::new(),
        )
        .await
    }

    async fn new_external(label: &str, scripts: Vec<Script>, enabled: bool) -> Self {
        Self::build(
            label,
            scripts,
            enabled,
            true,
            TurnOptions::default(),
            Vec::new(),
        )
        .await
    }

    async fn new_with_tool(
        label: &str,
        scripts: Vec<Script>,
        turn_options: TurnOptions,
        http_tools: Vec<(&str, HttpToolConfig)>,
    ) -> Self {
        Self::build(label, scripts, true, false, turn_options, http_tools).await
    }

    async fn build(
        label: &str,
        scripts: Vec<Script>,
        enabled: bool,
        external: bool,
        turn_options: TurnOptions,
        http_tools: Vec<(&str, HttpToolConfig)>,
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-assistant-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7484;
        if !external {
            config.admin.global_tokens = vec![GlobalTokenConfig {
                label: "assistant-test".to_owned(),
                hash: hash_argon2(TOKEN_GLOBAL),
            }];
        }
        config.assistant.enabled = enabled;
        config.assistant.model = Some("assistant-model".to_owned());
        let signer = Signer::new("key-1");
        if external {
            let jwks = folder.join("jwks.json");
            fs::write(&jwks, signer.jwks_document()).expect("jwks file");
            config.auth.mode = AuthMode::External;
            config.auth.external = external_config(jwks);
        }
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let new_org = NewOrg {
            name: "Assistant Org".to_owned(),
            slug: "assistant-org".to_owned(),
            config_json: "{}".to_owned(),
        };
        let org = if external {
            store
                .orgs()
                .create_with_external_tenant(new_org, Some(EXTERNAL_TENANT.to_owned()))
                .expect("org")
                .id
        } else {
            store.orgs().create(new_org).expect("org").id
        };

        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let mut state = ServerState::new(Arc::clone(&store), config).expect("server state");
        if enabled {
            let provider: Arc<dyn LlmProvider> = fake.clone();
            let http_registry = if http_tools.is_empty() {
                HttpToolRegistry::default()
            } else {
                let configured = BTreeMap::from([(
                    org,
                    http_tools
                        .into_iter()
                        .map(|(name, config)| (name.to_owned(), config))
                        .collect(),
                )]);
                HttpToolRegistry::from_config(&configured, |name| {
                    (name == HTTP_TOOL_SECRET).then(|| Secret::new(HTTP_TOOL_AUTH.to_owned()))
                })
                .expect("HTTP tools")
            };
            let engine = TurnEngine::new(
                Arc::clone(&store),
                ConfigHot::new(
                    Arc::clone(&store),
                    HotConfigOptions::default(),
                    MetricsMemory::own(),
                ),
                Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own())),
                provider,
                turn_options,
                MetricsTurn::own(),
            )
            .with_http_tools(http_registry);
            let engine = Arc::new(engine);
            let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
            let actors = Actors::new(
                processor.clone(),
                ActorOptions::default(),
                MetricsMemory::own(),
            );
            let flow = Flow::new(Arc::clone(&store), actors, FlowOptions::default());
            processor.attach_io(flow.clone());
            state = state
                .with_engine(engine)
                .with_turn(flow, Duration::from_millis(20));
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel::<()>();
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
            store,
            org,
            llm: fake,
            signer,
            folder,
            shutdown: Some(shutdown),
        };
        scenario.wait_boot().await;
        scenario
    }

    async fn wait_boot(&self) {
        let start = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn root(&self) -> String {
        format!("{}/admin/v1/orgs/{}/assistant", self.base, self.org)
    }

    fn other_token(&self) -> String {
        let secret = "other-secret";
        let hash = hash_argon2(secret);
        let token = self
            .store
            .tokens()
            .create(Some(self.org), "other", &hash)
            .expect("org token");
        format!("poph_{}_{}", token.id, secret)
    }

    fn external_token(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, roles)
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.root()));
        request = request.bearer_auth(token);
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("http request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn create_thread(&self, token: &str, title: Option<&str>) -> Value {
        let body = title
            .map(|title| json!({ "title": title }))
            .unwrap_or(json!({}));
        let (status, thread) = self
            .request(Method::POST, "/threads", token, Some(body), None)
            .await;
        assert_eq!(status, StatusCode::CREATED, "{thread}");
        thread
    }

    fn enable_assistant_tools(&self, names: &[&str]) {
        let agent = self
            .store
            .agents()
            .assistant(self.org)
            .expect("assistant query")
            .expect("assistant agent");
        let instructions = self
            .store
            .instructions()
            .get(self.org, agent.id)
            .expect("assistant instructions");
        let mut structured =
            StructuredInstructions::from_tolerant_json(&instructions.structured_json)
                .expect("structured instructions");
        for name in names {
            structured.tools.push(ToolConfig::new(*name));
        }
        self.store
            .instructions()
            .save(
                self.org,
                agent.id,
                instructions.version,
                &structured.to_json(),
                &instructions.markdown,
                false,
            )
            .expect("save assistant tools");
    }

    async fn send_message(&self, token: &str, thread: &str, text: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/threads/{thread}/messages", self.root()))
            .bearer_auth(token)
            .json(&json!({ "text": text, "client_message_id": CLIENT_MESSAGE_ID }))
            .send()
            .await
            .expect("send message")
    }
}

fn http_tool_config(url: &str, timeout_ms: u64) -> HttpToolConfig {
    HttpToolConfig {
        url: url.to_owned(),
        method: HttpToolMethod::Post,
        timeout_ms,
        authorization_env: HTTP_TOOL_SECRET.to_owned(),
        description: "Looks up an order.".to_owned(),
        parameters: json!({ "type": "object", "properties": {} }),
        response_fields: BTreeMap::from([("ok".to_owned(), "/ok".to_owned())]),
        terminal: false,
    }
}

async fn spawn_delayed_http_backend(delay: Duration) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("backend listener");
    let address = listener.local_addr().expect("backend address");
    let app = Router::new().route(
        "/orders",
        post(move || async move {
            tokio::time::sleep(delay).await;
            Json(json!({ "ok": "done" }))
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{address}/orders")
}

fn assert_tool_pairs(parsed: &[SseEvent]) -> Vec<(String, String, String)> {
    let mut open: BTreeMap<String, String> = BTreeMap::new();
    let mut pairs = Vec::new();
    for event in parsed {
        match event.name.as_str() {
            "tool.start" => {
                let data = event.data.as_object().expect("tool.start object");
                assert_eq!(data.len(), 2, "tool.start keys: {}", event.data);
                assert!(data.contains_key("id") && data.contains_key("tool"));
                let id = data["id"].as_str().expect("tool.start id").to_owned();
                let tool = data["tool"].as_str().expect("tool.start tool").to_owned();
                assert!(TOOL_CATEGORIES.contains(&tool.as_str()), "category: {tool}");
                assert!(
                    id.strip_prefix("tool-").is_some_and(|rest| {
                        !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
                    }),
                    "opaque id: {id}"
                );
                assert!(open.insert(id.clone(), tool).is_none(), "duplicate id {id}");
            }
            "tool.end" => {
                let data = event.data.as_object().expect("tool.end object");
                assert_eq!(data.len(), 3, "tool.end keys: {}", event.data);
                assert!(
                    data.contains_key("id")
                        && data.contains_key("tool")
                        && data.contains_key("state")
                );
                let id = data["id"].as_str().expect("tool.end id").to_owned();
                let tool = data["tool"].as_str().expect("tool.end tool").to_owned();
                let state = data["state"].as_str().expect("tool.end state").to_owned();
                assert!(TOOL_CATEGORIES.contains(&tool.as_str()), "category: {tool}");
                assert!(TOOL_STATES.contains(&state.as_str()), "state: {state}");
                let started = open
                    .remove(&id)
                    .unwrap_or_else(|| panic!("tool.end without tool.start: {}", event.data));
                assert_eq!(started.as_str(), tool.as_str());
                pairs.push((id, tool, state));
            }
            "message.end" | "error" => {
                assert!(open.is_empty(), "open tools at {}: {:?}", event.name, open);
            }
            _ => {}
        }
    }
    assert!(open.is_empty(), "open tools at end of stream: {:?}", open);
    pairs
}

fn event_names(parsed: &[SseEvent]) -> Vec<&str> {
    parsed.iter().map(|event| event.name.as_str()).collect()
}

#[tokio::test]
async fn disabled_assistant_answers_404_on_every_route() {
    let c = Scenario::new("disabled", Vec::new(), false).await;
    let thread = uuid::Uuid::now_v7().to_string();
    let turn = uuid::Uuid::now_v7().to_string();
    let cases = vec![
        (Method::GET, "/threads".to_owned(), None),
        (Method::POST, "/threads".to_owned(), Some(json!({}))),
        (Method::GET, format!("/threads/{thread}"), None),
        (
            Method::PATCH,
            format!("/threads/{thread}"),
            Some(json!({ "title": "Renamed" })),
        ),
        (Method::DELETE, format!("/threads/{thread}"), None),
        (
            Method::POST,
            format!("/threads/{thread}/messages"),
            Some(json!({ "text": "hello", "client_message_id": CLIENT_MESSAGE_ID })),
        ),
        (Method::POST, format!("/turns/{turn}/cancel"), None),
        (
            Method::POST,
            format!("/turns/{turn}/ui-results"),
            Some(json!({ "call_id": "call-1", "outcome": "ok" })),
        ),
    ];
    for (method, path, body) in cases {
        let (status, error) = c.request(method, &path, TOKEN_GLOBAL, body, Some(1)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {error}");
        assert_eq!(error["code"], "not_found", "{path}: {error}");
    }
}

#[tokio::test]
async fn thread_lifecycle_is_private_to_the_caller() {
    let c = Scenario::new("lifecycle", Vec::new(), true).await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("First thread")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    assert_eq!(thread["title"], "First thread");
    assert_eq!(thread["status"], "open");
    assert_eq!(thread["version"], 1);
    assert!(thread["created_at"].is_number());
    assert!(thread["conversation_id"].is_string());

    let (status, page) = c
        .request(Method::GET, "/threads", TOKEN_GLOBAL, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id);

    let other = c.other_token();
    let hidden = c.create_thread(&other, Some("Other user")).await;
    let hidden_id = hidden["id"].as_str().expect("hidden id").to_owned();
    let (status, error) = c
        .request(
            Method::GET,
            &format!("/threads/{hidden_id}"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");

    let (status, page) = c
        .request(Method::GET, "/threads", TOKEN_GLOBAL, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id);

    let (status, renamed) = c
        .request(
            Method::PATCH,
            &format!("/threads/{id}"),
            TOKEN_GLOBAL,
            Some(json!({ "title": "Renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["title"], "Renamed");
    assert_eq!(renamed["version"], 2);

    let (status, old) = c
        .request(
            Method::PATCH,
            &format!("/threads/{id}"),
            TOKEN_GLOBAL,
            Some(json!({ "title": "Outdated" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED, "{old}");

    let (status, archived) = c
        .request(
            Method::PATCH,
            &format!("/threads/{id}"),
            TOKEN_GLOBAL,
            Some(json!({ "status": "archived" })),
            Some(2),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{archived}");
    assert_eq!(archived["status"], "archived");
    assert_eq!(archived["version"], 3);

    let (status, removed) = c
        .request(
            Method::DELETE,
            &format!("/threads/{id}"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(removed["removed"], true);
    let (status, _) = c
        .request(
            Method::GET,
            &format!("/threads/{id}"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

fn answer_script() -> Vec<Script> {
    vec![Script::Events(vec![
        LlmEvent::Text("The console is ".into()),
        LlmEvent::Text("on the agents screen.".into()),
        LlmEvent::End(FinishReason::Completed),
    ])]
}

fn query_script(prefix: &str, resources: &[&str]) -> Script {
    let mut events: Vec<LlmEvent> = resources
        .iter()
        .map(|resource| {
            LlmEvent::Tool(ToolCall {
                id: format!("{prefix}-{resource}"),
                name: "query".to_owned(),
                arguments: json!({ "resource": resource }),
            })
        })
        .collect();
    events.push(LlmEvent::End(FinishReason::ToolCalls));
    Script::Events(events)
}

fn done_script(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn tool_outputs(requests: &[Request]) -> BTreeMap<String, String> {
    let mut output = BTreeMap::new();
    for request in requests {
        for message in &request.messages {
            if let Message::TransitionOutcome { id, content } = message {
                output.insert(id.clone(), content.clone());
            }
        }
    }
    output
}

#[tokio::test]
async fn stream_emits_start_text_and_end_and_hides_the_assistant_agent() {
    let c = Scenario::new("stream", answer_script(), true).await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Stream")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let conversation = thread["conversation_id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let response = c.send_message(TOKEN_GLOBAL, &id, "where am I?").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream")),
        "content-type of the stream"
    );
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    let names: Vec<&str> = parsed.iter().map(|event| event.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "message.start",
            "message.text",
            "message.text",
            "message.end"
        ],
        "events: {body}"
    );
    assert_eq!(parsed[0].data["thread_id"], id);
    assert!(parsed[0].data["turn_id"].is_string());
    assert!(parsed[0].data["message_id"].is_string());
    assert_eq!(parsed[1].data["delta"], "The console is ");
    assert_eq!(parsed[2].data["delta"], "on the agents screen.");
    assert_eq!(parsed[3].data["state"], "done");
    assert_eq!(parsed[3].data["tokens"]["output"].as_u64(), Some(0));
    assert_eq!(parsed[3].data["timings"]["tool_rounds"], 0);
    assert_eq!(parsed[3].data["resources"], json!([]));

    let prompt = request_text(&c.llm.received()[0]);
    assert!(
        prompt.contains(CONSOLE_MAP),
        "the static console map is missing from the prompt"
    );
    assert!(prompt.contains("where am I?"));

    let stored = c
        .store
        .conversations()
        .get(c.org, conversation.parse().expect("conversation id"))
        .expect("conversation");
    assert_eq!(stored.channel, CHANNEL_OF_ASSISTANT);
    let agent = c
        .store
        .agents()
        .assistant(c.org)
        .expect("assistant query")
        .expect("assistant agent");
    assert_eq!(agent.kind, "assistant");
    assert_eq!(stored.agent_id, agent.id);

    let agents = c
        .client
        .get(format!("{}/admin/v1/orgs/{}/agents", c.base, c.org))
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("agents")
        .json::<Value>()
        .await
        .expect("agents json");
    for listed in agents["items"].as_array().expect("agents") {
        assert_eq!(listed["kind"], "customer", "{listed}");
    }
    assert!(
        agents["items"]
            .as_array()
            .expect("agents")
            .iter()
            .all(|listed| listed["id"] != agent.id.to_string()),
        "the assistant agent must stay out of GET /agents"
    );

    let turn: TurnId = parsed[3].data["turn_id"]
        .as_str()
        .expect("turn id")
        .parse()
        .expect("turn id parse");
    assert_eq!(
        c.store
            .assistant()
            .turn_bucket(c.org, turn)
            .expect("bucket"),
        Some("assistant".to_owned())
    );
}

#[tokio::test]
async fn a_thread_answers_after_its_conversation_is_closed() {
    let c = Scenario::new("closed-conversation", vec![done_script("still here")], true).await;
    let thread = c
        .create_thread(TOKEN_GLOBAL, Some("Closed conversation"))
        .await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let conversation_id = thread["conversation_id"]
        .as_str()
        .expect("conversation id")
        .parse::<poph_types::ConversationId>()
        .expect("conversation id parse");
    let conversation = c
        .store
        .conversations()
        .get(c.org, conversation_id)
        .expect("conversation");
    let closed = c
        .store
        .conversations()
        .close_audited(
            c.org,
            conversation_id,
            conversation.version,
            "user:assistant-test".to_owned(),
        )
        .expect("close conversation");
    assert_eq!(closed.status, poph_store::ConversationStatus::Closed);

    let response = c.send_message(TOKEN_GLOBAL, &id, "are you there?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    let end = parsed
        .iter()
        .find(|event| event.name == "message.end")
        .expect("message.end");
    assert_eq!(end.data["state"], "done", "{body}");
    assert!(
        parsed
            .iter()
            .any(|event| event.name == "message.text" && event.data["delta"] == "still here"),
        "{body}"
    );
}

#[tokio::test]
async fn message_end_carries_the_resources_the_query_returned() {
    let c = Scenario::new(
        "resources",
        vec![
            query_script("resources", &["departments"]),
            done_script("Here they are."),
        ],
        true,
    )
    .await;
    let department = c
        .store
        .departments()
        .create(
            c.org,
            NewDepartment {
                name: "Support".to_owned(),
                description: "After sales".to_owned(),
            },
        )
        .expect("department")
        .id;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Resources")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();

    let response = c
        .send_message(TOKEN_GLOBAL, &id, "show the departments")
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    let end = parsed
        .iter()
        .find(|event| event.name == "message.end")
        .expect("message.end");
    let resources = end.data["resources"].as_array().expect("resources array");
    assert_eq!(resources.len(), 1, "{body}");
    assert_eq!(resources[0]["kind"], "department");
    assert_eq!(resources[0]["ref"], department.to_string());
    assert_eq!(resources[0]["title"], "Support");
    assert_eq!(resources[0]["subtitle"], "active · After sales");
}

#[tokio::test]
async fn a_ui_act_turn_emits_ui_request_and_ends_done_after_the_result() {
    let ui_act = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "call-1".to_owned(),
            name: "ui_act".to_owned(),
            arguments: json!({
                "actions": [
                    {"type": "fill", "id": "name", "value": "Bia"},
                    {"type": "click", "id": "save"}
                ]
            }),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let c = Scenario::new(
        "ui-request",
        vec![ui_act, done_script("The form is filled.")],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("UI request")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();

    let response = c.send_message(TOKEN_GLOBAL, &id, "fill the name").await;
    assert_eq!(response.status(), StatusCode::OK);
    use futures::StreamExt;
    let mut stream = response.bytes_stream();
    let mut received = String::new();
    let start = Instant::now();
    while !events(&received)
        .iter()
        .any(|event| event.name == "ui.request")
    {
        let chunk = tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("the stream opens")
            .expect("the SSE emits")
            .expect("SSE bytes");
        received.push_str(&String::from_utf8_lossy(&chunk));
        assert!(start.elapsed() < Duration::from_secs(10), "SSE: {received}");
    }
    let parsed = events(&received);
    let turn_id = parsed
        .iter()
        .find(|event| event.name == "message.start")
        .and_then(|event| event.data["turn_id"].as_str())
        .expect("turn id in message.start")
        .to_owned();
    let request = parsed
        .iter()
        .find(|event| event.name == "ui.request")
        .expect("ui.request");
    let call_id = request.data["call_id"]
        .as_str()
        .expect("call id in ui.request")
        .to_owned();
    assert_eq!(
        request.data["actions"],
        json!([
            {"type": "fill", "id": "name", "value": "Bia"},
            {"type": "click", "id": "save"}
        ])
    );

    let (status, item) = c
        .request(
            Method::POST,
            &format!("/threads/{id}/tray"),
            TOKEN_GLOBAL,
            Some(json!({
                "kind": "ui",
                "summary": "Fill the name",
                "risk": "R1",
                "affordance_id": "save",
                "turn_id": turn_id,
            })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{item}");

    let (status, result) = c
        .request(
            Method::POST,
            &format!("/turns/{turn_id}/ui-results"),
            TOKEN_GLOBAL,
            Some(json!({
                "call_id": call_id,
                "outcome": "ok",
                "snapshot_diff": "~ f name text \"Bia\" (3c)",
            })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");

    let deadline = Instant::now();
    while !events(&received)
        .iter()
        .any(|event| event.name == "message.end")
    {
        match tokio::time::timeout(Duration::from_secs(10), stream.next()).await {
            Ok(Some(Ok(chunk))) => received.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(None) | Ok(Some(Err(_))) => break,
            Err(_) => panic!("the stream did not end: {received}"),
        }
        assert!(
            deadline.elapsed() < Duration::from_secs(15),
            "SSE: {received}"
        );
    }
    let parsed = events(&received);
    let end = parsed
        .iter()
        .find(|event| event.name == "message.end")
        .expect("message.end after the result");
    assert_eq!(end.data["state"], "done");
    assert_eq!(
        parsed.last().map(|event| event.name.as_str()),
        Some("message.end")
    );
    let tray = parsed
        .iter()
        .find(|event| event.name == "tray.update")
        .expect("tray.update for the item created during the turn");
    assert_eq!(tray.data["thread_id"], id);
    assert_eq!(
        tray.data["items"][0]["summary"],
        Value::String("Fill the name".to_owned())
    );
}

#[tokio::test]
async fn a_turn_that_calls_a_failing_tool_ends_with_message_end_failed() {
    let failing_tool = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "query-1".to_owned(),
            name: "query".to_owned(),
            arguments: json!({"resource": "not-a-resource"}),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let c = Scenario::new(
        "tool-failure",
        vec![
            failing_tool,
            Script::Failure(LlmError::Rejected {
                status: 503,
                message: "provider down".to_owned(),
            }),
        ],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Failure")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();

    let response = c.send_message(TOKEN_GLOBAL, &id, "look it up").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        parsed.first().map(|event| event.name.as_str()),
        Some("message.start")
    );
    assert_eq!(
        parsed.last().map(|event| event.name.as_str()),
        Some("message.end")
    );
    let end = parsed.last().expect("message.end");
    assert_eq!(end.data["state"], "failed");
    assert!(
        end.data["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty()),
        "{}",
        end.data
    );
    assert!(
        parsed.iter().all(|event| event.name != "error"),
        "a turn that opened must end with message.end: {body}"
    );
}

#[tokio::test]
async fn cancel_stops_the_stream_and_a_running_turn_answers_409() {
    let c = Scenario::new(
        "cancel",
        vec![Script::Pending {
            events: vec![LlmEvent::Text("partial ".into())],
            after: Duration::from_secs(30),
            error: poph_core::llm::LlmError::TimedOut { seconds: 30 },
        }],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, None).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    assert_eq!(thread["title"], "New conversation");

    let response = c.send_message(TOKEN_GLOBAL, &id, "start").await;
    assert_eq!(response.status(), StatusCode::OK);
    use futures::StreamExt;
    let mut stream = response.bytes_stream();
    let mut received = String::new();
    let start = Instant::now();
    while !received.contains("message.text") {
        let chunk = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("the stream opens")
            .expect("the SSE emits")
            .expect("SSE bytes");
        received.push_str(&String::from_utf8_lossy(&chunk));
        assert!(start.elapsed() < Duration::from_secs(10), "SSE: {received}");
    }
    let parsed = events(&received);
    let turn_id = parsed
        .iter()
        .find(|event| event.name == "message.start")
        .and_then(|event| event.data["turn_id"].as_str())
        .expect("turn id in message.start")
        .to_owned();

    let second = c.send_message(TOKEN_GLOBAL, &id, "again").await;
    assert_eq!(second.status(), StatusCode::CONFLICT);
    let conflict: Value = second.json().await.expect("conflict body");
    assert_eq!(conflict["code"], "turn_in_progress");

    let (status, cancelled) = c
        .request(
            Method::POST,
            &format!("/turns/{turn_id}/cancel"),
            TOKEN_GLOBAL,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{cancelled}");
    assert_eq!(cancelled["state"], "cancelled");

    let mut tail = String::new();
    let deadline = Instant::now();
    while !tail.contains("message.end") {
        let next = tokio::time::timeout(Duration::from_secs(10), stream.next()).await;
        match next {
            Ok(Some(Ok(chunk))) => tail.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(None) | Ok(Some(Err(_))) => break,
            Err(_) => panic!("the cancelled stream did not end: {tail}"),
        }
        assert!(deadline.elapsed() < Duration::from_secs(15), "SSE: {tail}");
    }
    let tail_events = events(&tail);
    let end = tail_events
        .iter()
        .find(|event| event.name == "message.end")
        .expect("message.end after cancel");
    assert_eq!(end.data["state"], "failed");
    assert_eq!(end.data["reason"], "cancelled");
    assert_eq!(
        tail_events.last().map(|event| event.name.as_str()),
        Some("message.end")
    );
}

#[tokio::test]
async fn an_admin_jwt_reaches_the_administration_resources_and_never_another_thread() {
    let c = Scenario::new_external(
        "caller-admin",
        vec![
            query_script("admin", &["usage", "members", "conversations", "queue"]),
            done_script("done"),
        ],
        true,
    )
    .await;
    let admin = c.external_token("usr_admin", &["admin"]);
    let other = c.external_token("usr_other", &["viewer"]);
    let other_thread = c.create_thread(&other, Some("Other user")).await;
    let other_id = other_thread["id"]
        .as_str()
        .expect("other thread id")
        .to_owned();

    let thread = c.create_thread(&admin, Some("Admin")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c.send_message(&admin, &id, "what is happening?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("message.end"), "{body}");

    let outputs = tool_outputs(&c.llm.received());
    let usage = outputs.get("admin-usage").expect("usage result");
    assert!(usage.starts_with("usage:total"), "{usage}");
    let members = outputs.get("admin-members").expect("members result");
    assert_eq!(members, "no rows for members");
    assert!(
        !outputs
            .get("admin-conversations")
            .expect("conversations result")
            .contains("requires the admin level")
    );
    assert!(
        !outputs
            .get("admin-queue")
            .expect("queue result")
            .contains("requires the admin level")
    );

    let (status, error) = c
        .request(
            Method::GET,
            &format!("/threads/{other_id}"),
            &admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");

    let records = c
        .store
        .audit()
        .list(c.org, Page::default())
        .expect("audit records");
    assert!(
        records.iter().any(|record| {
            record.action == "assistant_message"
                && record.actor_id.as_deref() == Some("user:usr_admin")
        }),
        "the message audit does not carry the JWT actor: {records:?}"
    );
}

#[tokio::test]
async fn a_read_jwt_is_refused_the_administration_resources_and_still_reads_the_console() {
    let c = Scenario::new_external(
        "caller-read",
        vec![
            query_script("read", &["usage", "members", "conversations", "queue"]),
            done_script("done"),
        ],
        true,
    )
    .await;
    let reader = c.external_token("usr_reader", &["viewer"]);
    let thread = c.create_thread(&reader, Some("Reader")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();

    let agent = c
        .store
        .agents()
        .assistant(c.org)
        .expect("assistant query")
        .expect("assistant agent");
    let conversation = c
        .store
        .conversations()
        .create(
            c.org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999999999".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation");

    let response = c.send_message(&reader, &id, "what can I see?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("message.end"), "{body}");

    let outputs = tool_outputs(&c.llm.received());
    for resource in ["usage", "members"] {
        let output = outputs
            .get(&format!("read-{resource}"))
            .unwrap_or_else(|| panic!("{resource} result"));
        assert!(
            output.contains("requires the admin level"),
            "{resource}: {output}"
        );
    }
    let conversations = outputs
        .get("read-conversations")
        .expect("conversations result");
    assert!(
        conversations.contains(&format!("conv:{}", conversation.id)),
        "{conversations}"
    );
    let queue = outputs.get("read-queue").expect("queue result");
    assert!(!queue.contains("requires the admin level"), "{queue}");
}

#[tokio::test]
async fn tool_events_report_a_successful_query_without_conversation_data() {
    let c = Scenario::new(
        "tool-ok",
        vec![
            Script::Events(vec![
                LlmEvent::Tool(ToolCall {
                    id: "call-secret-7812".to_owned(),
                    name: "query".to_owned(),
                    arguments: json!({
                        "resource": "departments",
                        "filter": { "search": "secret-customer-name" }
                    }),
                }),
                LlmEvent::End(FinishReason::ToolCalls),
            ]),
            done_script("Here they are."),
        ],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Tool ok")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c
        .send_message(TOKEN_GLOBAL, &id, "find secret-customer-name")
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        event_names(&parsed),
        vec![
            "message.start",
            "tool.start",
            "tool.end",
            "message.text",
            "message.end"
        ],
        "events: {body}"
    );
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(
        pairs,
        vec![("tool-1".to_owned(), "query".to_owned(), "ok".to_owned())]
    );
    let tool_events: Vec<&SseEvent> = parsed
        .iter()
        .filter(|event| event.name == "tool.start" || event.name == "tool.end")
        .collect();
    assert_eq!(tool_events.len(), 2);
    for event in tool_events {
        let text = event.data.to_string();
        for forbidden in [
            "secret",
            "departments",
            "call-secret-7812",
            "arguments",
            "result",
            "error",
        ] {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
    let end = parsed.last().expect("message.end");
    assert_eq!(end.data["state"], "done");
}

#[tokio::test]
async fn tool_events_report_a_failed_tool() {
    let c = Scenario::new(
        "tool-fail",
        vec![
            Script::Events(vec![
                LlmEvent::Tool(ToolCall {
                    id: "call-fail-1".to_owned(),
                    name: "query".to_owned(),
                    arguments: json!({ "resource": "not-a-resource" }),
                }),
                LlmEvent::End(FinishReason::ToolCalls),
            ]),
            done_script("I could not read that."),
        ],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Tool fail")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c.send_message(TOKEN_GLOBAL, &id, "read it").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        event_names(&parsed),
        vec![
            "message.start",
            "tool.start",
            "tool.end",
            "message.text",
            "message.end"
        ],
        "events: {body}"
    );
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(
        pairs,
        vec![("tool-1".to_owned(), "query".to_owned(), "failed".to_owned())]
    );
    for event in parsed
        .iter()
        .filter(|event| event.name == "tool.start" || event.name == "tool.end")
    {
        let text = event.data.to_string();
        assert!(!text.contains("not-a-resource"), "{text}");
        assert!(!text.contains("unknown"), "{text}");
        assert!(!text.contains("error"), "{text}");
    }
    let end = parsed.last().expect("message.end");
    assert_eq!(end.data["state"], "done");
}

#[tokio::test]
async fn tool_events_report_a_timeout_from_a_http_tool() {
    let url = spawn_delayed_http_backend(Duration::from_millis(400)).await;
    let c = Scenario::new_with_tool(
        "tool-timeout",
        vec![
            Script::Events(vec![
                LlmEvent::Tool(ToolCall {
                    id: "call-http-1".to_owned(),
                    name: HTTP_TOOL_NAME.to_owned(),
                    arguments: json!({ "order": "secret-order-99" }),
                }),
                LlmEvent::End(FinishReason::ToolCalls),
            ]),
            done_script("The service timed out."),
        ],
        TurnOptions::default(),
        vec![(HTTP_TOOL_NAME, http_tool_config(&url, 80))],
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Tool timeout")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    c.enable_assistant_tools(&[HTTP_TOOL_NAME]);
    let response = c.send_message(TOKEN_GLOBAL, &id, "look up the order").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        event_names(&parsed),
        vec![
            "message.start",
            "tool.start",
            "tool.end",
            "message.text",
            "message.end"
        ],
        "events: {body}"
    );
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(
        pairs,
        vec![("tool-1".to_owned(), "http".to_owned(), "timeout".to_owned())]
    );
    for event in parsed
        .iter()
        .filter(|event| event.name == "tool.start" || event.name == "tool.end")
    {
        let text = event.data.to_string();
        for forbidden in [
            HTTP_TOOL_NAME,
            "http_tool_timeout",
            "secret-order-99",
            url.as_str(),
            "authorization",
        ] {
            assert!(!text.contains(forbidden), "{forbidden} in {text}");
        }
    }
    let end = parsed.last().expect("message.end");
    assert_eq!(end.data["state"], "done");
}

#[tokio::test]
async fn tool_events_close_with_cancelled_when_the_turn_stops_mid_tool() {
    let url = spawn_delayed_http_backend(Duration::from_millis(600)).await;
    let options = TurnOptions {
        turn_timeout: Duration::from_millis(150),
        ..TurnOptions::default()
    };
    let c = Scenario::new_with_tool(
        "tool-interrupt",
        vec![Script::Events(vec![
            LlmEvent::Tool(ToolCall {
                id: "call-mid-1".to_owned(),
                name: HTTP_TOOL_NAME.to_owned(),
                arguments: json!({ "order": "123" }),
            }),
            LlmEvent::End(FinishReason::ToolCalls),
        ])],
        options,
        vec![(HTTP_TOOL_NAME, http_tool_config(&url, 5_000))],
    )
    .await;
    let thread = c
        .create_thread(TOKEN_GLOBAL, Some("Tool interruption"))
        .await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    c.enable_assistant_tools(&[HTTP_TOOL_NAME]);
    let response = c.send_message(TOKEN_GLOBAL, &id, "look up the order").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        event_names(&parsed),
        vec!["message.start", "tool.start", "tool.end", "message.end"],
        "events: {body}"
    );
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(
        pairs,
        vec![(
            "tool-1".to_owned(),
            "http".to_owned(),
            "cancelled".to_owned()
        )]
    );
    let end = parsed.last().expect("message.end");
    assert_eq!(end.data["state"], "failed");
    assert!(
        end.data["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty()),
        "{}",
        end.data
    );
    assert!(
        parsed.iter().all(|event| event.name != "error"),
        "a turn that opened must end with message.end: {body}"
    );
}

#[tokio::test]
async fn tool_events_pair_several_tools_in_order() {
    let first = Script::Events(vec![
        LlmEvent::Text("First. ".to_owned()),
        LlmEvent::Tool(ToolCall {
            id: "first-1".to_owned(),
            name: "query".to_owned(),
            arguments: json!({ "resource": "departments" }),
        }),
        LlmEvent::Tool(ToolCall {
            id: "first-2".to_owned(),
            name: "query".to_owned(),
            arguments: json!({ "resource": "conversations" }),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let second = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "second-3".to_owned(),
            name: "query".to_owned(),
            arguments: json!({ "resource": "queue" }),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let c = Scenario::new(
        "tool-many",
        vec![first, second, done_script("All set.")],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Tool order")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c
        .send_message(TOKEN_GLOBAL, &id, "check three things")
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    assert_eq!(
        event_names(&parsed),
        vec![
            "message.start",
            "message.text",
            "tool.start",
            "tool.end",
            "tool.start",
            "tool.end",
            "tool.start",
            "tool.end",
            "message.text",
            "message.end"
        ],
        "events: {body}"
    );
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(
        pairs,
        vec![
            ("tool-1".to_owned(), "query".to_owned(), "ok".to_owned()),
            ("tool-2".to_owned(), "query".to_owned(), "ok".to_owned()),
            ("tool-3".to_owned(), "query".to_owned(), "ok".to_owned()),
        ]
    );
    assert_eq!(parsed[1].data["delta"], "First. ");
    assert_eq!(parsed[8].data["delta"], "All set.");
}

#[tokio::test]
async fn refusals_before_execution_emit_no_tool_events() {
    let mut events_script = Vec::new();
    for index in 0..11 {
        events_script.push(LlmEvent::Tool(ToolCall {
            id: format!("refused-{index}"),
            name: "query".to_owned(),
            arguments: json!({ "resource": "departments" }),
        }));
    }
    events_script.push(LlmEvent::End(FinishReason::ToolCalls));
    let c = Scenario::new(
        "tool-limit",
        vec![Script::Events(events_script), done_script("Ten ran.")],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Tool limit")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c.send_message(TOKEN_GLOBAL, &id, "check many").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    let parsed = events(&body);
    let pairs = assert_tool_pairs(&parsed);
    assert_eq!(pairs.len(), 10, "events: {body}");
    let expected: Vec<String> = (1..=10).map(|index| format!("tool-{index}")).collect();
    assert_eq!(
        pairs
            .iter()
            .map(|(id, tool, state)| (id.as_str(), tool.as_str(), state.as_str()))
            .collect::<Vec<_>>(),
        expected
            .iter()
            .map(|id| (id.as_str(), "query", "ok"))
            .collect::<Vec<_>>()
    );
    let outputs = tool_outputs(&c.llm.received());
    let refused = outputs
        .get("refused-10")
        .expect("the eleventh call is refused");
    assert!(refused.starts_with("error: "), "{refused}");
    assert_eq!(
        parsed.last().map(|event| event.name.as_str()),
        Some("message.end")
    );
    assert_eq!(parsed.last().expect("message.end").data["state"], "done");
}

#[tokio::test]
async fn client_tools_emit_no_tool_events() {
    let ui_act = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "ui-call-1".to_owned(),
            name: "ui_act".to_owned(),
            arguments: json!({ "actions": [{ "type": "focus", "id": "name" }] }),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let c = Scenario::new(
        "client-no-tool",
        vec![ui_act, done_script("Focused.")],
        true,
    )
    .await;
    let thread = c.create_thread(TOKEN_GLOBAL, Some("Client tool")).await;
    let id = thread["id"].as_str().expect("thread id").to_owned();
    let response = c.send_message(TOKEN_GLOBAL, &id, "focus the name").await;
    assert_eq!(response.status(), StatusCode::OK);
    use futures::StreamExt;
    let mut stream = response.bytes_stream();
    let mut received = String::new();
    let start = Instant::now();
    while !events(&received)
        .iter()
        .any(|event| event.name == "ui.request")
    {
        let chunk = tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("the stream opens")
            .expect("the SSE emits")
            .expect("SSE bytes");
        received.push_str(&String::from_utf8_lossy(&chunk));
        assert!(start.elapsed() < Duration::from_secs(10), "SSE: {received}");
    }
    let parsed = events(&received);
    let turn_id = parsed
        .iter()
        .find(|event| event.name == "message.start")
        .and_then(|event| event.data["turn_id"].as_str())
        .expect("turn id in message.start")
        .to_owned();
    let call_id = parsed
        .iter()
        .find(|event| event.name == "ui.request")
        .and_then(|event| event.data["call_id"].as_str())
        .expect("call id in ui.request")
        .to_owned();
    let (status, result) = c
        .request(
            Method::POST,
            &format!("/turns/{turn_id}/ui-results"),
            TOKEN_GLOBAL,
            Some(json!({ "call_id": call_id, "outcome": "ok" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let deadline = Instant::now();
    while !events(&received)
        .iter()
        .any(|event| event.name == "message.end")
    {
        match tokio::time::timeout(Duration::from_secs(10), stream.next()).await {
            Ok(Some(Ok(chunk))) => received.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(None) | Ok(Some(Err(_))) => break,
            Err(_) => panic!("the stream did not end: {received}"),
        }
        assert!(
            deadline.elapsed() < Duration::from_secs(15),
            "SSE: {received}"
        );
    }
    let parsed = events(&received);
    assert!(
        parsed
            .iter()
            .all(|event| event.name != "tool.start" && event.name != "tool.end"),
        "client tools must not emit tool events: {received}"
    );
    assert!(parsed.iter().any(|event| event.name == "ui.request"));
    assert_eq!(
        parsed.last().map(|event| event.name.as_str()),
        Some("message.end")
    );
    assert_eq!(parsed.last().expect("message.end").data["state"], "done");
    assert!(assert_tool_pairs(&parsed).is_empty());
}

#[tokio::test]
async fn pop_bot_uses_the_real_person_and_hides_other_peoples_personal_conversations() {
    let c = Scenario::new_external(
        "personal-scope",
        vec![
            query_script("bruno", &["conversations", "cases"]),
            done_script("done"),
            query_script("ana", &["conversations", "cases"]),
            done_script("done"),
        ],
        true,
    )
    .await;
    let bruno = c.external_token("bruno", &["admin"]);
    let ana = c.external_token("ana", &["admin"]);
    let bruno_thread = c.create_thread(&bruno, Some("Bruno")).await;
    let bruno_id = bruno_thread["id"].as_str().expect("thread id").to_owned();
    let ana_thread = c.create_thread(&ana, Some("Ana")).await;
    let ana_id = ana_thread["id"].as_str().expect("thread id").to_owned();
    let agent = c
        .store
        .agents()
        .assistant(c.org)
        .expect("assistant query")
        .expect("assistant agent");
    let company = c
        .store
        .conversations()
        .create(
            c.org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511911111111".to_owned()),
                target_department: None,
            },
        )
        .expect("company conversation");
    let personal = c
        .store
        .conversations()
        .create(
            c.org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511922222222".to_owned()),
                target_department: None,
            },
        )
        .expect("personal conversation");
    c.store
        .conversations()
        .set_customer_name(c.org, company.id, "COMPANY-NAME")
        .expect("company name");
    c.store
        .conversations()
        .set_customer_name(c.org, personal.id, "ANA-PRIVATE-NAME")
        .expect("personal name");
    rusqlite::Connection::open(c.store.harness_path())
        .expect("opens database")
        .execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params!["user:ana", personal.id.to_string()],
        )
        .expect("sets the personal owner");
    let personal_case = c
        .store
        .cases()
        .by_conversation(c.org, personal.id)
        .expect("case query")
        .expect("personal case");

    let response = c.send_message(&bruno, &bruno_id, "what do I see?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("message.end"), "{body}");

    let response = c.send_message(&ana, &ana_id, "what do I see?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("message.end"), "{body}");

    let outputs = tool_outputs(&c.llm.received());
    let bruno_conversations = outputs
        .get("bruno-conversations")
        .expect("bruno conversations");
    assert!(
        bruno_conversations.contains(&company.id.to_string()),
        "{bruno_conversations}"
    );
    assert!(
        !bruno_conversations.contains(&personal.id.to_string()),
        "{bruno_conversations}"
    );
    assert!(
        !bruno_conversations.contains("ANA-PRIVAT"),
        "{bruno_conversations}"
    );
    let bruno_cases = outputs.get("bruno-cases").expect("bruno cases");
    assert!(
        !bruno_cases.contains(&personal_case.id.to_string()),
        "{bruno_cases}"
    );
    assert!(!bruno_cases.contains("551192222222"), "{bruno_cases}");

    let ana_conversations = outputs.get("ana-conversations").expect("ana conversations");
    assert!(
        ana_conversations.contains(&personal.id.to_string()),
        "{ana_conversations}"
    );
    assert!(
        ana_conversations.contains("ANA-PRIVAT"),
        "{ana_conversations}"
    );
    let ana_cases = outputs.get("ana-cases").expect("ana cases");
    assert!(
        ana_cases.contains(&personal_case.id.to_string()),
        "{ana_cases}"
    );
}
