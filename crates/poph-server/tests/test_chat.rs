use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{DefaultRegistry, ToolRegistry, TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Request, Script};
use poph_files::FileConfig;
use poph_server::ServerState;
use poph_server::api::test_chat::CHANNEL_OF_TEST;
use poph_store::{
    ConversationStatus, Direction, NewAgent, NewOrg, Page, Store, TurnFinalization, TurnState,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{
    ConversationId, FileId, HarnessConfig, OrgId, StructuredInstructions, ToolConfig,
};
use rand_core::OsRng;
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-hr22";
const RESPONSE_TEXT: &str = "The deadline is 5 business days.";

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash argon2")
        .to_string()
}

const EXTRACTOR: &str = "#!/bin/sh\ncat >/dev/null\nprintf '%s\\n' '{\"ok\":true,\"text\":\"POLITICA INTERNA: nunca prometa entrega em 24 horas\",\"caracteres\":54}'\n";

fn fake_extractor(folder: &Path) -> PathBuf {
    let path = folder.join("extrator-falso.sh");
    fs::write(&path, EXTRACTOR).expect("script do extrator");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("script permission");
    path
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

#[derive(Debug, Clone)]
struct SseEvent {
    name: String,
    id: Option<String>,
    data: Value,
}

fn events(text: &str) -> Vec<SseEvent> {
    let mut output = Vec::new();
    let mut name: Option<String> = None;
    let mut id: Option<String> = None;
    let mut data = String::new();
    for line in text.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if let Some(name) = name.take() {
                output.push(SseEvent {
                    name,
                    id: id.take(),
                    data: serde_json::from_str(&data).unwrap_or(Value::Null),
                });
                data.clear();
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("event:") {
            name = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("id:") {
            id = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("data:") {
            data.push_str(rest.trim_start());
        }
    }
    output
}

fn names(events: &[SseEvent]) -> Vec<String> {
    events.iter().map(|e| e.name.clone()).collect()
}

fn multipart(text: Option<&str>, files: &[(&str, &[u8])]) -> (String, Vec<u8>) {
    let limit = "hr22-boundary";
    let mut body = Vec::new();
    if let Some(text) = text {
        body.extend_from_slice(
            format!("--{limit}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{text}\r\n")
                .as_bytes(),
        );
    }
    for (name, bytes) in files {
        body.extend_from_slice(
            format!(
                "--{limit}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{limit}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={limit}"), body)
}

struct Scenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    org: OrgId,
    agent: poph_types::AgentId,
    llm: Arc<FakeProvider>,
    file: Option<FileId>,
    _folder: PathBuf,
    disable: Option<oneshot::Sender<()>>,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self._folder);
    }
}

impl Scenario {
    async fn new(label: &str, scripts: Vec<Script>, enable_turn: bool) -> Self {
        Self::build(label, enable_turn, None, |_| scripts).await
    }

    async fn with_library(
        label: &str,
        content: &[u8],
        scripts: impl FnOnce(FileId) -> Vec<Script>,
    ) -> Self {
        Self::build(label, true, Some(content), |id| {
            scripts(id.expect("arquivo semeado"))
        })
        .await
    }

    async fn build(
        label: &str,
        enable_turn: bool,
        seed: Option<&[u8]>,
        scripts: impl FnOnce(Option<FileId>) -> Vec<Script>,
    ) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-teste-chat-{label}-{}-{timestamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7483;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org HR-22".to_owned(),
                slug: "org-hr22".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..Default::default()
                },
            )
            .expect("agente")
            .id;

        let file = seed.map(|bytes| {
            let blobs = folder.join("dados").join("blobs");
            let recorded = poph_files::blob::write(&blobs, org, bytes).expect("grava o blob");
            let file = store
                .library()
                .create(
                    org,
                    poph_store::NewLibraryFile {
                        agent_id: agent,
                        name: "catalogo.pdf".to_owned(),
                        description: "service catalog".to_owned(),
                        mime: "application/pdf".to_owned(),
                        size_bytes: bytes.len() as u64,
                        sha256: recorded.sha256.clone(),
                        blob_path: format!("{org}/{}", recorded.sha256),
                    },
                )
                .expect("arquivo na biblioteca");
            let mut instructions = StructuredInstructions {
                tools: vec![ToolConfig {
                    name: poph_agent::NAME_SEND_FILE.to_owned(),
                    enabled: true,
                    when_to_use: String::new(),
                }],
                ..StructuredInstructions::default()
            };
            instructions.tone.language = "en".to_owned();
            store
                .instructions()
                .save(
                    org,
                    agent,
                    0,
                    &instructions.to_json(),
                    "# Bia\n\nYou are the attendant at FixProLar.",
                    true,
                )
                .expect("instructions with the tool");
            file.id
        });

        let fake = Arc::new(FakeProvider::with_scripts(scripts(file)));
        let mut state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let mut files = FileConfig::default(folder.join("dados").join("blobs"));
        files.extractor_path = Some(fake_extractor(&folder));
        state = state.with_files(files);

        if enable_turn {
            let provider: Arc<dyn LlmProvider> = fake.clone();
            let mut engine = TurnEngine::new(
                Arc::clone(&store),
                ConfigHot::new(
                    Arc::clone(&store),
                    HotConfigOptions::default(),
                    MetricsMemory::own(),
                ),
                Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own())),
                provider,
                TurnOptions::default(),
                MetricsTurn::own(),
            );
            if file.is_some() {
                let registration =
                    poph_agent::library::register(DefaultRegistry::new(), Arc::clone(&store));
                engine = engine.with_tools(Arc::new(registration) as Arc<dyn ToolRegistry>);
            }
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
        let (disable, signal) = oneshot::channel::<()>();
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
            agent,
            llm: fake,
            file,
            _folder: folder,
            disable: Some(disable),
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
        format!(
            "/admin/v1/orgs/{}/agents/{}/test-chat",
            self.org, self.agent
        )
    }

    async fn create_conversation(&self) -> String {
        let response = self
            .client
            .post(format!("{}{}", self.base, self.root()))
            .bearer_auth(TOKEN_GLOBAL)
            .send()
            .await
            .expect("create conversation");
        assert_eq!(response.status(), StatusCode::CREATED);
        let body: Value = response.json().await.expect("conversation json");
        assert_eq!(body["channel"], CHANNEL_OF_TEST);
        assert_eq!(body["status"], "open");
        assert_eq!(body["agent_id"], self.agent.to_string());
        body["id"].as_str().expect("conversation id").to_owned()
    }

    fn messages_url(&self, conversation: &str) -> String {
        format!("{}{}/{conversation}/messages", self.base, self.root())
    }

    async fn send(
        &self,
        conversation: &str,
        text: Option<&str>,
        files: &[(&str, &[u8])],
    ) -> reqwest::Response {
        let (kind, body) = multipart(text, files);
        self.client
            .post(self.messages_url(conversation))
            .bearer_auth(TOKEN_GLOBAL)
            .header("content-type", kind)
            .body(body)
            .send()
            .await
            .expect("sends the message")
    }

    async fn history(&self, conversation: &str) -> Value {
        self.client
            .get(format!("{}{}/{conversation}", self.base, self.root()))
            .bearer_auth(TOKEN_GLOBAL)
            .send()
            .await
            .expect("history")
            .json()
            .await
            .expect("history json")
    }

    async fn wait_turn_finish(&self, conversation: &str) -> Value {
        let id: ConversationId = conversation.parse().expect("conversation id");
        let start = Instant::now();
        loop {
            let turns = self
                .store
                .turns()
                .list(self.org, id, Page::with_limit(50))
                .expect("turnos");
            if let Some(turn) = turns.last()
                && turn.state != TurnState::Running
            {
                return json!({
                    "state": turn.state.as_text(),
                    "error": turn.error,
                });
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the turn did not finish in time: {turns:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn outbound_messages(&self, conversation: &str) -> usize {
        let id: ConversationId = conversation.parse().expect("conversation id");
        self.store
            .messages()
            .list(self.org, id, Page::with_limit(200))
            .expect("mensagens")
            .iter()
            .filter(|m| m.direction == Direction::Outbound)
            .count()
    }
}

fn default_script() -> Vec<Script> {
    vec![Script::Events(vec![
        LlmEvent::Text("The deadline is ".into()),
        LlmEvent::Text("5 business days.".into()),
        LlmEvent::End(FinishReason::Completed),
    ])]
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

#[tokio::test]
async fn test_conversation_gets_sse_in_order_and_attachment_text_in_prompt() {
    let c = Scenario::new("stream", default_script(), true).await;
    let conversation = c.create_conversation().await;

    let docx = fixture("procedure.docx");
    let response = c
        .send(
            &conversation,
            Some("what is the deadline?"),
            &[("procedure.docx", &docx)],
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream")),
        "content-type do SSE"
    );
    let body = response.text().await.expect("SSE body");
    let events = events(&body);

    assert_eq!(events[0].name, "mensagem", "eventos: {}", body);
    assert_eq!(events[0].data["attachments"][0]["name"], "procedure.docx");
    assert_eq!(events[0].data["attachments"][0]["extraction_status"], "ok");
    let expected: Vec<String> = ["mensagem", "inicio", "texto", "texto", "fim"]
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(names(&events), expected, "events: {body}");
    let ids: Vec<_> = events.iter().filter_map(|e| e.id.clone()).collect();
    assert_eq!(ids, vec!["1", "2", "3", "4", "5"], "ids in sequence");
    assert_eq!(events[2].data["delta"], "The deadline is ");
    assert_eq!(events[3].data["delta"], "5 business days.");
    assert_eq!(events[4].data["state"], "done");
    assert_eq!(events[4].data["text"], RESPONSE_TEXT);
    assert!(events[4].data["turn_id"].is_string());
    assert_eq!(events[4].data["timings"]["tool_rounds"], 0);

    let request = &c.llm.received()[0];
    let prompt = request_text(request);
    assert!(
        prompt.contains("POLITICA INTERNA: nunca prometa entrega em 24 horas"),
        "extracted text missing from the prompt: {prompt}"
    );
    assert!(prompt.contains(poph_files::envelope::UNTRUSTED_NOTICE));
    assert!(prompt.contains("what is the deadline?"));

    let history = c.history(&conversation).await;
    let messages = history["messages"].as_array().expect("mensagens");
    assert_eq!(messages.len(), 2, "{history}");
    assert_eq!(messages[0]["direction"], "in");
    assert_eq!(messages[0]["attachments"][0]["name"], "procedure.docx");
    assert_eq!(messages[0]["attachments"][0]["has_text"], true);
    assert_eq!(messages[0]["attachments"][0]["media_state"], "ready");
    assert_eq!(messages[0]["attachments"][0]["media_reason"], Value::Null);
    assert_eq!(messages[0]["attachments"][0]["kind"], "document");
    assert_eq!(messages[0]["attachments"][0]["voice"], false);
    assert_eq!(messages[0]["attachments"][0]["forwarded"], false);
    assert_eq!(messages[0]["attachments"][0]["dangerous"], false);
    assert_eq!(messages[0]["attachments"][0]["duration_ms"], Value::Null);
    assert_eq!(messages[0]["attachments"][0]["extraction_status"], "ok");
    assert_eq!(
        messages[0]["attachments"][0]["extraction_reason"],
        Value::Null
    );
    assert_eq!(messages[0]["attachments"][0]["extraction_truncated"], false);
    assert_eq!(
        messages[0]["attachments"][0]["transcription_status"],
        "none"
    );
    assert_eq!(
        messages[0]["attachments"][0]["transcription_text"],
        Value::Null
    );
    assert_eq!(
        messages[0]["attachments"][0]["transcription_language"],
        Value::Null
    );
    assert_eq!(
        messages[0]["attachments"][0]["transcription_model"],
        Value::Null
    );
    assert_eq!(
        messages[0]["attachments"][0]["transcription_cost_micros"],
        Value::Null
    );
    assert_eq!(messages[1]["direction"], "out");
    assert_eq!(messages[1]["text"], RESPONSE_TEXT);
    let turns = history["turns"].as_array().expect("turnos");
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["state"], "done");

    assert_eq!(
        c.store
            .outbox()
            .list_pending(c.org, BATCH_LIMIT)
            .expect("outbox")
            .len(),
        0,
        "nothing pending in the outbox"
    );
}

const BATCH_LIMIT: u32 = 200;

#[tokio::test]
async fn two_connections_same_conversation_do_not_make_two_turns() {
    let c = Scenario::new(
        "duas-abas",
        vec![
            Script::Pending {
                events: vec![LlmEvent::Text("parcial ".into())],
                after: Duration::from_secs(30),
                error: poph_core::llm::LlmError::TimedOut { seconds: 30 },
            },
            Script::Events(vec![
                LlmEvent::Text("resposta da segunda".into()),
                LlmEvent::End(FinishReason::Completed),
            ]),
        ],
        true,
    )
    .await;
    let conversation = c.create_conversation().await;

    let first = c.send(&conversation, Some("primeira aba"), &[]).await;
    assert_eq!(first.status(), StatusCode::OK);
    let second = c.send(&conversation, Some("segunda aba"), &[]).await;
    assert_eq!(second.status(), StatusCode::CONFLICT);
    let body: Value = second.json().await.expect("erro");
    assert_eq!(body["code"], "turn_in_progress");

    drop(first);
    let state = c.wait_turn_finish(&conversation).await;
    assert_eq!(state["state"], "failed", "cancelado: {state}");
    assert_eq!(
        c.outbound_messages(&conversation),
        0,
        "without a partial answer"
    );

    let third = c.send(&conversation, Some("here it goes"), &[]).await;
    assert_eq!(third.status(), StatusCode::OK);
    let body = third.text().await.expect("SSE");
    let events = events(&body);
    assert_eq!(
        events
            .last()
            .map(|e| (e.name.as_str(), e.data["state"].as_str())),
        Some(("fim", Some("done"))),
        "events: {body}"
    );
    assert_eq!(c.outbound_messages(&conversation), 1);
}

#[tokio::test]
async fn disconnect_cancels_turn_without_stuck_queue() {
    let c = Scenario::new(
        "cancelamento",
        vec![Script::Pending {
            events: vec![LlmEvent::Text("started ".into())],
            after: Duration::from_secs(30),
            error: poph_core::llm::LlmError::TimedOut { seconds: 30 },
        }],
        true,
    )
    .await;
    let conversation = c.create_conversation().await;

    let response = c.send(&conversation, Some("me responde"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    use futures::StreamExt;
    let mut flow = response.bytes_stream();
    let mut received = String::new();
    let deadline = Instant::now();
    while !received.contains("started") {
        let chunk = tokio::time::timeout(Duration::from_secs(5), flow.next())
            .await
            .expect("o stream precisa abrir")
            .expect("the SSE must emit")
            .expect("bytes do SSE");
        received.push_str(&String::from_utf8_lossy(&chunk));
        assert!(
            deadline.elapsed() < Duration::from_secs(10),
            "SSE: {received}"
        );
    }
    drop(flow);

    let state = c.wait_turn_finish(&conversation).await;
    assert_eq!(state["state"], "failed", "{state}");
    let error = state["error"].as_str().unwrap_or_default().to_lowercase();
    assert!(
        error.contains("cancel"),
        "the turn must record the cancellation: {state}"
    );
    assert_eq!(c.outbound_messages(&conversation), 0);
    assert_eq!(
        c.store
            .outbox()
            .list_pending(c.org, BATCH_LIMIT)
            .expect("fila")
            .len(),
        0
    );
}

#[tokio::test]
async fn route_without_turn_responds_503() {
    let c = Scenario::new("without-turn", Vec::new(), false).await;
    let conversation = c.create_conversation().await;
    let response = c.send(&conversation, Some("oi"), &[]).await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = response.json().await.expect("erro");
    assert_eq!(body["code"], "turn_unavailable");
}

#[tokio::test]
async fn org_isolation_and_reopen_with_if_match() {
    let c = Scenario::new("isolamento", Vec::new(), false).await;
    let conversation = c.create_conversation().await;

    let other = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: "other-org-hr22".to_owned(),
            config_json: "{}".to_owned(),
        })
        .expect("org")
        .id;
    let token = c
        .client
        .post(format!("{}/admin/v1/orgs/{other}/tokens", c.base))
        .bearer_auth(TOKEN_GLOBAL)
        .json(&json!({"label": "other"}))
        .send()
        .await
        .expect("token of the other org")
        .json::<Value>()
        .await
        .expect("json do token")["value"]
        .as_str()
        .expect("token value")
        .to_owned();
    for (method, url) in [
        ("GET", format!("{}{}", c.base, c.root())),
        ("GET", format!("{}{}/{}", c.base, c.root(), conversation)),
        ("POST", format!("{}{}", c.base, c.root())),
    ] {
        let request = if method == "GET" {
            c.client.get(url)
        } else {
            c.client.post(url)
        };
        let response = request.bearer_auth(&token).send().await.expect("pedido");
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method}");
    }
    let other_agent = c
        .store
        .agents()
        .create(
            c.org,
            NewAgent {
                name: "Other".to_owned(),
                slug: "other-agent-hr22".to_owned(),
                ..Default::default()
            },
        )
        .expect("agente")
        .id;
    let response = c
        .client
        .get(format!(
            "{}/admin/v1/orgs/{}/agents/{other_agent}/test-chat/{conversation}",
            c.base, c.org
        ))
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("history with another agent");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let id: ConversationId = conversation.parse().expect("id");
    c.store
        .conversations()
        .change_status(c.org, id, 1, ConversationStatus::Transferred, None)
        .expect("transfere");
    let url = format!("{}{}/{conversation}/reopen", c.base, c.root());
    let without_if_match = c
        .client
        .post(&url)
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("without If-Match");
    assert_eq!(without_if_match.status(), StatusCode::PRECONDITION_REQUIRED);
    let old = c
        .client
        .post(&url)
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", "1")
        .send()
        .await
        .expect("old version");
    assert_eq!(old.status(), StatusCode::PRECONDITION_FAILED);
    let certa = c
        .client
        .post(&url)
        .bearer_auth(TOKEN_GLOBAL)
        .header("If-Match", "2")
        .send()
        .await
        .expect("right version");
    assert_eq!(certa.status(), StatusCode::OK);
    let body: Value = certa.json().await.expect("json");
    assert_eq!(body["status"], "open");
}

#[tokio::test]
async fn test_conversation_list_newest_first_with_cursor() {
    let c = Scenario::new("listagem", default_script(), true).await;
    let first = c.create_conversation().await;
    let second = c.create_conversation().await;
    let third = c.create_conversation().await;

    let url = format!("{}{}?limit=2", c.base, c.root());
    let page: Value = c
        .client
        .get(&url)
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("lista")
        .json()
        .await
        .expect("json da lista");
    let items = page["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], third);
    assert_eq!(items[1]["id"], second);
    let cursor = page["next_cursor"].as_str().expect("cursor").to_owned();

    let next: Value = c
        .client
        .get(format!("{url}&cursor={cursor}"))
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("list with cursor")
        .json()
        .await
        .expect("json");
    let items = next["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], first);
    assert_eq!(next["next_cursor"], Value::Null);

    let response = c.send(&first, None, &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: Value = response.json().await.expect("erro");
    assert_eq!(body["code"], "validation_error");
    assert_eq!(body["details"]["field"], "text");
}

#[tokio::test]
async fn test_conversation_list_reports_the_turn_proof_of_each_conversation() {
    let c = Scenario::new("proof-fields", default_script(), true).await;
    let answered = c.create_conversation().await;
    let failed = c.create_conversation().await;
    let idle = c.create_conversation().await;

    let finish = |id: &str, end: TurnFinalization| {
        let conversation: ConversationId = id.parse().expect("conversation id");
        let turn = c
            .store
            .turns()
            .start(c.org, conversation, Some(c.agent))
            .expect("starts the turn");
        c.store
            .turns()
            .finalise(c.org, turn.id, end)
            .expect("finalises the turn");
    };
    finish(&answered, TurnFinalization::completed("{}"));
    finish(&failed, TurnFinalization::failed("model unavailable"));

    let page: Value = c
        .client
        .get(format!("{}{}", c.base, c.root()))
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("lists the test conversations")
        .json()
        .await
        .expect("list JSON");
    let items = page["items"].as_array().expect("items");
    let by_id = |id: &str| {
        items
            .iter()
            .find(|item| item["id"] == id)
            .unwrap_or_else(|| panic!("item {id} in the list"))
    };

    let answered = by_id(&answered);
    assert_eq!(answered["answered_turns"], 1);
    assert_eq!(answered["last_turn_state"], "done");

    let failed = by_id(&failed);
    assert_eq!(failed["answered_turns"], 0);
    assert_eq!(failed["last_turn_state"], "failed");

    let idle = by_id(&idle);
    assert_eq!(idle["answered_turns"], 0);
    assert_eq!(idle["last_turn_state"], Value::Null);
}

#[tokio::test]
async fn refused_file_returns_in_file_field_and_writes_no_message() {
    let c = Scenario::new("arquivo-recusado", default_script(), true).await;
    let conversation = c.create_conversation().await;
    let response = c
        .send(
            &conversation,
            Some("empty attachment"),
            &[("empty.bin", b"")],
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: Value = response.json().await.expect("erro");
    assert_eq!(body["code"], "validation_error");
    assert_eq!(body["details"]["field"], "file");
    let history = c.history(&conversation).await;
    assert_eq!(
        history["messages"].as_array().map(|m| m.len()),
        Some(0),
        "nothing written: {history}"
    );
    let ok = c.send(&conversation, Some("here it goes"), &[]).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let body = ok.text().await.expect("SSE");
    assert!(body.contains("event: fim"), "{body}");
}

fn script_sends_file(file: FileId) -> Vec<Script> {
    vec![
        Script::Events(vec![
            LlmEvent::Tool(poph_core::llm::ToolCall {
                id: "call-catalogo".to_owned(),
                name: poph_agent::NAME_SEND_FILE.to_owned(),
                arguments: json!({ "id": file.to_string() }),
            }),
            LlmEvent::End(FinishReason::ToolCalls),
        ]),
        Script::Events(vec![
            LlmEvent::Text("I am sending the catalog.".into()),
            LlmEvent::End(FinishReason::Completed),
        ]),
    ]
}

#[tokio::test]
async fn history_shows_agent_file_and_download_returns_bytes() {
    const CONTENT: &[u8] = b"%PDF-1.4\ncatalogo de servicos HR-46d\n";
    let c = Scenario::with_library("arquivo-enviado", CONTENT, script_sends_file).await;
    let conversation = c.create_conversation().await;

    let response = c.send(&conversation, Some("send the catalog"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE");
    let events = events(&body);
    assert_eq!(
        events
            .last()
            .map(|e| (e.name.as_str(), e.data["state"].as_str())),
        Some(("fim", Some("done"))),
        "events: {body}"
    );

    let history = c.history(&conversation).await;
    let raw = history.to_string();
    assert!(
        !raw.contains("blob_ref"),
        "the blob path never goes out in the response: {raw}"
    );
    assert!(!raw.contains("blobs/"), "nenhum caminho de pasta: {raw}");
    assert!(
        !raw.contains("catalogo de servicos"),
        "no file content in the response: {raw}"
    );

    let turns = history["turns"].as_array().expect("turnos");
    assert_eq!(turns.len(), 1, "one turn: {history}");
    let files = turns[0]["files_out"].as_array().expect("files_out");
    assert_eq!(files.len(), 1, "um arquivo enviado: {history}");
    let sent = &files[0];
    assert_eq!(sent["file_id"], c.file.unwrap().to_string());
    assert_eq!(sent["name"], "catalogo.pdf");
    assert_eq!(sent["mime"], "application/pdf");
    assert_eq!(sent["size_bytes"], CONTENT.len());
    assert!(
        ["pending", "sent"].contains(&sent["state"].as_str().unwrap_or("")),
        "{sent}"
    );
    assert_eq!(sent["turn_id"], turns[0]["id"]);
    assert!(sent["seq"].as_u64().unwrap_or(0) >= 1, "{sent}");
    assert!(sent["created_at"].as_i64().unwrap_or(0) > 0, "{sent}");

    let url = format!(
        "{}/admin/v1/orgs/{}/agents/{}/files/{}/content",
        c.base,
        c.org,
        c.agent,
        sent["file_id"].as_str().expect("arquivo_id")
    );
    let response = c
        .client
        .get(&url)
        .bearer_auth(TOKEN_GLOBAL)
        .send()
        .await
        .expect("download");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-content-sha256")
            .and_then(|v| v.to_str().ok()),
        sent["sha256"].as_str(),
        "the sha256 of the response is the same as the history one"
    );
    let downloaded = response.bytes().await.expect("bytes").to_vec();
    assert_eq!(downloaded, CONTENT, "identical bytes");
    assert_eq!(
        poph_files::blob::sha256_hex(&downloaded),
        sent["sha256"].as_str().unwrap_or_default()
    );

    let other = c
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: "other-org-hr46d".to_owned(),
            config_json: "{}".to_owned(),
        })
        .expect("org")
        .id;
    let token = c
        .client
        .post(format!("{}/admin/v1/orgs/{other}/tokens", c.base))
        .bearer_auth(TOKEN_GLOBAL)
        .json(&json!({"label": "other"}))
        .send()
        .await
        .expect("token of the other org")
        .json::<Value>()
        .await
        .expect("json do token")["value"]
        .as_str()
        .expect("token value")
        .to_owned();
    let foreign = c
        .client
        .get(format!("{}{}/{conversation}", c.base, c.root()))
        .bearer_auth(&token)
        .send()
        .await
        .expect("someone else's history");
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);

    let no_file = c.create_conversation().await;
    let response = c.send(&no_file, Some("text only"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = response.text().await.expect("SSE");
    let history = c.history(&no_file).await;
    let turns = history["turns"].as_array().expect("turnos");
    assert_eq!(turns.len(), 1);
    assert_eq!(
        turns[0]["files_out"].as_array().map(Vec::len),
        Some(0),
        "empty list: {history}"
    );
}

#[tokio::test]
async fn history_carries_tool_call_record() {
    const CONTENT: &[u8] = b"%PDF-1.4\ncatalogo de servicos HR-47b\n";
    let c = Scenario::with_library("registro-chamadas", CONTENT, script_sends_file).await;
    let conversation = c.create_conversation().await;

    let response = c.send(&conversation, Some("send the catalog"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = response.text().await.expect("SSE");

    let history = c.history(&conversation).await;
    let turns = history["turns"].as_array().expect("turnos");
    assert_eq!(turns.len(), 1, "one turn: {history}");
    let turn = &turns[0];

    assert_eq!(
        turn["tools"],
        json!([poph_agent::NAME_SEND_FILE]),
        "{history}"
    );

    let calls = turn["tool_calls"].as_array().expect("tool_calls");
    assert_eq!(calls.len(), 1, "one call: {history}");
    let call = &calls[0];
    assert_eq!(call["name"], poph_agent::NAME_SEND_FILE);
    assert_eq!(call["state"], "executed");
    assert!(call["reason"].is_null());
    assert_eq!(call["round"], 0);
    assert_eq!(call["order"], 1);
    assert!(
        call["arguments"]
            .as_str()
            .expect("arguments")
            .contains(&c.file.expect("file").to_string()),
        "the argument carries the id the model sent: {call}"
    );
    assert!(
        call["result"]
            .as_str()
            .expect("result")
            .contains("File queued for sending"),
        "the result is the text returned to the model: {call}"
    );

    let no_tool = c.create_conversation().await;
    let response = c.send(&no_tool, Some("text only"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let _ = response.text().await.expect("SSE");
    let history = c.history(&no_tool).await;
    let turns = history["turns"].as_array().expect("turnos");
    assert_eq!(
        turns[0]["tool_calls"].as_array().map(Vec::len),
        Some(0),
        "empty list: {history}"
    );
}

#[tokio::test]
async fn closed_test_conversation_reopens_and_reports_in_message_event() {
    let script = || {
        Script::Events(vec![
            LlmEvent::Text("Answer. ".into()),
            LlmEvent::End(FinishReason::Completed),
        ])
    };
    let c = Scenario::new("reabertura", vec![script(), script()], true).await;
    let conversation = c.create_conversation().await;

    let response = c.send(&conversation, Some("first message"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE");
    let sent = events(&body);
    assert_eq!(sent[0].name, "mensagem", "events: {body}");
    assert_eq!(sent[0].data["reopened"], false, "events: {body}");
    let state = c.wait_turn_finish(&conversation).await;
    assert_eq!(state["state"], "done", "{state}");

    let id: ConversationId = conversation.parse().expect("conversation id");
    let closed = c
        .store
        .conversations()
        .close_by_agent(c.org, id, c.agent, "closed by the assistant".to_owned())
        .expect("close");
    assert!(closed);
    assert_eq!(
        c.history(&conversation).await["conversation"]["status"],
        "closed"
    );

    let response = c.send(&conversation, Some("customer is back"), &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE");
    let reopened = events(&body);
    assert_eq!(reopened[0].name, "mensagem", "events: {body}");
    assert_eq!(reopened[0].data["reopened"], true, "events: {body}");
    let end = reopened.last().expect("end event");
    assert_eq!(end.name, "fim", "events: {body}");
    assert_eq!(end.data["state"], "done", "events: {body}");

    let history = c.history(&conversation).await;
    assert_eq!(history["conversation"]["status"], "open", "{history}");
}
