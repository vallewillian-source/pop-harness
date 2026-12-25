use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use futures::future::BoxFuture;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    DefaultRegistry, HttpToolRegistry, InternalTool, ToolContext, ToolFuture, TurnEngine,
    TurnOptions,
};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Request, Script,
    ToolCall,
};
use poph_flows::ProducedEffect;
use poph_flows::ir::Effect;
use poph_server::ServerState;
use poph_server::flow_effects::{FlowEffectOptions, FlowEffects, effect_of_transition};
use poph_store::{
    AdapterTurnKey, AdapterTurnSubmission, Direction, ExecutionStart, ExecutionState,
    NewAdapterTurn, NewAgent, NewMessage, NewOrg, Origin, OutboxState, Role, Store,
    TransitionEffect,
};
use poph_types::{
    AgentId, ConversationId, EffectState, EventActor, ExecutionStatus, FlowId, HarnessConfig,
    OrgId, RevisionId, Secret, StructuredInstructions, ToolConfig,
};
use rand_core::OsRng;
use reqwest::{Client, Method, Response, StatusCode};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const TEAM_PHONE: &str = "5521988880002";
const HTTP_TOOL: &str = "consultar_pedido";
const HTTP_ENV: &str = "POPH_HTTP_TOOL_ADAPTER_TEST";
const HTTP_AUTHORIZATION: &str = "Bearer credencial-ficticia-da-ferramenta";
const HTTP_CALL_ID: &str = "consulta-1";

struct Account {
    org: OrgId,
    agent: AgentId,
    token: String,
}

struct Fixture {
    root: PathBuf,
    config: HarnessConfig,
    store: Arc<Store>,
    account: Account,
    tool: Arc<RecordingTool>,
}

struct Server {
    url: String,
    client: Client,
    task: JoinHandle<std::io::Result<()>>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Server {
    fn request_shutdown(&mut self) {
        if let Some(sender) = self.shutdown.take() {
            let _ = sender.send(());
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[derive(Default)]
struct RecordingTool {
    calls: AtomicUsize,
}

impl RecordingTool {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl InternalTool for RecordingTool {
    fn name(&self) -> &'static str {
        "consultar_base"
    }

    fn description(&self) -> &'static str {
        "Consulta a base de conhecimento."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {"consulta": {"type": "string"}}})
    }

    fn run(&self, _context: ToolContext, _arguments: Value) -> ToolFuture {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok("The deadline is five business days.".to_owned()) })
    }
}

impl Fixture {
    fn new() -> Self {
        Self::build(None)
    }

    fn with_http_tool(url: &str) -> Self {
        Self::build(Some(url))
    }

    fn build(http_tool_url: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("poph-adapter-turns-{}", OrgId::generate()));
        let mut config = HarnessConfig::default();
        config.data.directory = root.clone();
        config.adapter_chat.max_text_bytes = 256;
        let store = Arc::new(Store::open(&config).expect("open"));
        let account = add_account(&store, "first");
        let mut tools = vec!["consultar_base".to_owned()];
        if let Some(url) = http_tool_url {
            config.http_tools = http_tool_config(account.org, url);
            tools.push(HTTP_TOOL.to_owned());
        }
        let instructions = StructuredInstructions {
            tools: tools.iter().map(ToolConfig::new).collect(),
            ..Default::default()
        };
        config
            .validate_agent_instructions(account.org, &instructions)
            .expect("closed tool list");
        store
            .instructions()
            .save(
                account.org,
                account.agent,
                0,
                &instructions.to_json(),
                "You answer through the adapter.",
                true,
            )
            .expect("instructions");
        Self {
            root,
            config,
            store,
            account,
            tool: Arc::new(RecordingTool::default()),
        }
    }

    fn state_for(&self, provider: Arc<dyn LlmProvider>) -> ServerState {
        let memory = MetricsMemory::own();
        let engine = TurnEngine::new(
            self.store.clone(),
            ConfigHot::new(
                self.store.clone(),
                HotConfigOptions::default(),
                memory.clone(),
            ),
            Arc::new(Limiter::new(LimitOptions::default(), memory)),
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        );
        let registry = DefaultRegistry::new().with(Arc::clone(&self.tool) as Arc<dyn InternalTool>);
        let engine = engine.with_tools(Arc::new(registry));
        let engine = if self.config.http_tools.is_empty() {
            engine
        } else {
            let http = HttpToolRegistry::from_config(&self.config.http_tools, |name| {
                (name == HTTP_ENV).then(|| Secret::new(HTTP_AUTHORIZATION.to_owned()))
            })
            .expect("HTTP tools");
            engine.with_http_tools(http)
        };
        ServerState::new(self.store.clone(), self.config.clone())
            .expect("state")
            .with_engine(Arc::new(engine))
    }

    async fn start(&self, provider: Arc<dyn LlmProvider>) -> Server {
        let state = self.state_for(provider);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let task = tokio::spawn(poph_server::serve_at(
            listener,
            state,
            std::future::pending(),
        ));
        Server {
            url,
            client: Client::new(),
            task,
            shutdown: None,
        }
    }

    async fn start_controlled(
        &self,
        provider: Arc<dyn LlmProvider>,
        drain_timeout: Option<Duration>,
    ) -> Server {
        let mut state = self.state_for(provider);
        if let Some(timeout) = drain_timeout {
            state = state.with_turn_drain_timeout(timeout);
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listener");
        let url = format!("http://{}", listener.local_addr().expect("address"));
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(poph_server::serve_at(listener, state, async move {
            let _ = receiver.await;
        }));
        Server {
            url,
            client: Client::new(),
            task,
            shutdown: Some(sender),
        }
    }
}

fn http_tool_config(org: OrgId, url: &str) -> poph_types::config::HttpToolsConfig {
    let config: HarnessConfig = toml::from_str(&format!(
        r#"
[http_tools."{org}"."{HTTP_TOOL}"]
url = "{url}"
method = "POST"
authorization_env = "{HTTP_ENV}"
description = "Consulta o estado de um pedido."
parameters = {{ type = "object", properties = {{ pedido = {{ type = "string" }} }}, required = ["pedido"] }}
response_fields = {{ estado = "/pedido/estado" }}
"#
    ))
    .expect("TOML declaration of the HTTP tool");
    config.http_tools
}

fn add_agent(store: &Store, org: OrgId, slug: &str) -> AgentId {
    store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Atendente de teste".to_owned(),
                slug: slug.to_owned(),
                ..Default::default()
            },
        )
        .expect("agent")
        .id
}

fn add_account(store: &Store, slug: &str) -> Account {
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Test organization".to_owned(),
            slug: slug.to_owned(),
            config_json: "{}".to_owned(),
        })
        .expect("organization")
        .id;
    let agent = add_agent(store, org, slug);
    let secret = "credencial-ficticia-turnos";
    let salt = SaltString::generate(&mut OsRng);
    let hash = Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .expect("hash")
        .to_string();
    let token = store
        .tokens()
        .create(Some(org), slug, &hash)
        .expect("token")
        .id;
    Account {
        org,
        agent,
        token: format!("poph_{token}_{secret}"),
    }
}

impl Server {
    async fn stop(mut self) {
        self.task.abort();
        assert!(
            (&mut self.task)
                .await
                .expect_err("server stopped")
                .is_cancelled()
        );
    }

    async fn events(&self, account: &Account, path: &str) -> Vec<Value> {
        let response = self.request(account, Method::GET, path, None).await;
        read(response, StatusCode::OK).await["events"]
            .as_array()
            .expect("events")
            .clone()
    }

    async fn request(
        &self,
        account: &Account,
        method: Method,
        path: &str,
        data: Option<Value>,
    ) -> Response {
        let builder = self
            .client
            .request(
                method,
                format!("{}/admin/v1/orgs/{}{}", self.url, account.org, path),
            )
            .bearer_auth(&account.token);
        let request = match data {
            Some(body) => builder.json(&body),
            None => builder,
        };
        request.send().await.expect("request")
    }

    async fn open(
        &self,
        account: &Account,
        agent: AgentId,
        reference: &str,
        status: StatusCode,
    ) -> Value {
        let response = self
            .request(
                account,
                Method::POST,
                &format!("/agents/{agent}/adapter-conversations"),
                Some(json!({"channel": "email", "external_ref": reference})),
            )
            .await;
        read(response, status).await
    }

    async fn send_turn(
        &self,
        account: &Account,
        conversation: &str,
        key: &str,
        text: &str,
        status: StatusCode,
    ) -> Value {
        let response = self
            .request(
                account,
                Method::POST,
                &format!("/adapter-conversations/{conversation}/turns"),
                Some(json!({"text": text, "idempotency_key": key})),
            )
            .await;
        read(response, status).await
    }

    async fn turn(
        &self,
        account: &Account,
        conversation: &str,
        turn: &str,
        status: StatusCode,
    ) -> Value {
        let response = self
            .request(
                account,
                Method::GET,
                &format!("/adapter-conversations/{conversation}/turns/{turn}"),
                None,
            )
            .await;
        read(response, status).await
    }

    async fn cancel(
        &self,
        account: &Account,
        conversation: &str,
        turn: &str,
        status: StatusCode,
    ) -> Value {
        let response = self
            .request(
                account,
                Method::POST,
                &format!("/adapter-conversations/{conversation}/turns/{turn}/cancel"),
                None,
            )
            .await;
        read(response, status).await
    }

    async fn history(&self, account: &Account, conversation: &str) -> Value {
        let response = self
            .request(
                account,
                Method::GET,
                &format!("/adapter-conversations/{conversation}/messages"),
                None,
            )
            .await;
        read(response, StatusCode::OK).await
    }
}

async fn read(response: Response, status: StatusCode) -> Value {
    let actual = response.status();
    let data: Value = response.json().await.expect("response JSON");
    assert_eq!(actual, status, "{data}");
    data
}

fn answer(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn tool_call(id: &str, name: &str, arguments: Value) -> Script {
    Script::Events(vec![LlmEvent::Tool(ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
    })])
}

async fn wait_terminal(
    server: &Server,
    account: &Account,
    conversation: &str,
    turn: &str,
) -> Value {
    for _ in 0..600 {
        let data = server
            .turn(account, conversation, turn, StatusCode::OK)
            .await;
        if matches!(
            data["status"].as_str(),
            Some("succeeded" | "failed" | "cancelled")
        ) {
            return data;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("turn {turn} did not reach a terminal state");
}

fn texts(history: &Value) -> Vec<String> {
    history["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|item| item["text"].as_str().expect("text").to_owned())
        .collect()
}

fn assert_outbox_empty(fixture: &Fixture) {
    for state in [
        OutboxState::Pending,
        OutboxState::Sending,
        OutboxState::Sent,
        OutboxState::Failed,
    ] {
        assert_eq!(
            fixture
                .store
                .outbox()
                .count_by_state(fixture.account.org, state)
                .expect("outbox"),
            0,
            "adapter conversation must not write to the outbox"
        );
    }
}

#[tokio::test]
async fn turns_exchange_replies_and_store_history_without_outbox() {
    let fixture = Fixture::new();
    let other = add_account(&fixture.store, "second");
    let fake = Arc::new(FakeProvider::with_scripts(vec![
        answer("First answer."),
        answer("Segunda resposta."),
    ]));
    let server = fixture.start(fake.clone()).await;
    let account = &fixture.account;
    let conversation = server
        .open(account, account.agent, "thread-1", StatusCode::CREATED)
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();

    let first = server
        .send_turn(
            account,
            &conversation_id,
            "k1",
            "Hello",
            StatusCode::ACCEPTED,
        )
        .await;
    assert_eq!(first["status"], "queued");
    let first_turn = first["turn_id"].as_str().expect("turn").to_owned();
    let first_message = first["message_id"].as_str().expect("message").to_owned();
    let first = wait_terminal(&server, account, &conversation_id, &first_turn).await;
    assert_eq!(first["status"], "succeeded", "{first}");
    assert_eq!(first["reply_text"], "First answer.");
    assert_eq!(first["error_code"], Value::Null);
    assert!(first["input_tokens"].is_number());

    let history = server.history(account, &conversation_id).await;
    assert_eq!(
        texts(&history),
        ["First answer.", "Hello"],
        "the reply is stored as an agent message"
    );
    let stored = history["messages"].as_array().expect("messages");
    assert_eq!(stored[0]["role"], "assistant");
    assert_eq!(stored[0]["origin"], "agent");
    assert_eq!(stored[1]["role"], "user");
    assert_eq!(stored[1]["id"], first_message);

    let second = server
        .send_turn(
            account,
            &conversation_id,
            "k2",
            "One more question",
            StatusCode::ACCEPTED,
        )
        .await;
    let second_turn = second["turn_id"].as_str().expect("turn").to_owned();
    let second = wait_terminal(&server, account, &conversation_id, &second_turn).await;
    assert_eq!(second["reply_text"], "Segunda resposta.");
    assert_eq!(
        texts(&server.history(account, &conversation_id).await),
        [
            "Segunda resposta.",
            "One more question",
            "First answer.",
            "Hello"
        ]
    );
    let replay = server
        .send_turn(account, &conversation_id, "k1", "Hello", StatusCode::OK)
        .await;
    assert_eq!(replay["turn_id"], first_turn);
    assert_eq!(replay["status"], "succeeded");
    assert_eq!(
        fake.received().len(),
        2,
        "replay does not call the model again"
    );
    assert_outbox_empty(&fixture);

    let crossed = server
        .client
        .get(format!(
            "{}/admin/v1/orgs/{}/adapter-conversations/{conversation_id}/turns/{first_turn}",
            server.url, account.org
        ))
        .bearer_auth(&other.token)
        .send()
        .await
        .expect("crossed");
    assert_eq!(crossed.status(), StatusCode::FORBIDDEN);
    let foreign = server
        .turn(&other, &conversation_id, &first_turn, StatusCode::NOT_FOUND)
        .await;
    assert_eq!(foreign["code"], "not_found");
    let denied = server
        .cancel(&other, &conversation_id, &first_turn, StatusCode::NOT_FOUND)
        .await;
    assert_eq!(denied["code"], "not_found");
    let still = server
        .turn(account, &conversation_id, &first_turn, StatusCode::OK)
        .await;
    assert_eq!(still["status"], "succeeded");
}

#[tokio::test]
async fn knowledge_tool_runs_and_is_recorded_in_the_reply_path() {
    let fixture = Fixture::new();
    let fake = Arc::new(FakeProvider::with_scripts(vec![
        tool_call("call-1", "consultar_base", json!({"consulta": "prazo"})),
        answer("The deadline is five business days, according to the knowledge base."),
    ]));
    let server = fixture.start(fake.clone()).await;
    let account = &fixture.account;
    let conversation = server
        .open(account, account.agent, "thread-tool", StatusCode::CREATED)
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();
    let sent = server
        .send_turn(
            account,
            &conversation_id,
            "tool-1",
            "What is the deadline?",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn = sent["turn_id"].as_str().expect("turn").to_owned();
    let turn = wait_terminal(&server, account, &conversation_id, &turn).await;
    assert_eq!(turn["status"], "succeeded", "{turn}");
    assert_eq!(
        turn["reply_text"],
        "The deadline is five business days, according to the knowledge base."
    );
    assert_eq!(fixture.tool.calls(), 1, "the tool ran once");
    assert_eq!(fake.received().len(), 2, "tool round plus final reply");
    assert_outbox_empty(&fixture);
}

#[tokio::test]
async fn adapter_events_page_in_order_and_survive_a_server_restart() {
    let mut fixture = Fixture::new();
    let scripts = vec![
        tool_call("call-1", "consultar_base", json!({"consulta": "prazo"})),
        Script::Events(vec![
            LlmEvent::Text("Cinco ".to_owned()),
            LlmEvent::Text("business days.".to_owned()),
            LlmEvent::End(FinishReason::Completed),
        ]),
    ];
    let server = fixture
        .start(Arc::new(FakeProvider::with_scripts(scripts)))
        .await;
    let account = &fixture.account;
    let conversation = server
        .open(account, account.agent, "eventos", StatusCode::CREATED)
        .await;
    let id = conversation["id"].as_str().expect("conversation id");
    let path = format!(
        "/agents/{}/adapter-conversations/{id}/events",
        account.agent
    );
    let short_path = format!("/adapter-conversations/{id}/events");

    assert!(server.events(account, &path).await.is_empty());
    let sent = server
        .send_turn(
            account,
            id,
            "eventos-1",
            "What is the deadline?",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn = sent["turn_id"].as_str().expect("turn");
    assert_eq!(
        wait_terminal(&server, account, id, turn).await["status"],
        "succeeded"
    );
    let expected = vec![
        json!({"seq": 1, "type": "turn_start", "turn_id": turn}),
        json!({"seq": 2, "type": "tool_call", "turn_id": turn, "tool_name": "consultar_base"}),
        json!({"seq": 3, "type": "tool_result", "turn_id": turn, "tool_name": "consultar_base", "result": "executed"}),
        json!({"seq": 4, "type": "text_delta", "turn_id": turn, "text": "Cinco "}),
        json!({"seq": 5, "type": "text_delta", "turn_id": turn, "text": "business days."}),
        json!({"seq": 6, "type": "turn_end", "turn_id": turn}),
    ];
    assert_eq!(
        server.events(account, &format!("{path}?after=0")).await,
        expected
    );
    assert_eq!(server.events(account, &short_path).await, expected);
    assert_eq!(
        server.events(account, &format!("{path}?limit=2")).await,
        expected[..2]
    );
    assert_eq!(
        server
            .events(account, &format!("{path}?after=2&limit=1"))
            .await,
        expected[2..3]
    );
    assert!(
        server
            .events(account, &format!("{path}?after=6"))
            .await
            .is_empty()
    );

    for (query, field) in [
        ("after=-1", "after"),
        ("limit=0", "limit"),
        ("limit=201", "limit"),
    ] {
        let response = server
            .request(account, Method::GET, &format!("{path}?{query}"), None)
            .await;
        assert_eq!(
            read(response, StatusCode::UNPROCESSABLE_ENTITY).await["details"]["field"],
            field
        );
    }
    let other = add_account(&fixture.store, "other-org");
    let different_agent = add_agent(&fixture.store, account.org, "other-agent");
    let missing = ConversationId::generate();
    for (caller, forbidden_path) in [
        (
            &other,
            format!("/agents/{}/adapter-conversations/{id}/events", other.agent),
        ),
        (&other, short_path.clone()),
        (
            account,
            format!("/agents/{different_agent}/adapter-conversations/{id}/events"),
        ),
        (
            account,
            format!(
                "/agents/{}/adapter-conversations/{missing}/events",
                account.agent
            ),
        ),
    ] {
        let response = server
            .request(caller, Method::GET, &forbidden_path, None)
            .await;
        let denied = read(response, StatusCode::NOT_FOUND).await;
        assert_eq!(denied["code"], "not_found");
        assert!(denied.get("events").is_none());
    }

    server.stop().await;
    fixture.store = Arc::new(Store::open(&fixture.config).expect("reopen database"));
    let account = &fixture.account;
    let server = fixture
        .start(Arc::new(FakeProvider::with_scripts(vec![answer(
            "De nada.",
        )])))
        .await;
    assert_eq!(server.events(account, &path).await, expected);
    let sent = server
        .send_turn(account, id, "eventos-2", "Obrigado", StatusCode::ACCEPTED)
        .await;
    let turn = sent["turn_id"].as_str().expect("second turn");
    assert_eq!(
        wait_terminal(&server, account, id, turn).await["status"],
        "succeeded"
    );
    assert_eq!(
        server.events(account, &format!("{path}?after=6")).await,
        vec![
            json!({"seq": 7, "type": "turn_start", "turn_id": turn}),
            json!({"seq": 8, "type": "text_delta", "turn_id": turn, "text": "De nada."}),
            json!({"seq": 9, "type": "turn_end", "turn_id": turn}),
        ]
    );
}

#[tokio::test]
async fn replay_is_idempotent_and_a_second_turn_gets_409_until_cancelled() {
    let fixture = Fixture::new();
    let fake = Arc::new(FakeProvider::with_scripts(vec![Script::Pending {
        events: vec![LlmEvent::Text("Provisional answer.".to_owned())],
        after: Duration::from_secs(60),
        error: LlmError::Cancelled,
    }]));
    let server = fixture.start(fake).await;
    let account = &fixture.account;
    let conversation = server
        .open(account, account.agent, "thread-busy", StatusCode::CREATED)
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();

    let first = server
        .send_turn(
            account,
            &conversation_id,
            "k1",
            "Demorado",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn = first["turn_id"].as_str().expect("turn").to_owned();
    let message = first["message_id"].as_str().expect("message").to_owned();
    let replay = server
        .send_turn(account, &conversation_id, "k1", "Demorado", StatusCode::OK)
        .await;
    assert_eq!(replay["turn_id"], turn);
    assert_eq!(replay["message_id"], message);
    let conflict = server
        .send_turn(
            account,
            &conversation_id,
            "k1",
            "Other text",
            StatusCode::CONFLICT,
        )
        .await;
    assert_eq!(conflict["code"], "idempotency_conflict");
    let busy = server
        .send_turn(
            account,
            &conversation_id,
            "k2",
            "Segunda",
            StatusCode::CONFLICT,
        )
        .await;
    assert_eq!(busy["code"], "turn_in_progress");
    assert_eq!(busy["details"]["turn_id"], turn);
    let too_long = "a".repeat(257);
    let refused = server
        .send_turn(
            account,
            &conversation_id,
            "k3",
            &too_long,
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await;
    assert_eq!(refused["details"]["field"], "text");

    let events_path = format!("/adapter-conversations/{conversation_id}/events");
    let live_events = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let events = server.events(account, &events_path).await;
            if events.len() >= 2 {
                break events;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the partial text becomes readable before the turn ends");
    assert_eq!(
        live_events,
        vec![
            json!({"seq": 1, "type": "turn_start", "turn_id": turn}),
            json!({"seq": 2, "type": "text_delta", "turn_id": turn, "text": "Provisional answer."}),
        ]
    );
    let cancelled = server
        .cancel(account, &conversation_id, &turn, StatusCode::OK)
        .await;
    assert_eq!(cancelled["status"], "cancelled");
    let again = server
        .cancel(account, &conversation_id, &turn, StatusCode::OK)
        .await;
    assert_eq!(again["status"], "cancelled");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let turn_state = server
        .turn(account, &conversation_id, &turn, StatusCode::OK)
        .await;
    assert_eq!(turn_state["status"], "cancelled");
    let events = server.events(account, &events_path).await;
    assert_eq!(events.len(), 3);
    assert_eq!(events[..2], live_events);
    assert_eq!(
        events[2],
        json!({"seq": 3, "type": "turn_cancelled", "turn_id": turn})
    );
    assert_eq!(
        fixture
            .store
            .messages()
            .count_rows(account.org, conversation_id.parse().expect("id"))
            .expect("messages"),
        1,
        "the cancelled turn stores no reply"
    );
    assert_outbox_empty(&fixture);
}

#[tokio::test]
async fn restart_marks_running_turns_failed_and_processes_queued_turns_once() {
    let mut fixture = Fixture::new();
    let account_org = fixture.account.org;
    let account_agent = fixture.account.agent;
    let running = fixture
        .store
        .adapter_chat()
        .create_or_resume(
            account_org,
            account_agent,
            "email".to_owned(),
            "thread-running".to_owned(),
            true,
        )
        .expect("running conversation")
        .0;
    let queued = fixture
        .store
        .adapter_chat()
        .create_or_resume(
            account_org,
            account_agent,
            "email".to_owned(),
            "thread-queued".to_owned(),
            true,
        )
        .expect("queued conversation")
        .0;
    let submit = |conversation: ConversationId, key: &str| {
        let AdapterTurnSubmission::Accepted { turn, .. } = fixture
            .store
            .adapter_chat()
            .submit_turn(
                account_org,
                conversation,
                NewAdapterTurn {
                    idempotency_key: key.to_owned(),
                    text: "Message before the interruption".to_owned(),
                    author_name: None,
                    external_message_id: None,
                },
            )
            .expect("accepted turn")
        else {
            panic!("turn was not accepted");
        };
        AdapterTurnKey {
            org: account_org,
            conversation,
            turn,
        }
    };
    let running_key = submit(running, "r1");
    let queued_key = submit(queued, "q1");
    assert!(
        fixture
            .store
            .adapter_chat()
            .claim_turn(running_key)
            .expect("claim")
            .is_some()
    );
    fixture.store = Arc::new(Store::open(&fixture.config).expect("reopen database"));
    let fake = Arc::new(FakeProvider::with_scripts(vec![answer("Recovered reply.")]));
    let server = fixture.start(fake.clone()).await;
    let account = &fixture.account;

    let interrupted = server
        .turn(
            account,
            &running.to_string(),
            &running_key.turn.to_string(),
            StatusCode::OK,
        )
        .await;
    assert_eq!(interrupted["status"], "failed");
    assert_eq!(interrupted["error_code"], "server_restarted");
    assert!(interrupted["finished_at"].is_number());
    assert_eq!(
        server
            .events(account, &format!("/adapter-conversations/{running}/events"))
            .await,
        vec![
            json!({"seq": 1, "type": "turn_start", "turn_id": running_key.turn}),
            json!({"seq": 2, "type": "turn_failed", "turn_id": running_key.turn, "error_code": "server_restarted"}),
        ]
    );
    let replay = server
        .send_turn(
            account,
            &running.to_string(),
            "r1",
            "Message before the interruption",
            StatusCode::OK,
        )
        .await;
    assert_eq!(replay["turn_id"], running_key.turn.to_string());

    let recovered = wait_terminal(
        &server,
        account,
        &queued.to_string(),
        &queued_key.turn.to_string(),
    )
    .await;
    assert_eq!(recovered["status"], "succeeded", "{recovered}");
    assert_eq!(recovered["reply_text"], "Recovered reply.");
    let history = server.history(account, &queued.to_string()).await;
    assert_eq!(
        texts(&history),
        ["Recovered reply.", "Message before the interruption"]
    );
    assert_eq!(fake.received().len(), 1);
    assert_outbox_empty(&fixture);
}

#[tokio::test]
async fn restart_keeps_a_turn_whose_reply_is_already_stored_succeeded() {
    let mut fixture = Fixture::new();
    let org = fixture.account.org;
    let agent = fixture.account.agent;
    let conversation = fixture
        .store
        .adapter_chat()
        .create_or_resume(
            org,
            agent,
            "email".to_owned(),
            "thread-stored-reply".to_owned(),
            true,
        )
        .expect("conversation")
        .0;
    let AdapterTurnSubmission::Accepted { turn, .. } = fixture
        .store
        .adapter_chat()
        .submit_turn(
            org,
            conversation,
            NewAdapterTurn {
                idempotency_key: "k1".to_owned(),
                text: "Pergunta".to_owned(),
                author_name: None,
                external_message_id: None,
            },
        )
        .expect("accepted turn")
    else {
        panic!("turn was not accepted");
    };
    let key = AdapterTurnKey {
        org,
        conversation,
        turn,
    };
    assert!(
        fixture
            .store
            .adapter_chat()
            .claim_turn(key)
            .expect("claim")
            .is_some()
    );
    let engine_turn = poph_types::TurnId::generate();
    fixture
        .store
        .adapter_chat()
        .record_engine_turn(key, engine_turn)
        .expect("engine turn");
    fixture
        .store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: "Reply before the crash.".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(engine_turn),
                origin: Origin::Agent,
                author_name: None,
            },
        )
        .expect("stored reply");
    fixture.store = Arc::new(Store::open(&fixture.config).expect("reopen database"));
    let fake = Arc::new(FakeProvider::with_scripts(Vec::new()));
    let server = fixture.start(fake.clone()).await;
    let account = &fixture.account;
    let state = server
        .turn(
            account,
            &conversation.to_string(),
            &turn.to_string(),
            StatusCode::OK,
        )
        .await;
    assert_eq!(state["status"], "succeeded", "{state}");
    assert_eq!(state["reply_text"], "Reply before the crash.");
    assert!(state["finished_at"].is_number());
    assert_eq!(
        fake.received().len(),
        0,
        "the stored reply is not generated again"
    );
    let history = server.history(account, &conversation.to_string()).await;
    assert_eq!(texts(&history), ["Reply before the crash.", "Pergunta"]);
    assert_eq!(
        server
            .events(
                account,
                &format!("/adapter-conversations/{conversation}/events")
            )
            .await,
        vec![
            json!({"seq": 1, "type": "turn_start", "turn_id": turn}),
            json!({"seq": 2, "type": "turn_end", "turn_id": turn}),
        ]
    );
    assert_outbox_empty(&fixture);
}

fn to_customer(text: &str) -> TransitionEffect {
    effect_of_transition(&ProducedEffect {
        key: "etapa:boas_vindas/0".to_owned(),
        no: "etapa:boas_vindas".to_owned(),
        index: 0,
        effect: Effect::MessageToCustomer {
            text: text.to_owned(),
        },
    })
}

fn published_flow(store: &Store, org: OrgId) -> (FlowId, RevisionId) {
    let flow: FlowId = uuid::Uuid::now_v7().to_string().parse().expect("flow");
    let revision: RevisionId = uuid::Uuid::now_v7().to_string().parse().expect("revision");
    let conn = rusqlite::Connection::open(store.harness_path()).expect("open for write");
    conn.execute(
        "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                             current_revision, version)
         VALUES (?1, ?2, 'boas_vindas', 'Boas-vindas', '', 'active', '', 1, 1)",
        rusqlite::params![flow.to_string(), org.to_string()],
    )
    .expect("flow");
    conn.execute(
        "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                    definition_json, schema_version, published_at, published_by,
                                    resolutions_json)
         VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
        rusqlite::params![revision.to_string(), org.to_string(), flow.to_string()],
    )
    .expect("revision");
    (flow, revision)
}

#[tokio::test]
async fn notification_effect_on_adapter_conversation_stays_pending() {
    let fixture = Fixture::new();
    let account = &fixture.account;
    let conversation = fixture
        .store
        .adapter_chat()
        .create_or_resume(
            account.org,
            account.agent,
            "email".to_owned(),
            "thread-notify".to_owned(),
            true,
        )
        .expect("conversation")
        .0;
    let case = fixture
        .store
        .adapter_chat()
        .get(account.org, conversation)
        .expect("detail")
        .case_id
        .expect("adapter conversation keeps its Case");
    let (flow, revision) = published_flow(&fixture.store, account.org);
    fixture
        .store
        .flows()
        .release(account.org, account.agent, flow)
        .expect("release flow");
    let notify = effect_of_transition(&ProducedEffect {
        key: "action:boas_vindas.registrar/0".to_owned(),
        no: "action:boas_vindas.registrar".to_owned(),
        index: 0,
        effect: Effect::NotifyWhatsApp {
            to: TEAM_PHONE.to_owned(),
            message: "Cliente pediu visita.".to_owned(),
        },
    });
    let execution = fixture
        .store
        .executions()
        .start_execution(
            account.org,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: Some("agente-de-teste"),
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "boas_vindas".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: vec![
                    to_customer("Message from the flow to the customer."),
                    notify,
                ],
            },
        )
        .expect("start execution")
        .execution
        .id;

    let effects = FlowEffects::new(
        Arc::clone(&fixture.store),
        &[],
        fixture.root.join("blobs"),
        None,
        FlowEffectOptions {
            missing_integration_delay: Duration::from_millis(10),
            ..FlowEffectOptions::default()
        },
    );
    let report = effects
        .cycle_for_org(account.org)
        .await
        .expect("effect cycle");
    assert_eq!(report.deferred, 2, "waiting is not a failure");
    assert_eq!(report.permanent_failures, 0);
    let queued = fixture
        .store
        .executions()
        .effects(account.org, execution)
        .expect("effects");
    assert_eq!(queued.len(), 2);
    for effect in &queued {
        assert_eq!(effect.state, EffectState::Pending, "{}", effect.kind);
        assert_eq!(effect.attempts, 0, "waiting consumes no attempt");
        assert!(effect.last_error.is_none());
        assert!(effect.next_attempt.is_some());
    }
    assert!(queued.iter().any(|effect| effect.kind == "notify_whatsapp"));
    assert!(
        queued
            .iter()
            .any(|effect| effect.kind == "message_to_customer")
    );
    assert_outbox_empty(&fixture);
}

async fn record_order(
    axum::extract::State(calls): axum::extract::State<
        tokio::sync::mpsc::UnboundedSender<(axum::http::HeaderMap, Value)>,
    >,
    headers: axum::http::HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> axum::Json<Value> {
    calls.send((headers, body)).expect("chamada HTTP");
    axum::Json(json!({"pedido": {"state": "sent"}}))
}

#[tokio::test]
async fn declared_http_tool_receives_the_adapter_turn_id() {
    let backend_listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("porta da ferramenta");
    let backend_url = format!(
        "http://{}/pedidos",
        backend_listener.local_addr().expect("address")
    );
    let (calls, mut received) = tokio::sync::mpsc::unbounded_channel();
    let backend = axum::Router::new()
        .route("/pedidos", axum::routing::post(record_order))
        .with_state(calls);
    let backend_task = tokio::spawn(axum::serve(backend_listener, backend).into_future());

    let fixture = Fixture::with_http_tool(&backend_url);
    let fake = Arc::new(FakeProvider::with_scripts(vec![
        tool_call(HTTP_CALL_ID, HTTP_TOOL, json!({"pedido": "123"})),
        answer("Your order has been sent."),
    ]));
    let server = fixture.start(fake.clone()).await;
    let account = &fixture.account;
    let conversation = server
        .open(account, account.agent, "thread-http", StatusCode::CREATED)
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();
    let accepted = server
        .send_turn(
            account,
            &conversation_id,
            "chave-http",
            "How is my order?",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn_id = accepted["turn_id"].as_str().expect("turn_id").to_owned();
    let finished = wait_terminal(&server, account, &conversation_id, &turn_id).await;
    assert_eq!(finished["status"], "succeeded", "{finished}");
    assert_eq!(finished["reply_text"], "Your order has been sent.");

    let (headers, body) = received.try_recv().expect("tool call");
    assert_eq!(headers["authorization"], HTTP_AUTHORIZATION);
    assert_eq!(
        headers["idempotency-key"],
        format!("{turn_id}:{HTTP_CALL_ID}")
    );
    assert_eq!(body["context"]["turn_id"], json!(turn_id));
    assert_eq!(body["context"]["conversation_id"], json!(conversation_id));
    assert_eq!(body["context"]["agent_id"], json!(account.agent));
    assert_eq!(body["arguments"], json!({"pedido": "123"}));
    assert!(received.try_recv().is_err());

    let engine_turns = fixture
        .store
        .turns()
        .list(
            account.org,
            conversation_id.parse().expect("conversation id"),
            poph_store::Page::with_limit(2),
        )
        .expect("turnos do motor");
    assert_eq!(engine_turns.len(), 1);
    assert_ne!(
        engine_turns[0].id.to_string(),
        turn_id,
        "the context carries the adapter turn id, not the engine turn id"
    );
    assert_eq!(finished["id"], json!(turn_id));

    assert_outbox_empty(&fixture);
    server.stop().await;
    backend_task.abort();
    let _ = backend_task.await;
}

struct GatedProvider {
    inner: FakeProvider,
    entered: Arc<AtomicBool>,
    entered_wake: Arc<tokio::sync::Notify>,
    release: Arc<AtomicBool>,
    release_wake: Arc<tokio::sync::Notify>,
    calls: Arc<AtomicUsize>,
}

impl GatedProvider {
    fn new(reply: &str) -> Self {
        Self {
            inner: FakeProvider::with_scripts(vec![answer(reply)]),
            entered: Arc::new(AtomicBool::new(false)),
            entered_wake: Arc::new(tokio::sync::Notify::new()),
            release: Arc::new(AtomicBool::new(false)),
            release_wake: Arc::new(tokio::sync::Notify::new()),
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }

    async fn wait_entered(&self) {
        loop {
            let notified = self.entered_wake.notified();
            if self.entered.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
    }

    fn release(&self) {
        self.release.store(true, Ordering::Release);
        self.release_wake.notify_waiters();
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl LlmProvider for GatedProvider {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.entered.store(true, Ordering::Release);
            self.entered_wake.notify_waiters();
            loop {
                let notified = self.release_wake.notified();
                if self.release.load(Ordering::Acquire) {
                    break;
                }
                notified.await;
            }
            self.inner.stream(request).await
        })
    }
}

#[tokio::test]
async fn graceful_shutdown_waits_for_adapter_turn_without_failing_it() {
    let fixture = Fixture::new();
    let account = &fixture.account;
    let provider = Arc::new(GatedProvider::new("Adapter reply after drain."));
    let mut server = fixture.start_controlled(provider.clone(), None).await;
    let conversation = server
        .open(account, account.agent, "adapter-held", StatusCode::CREATED)
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();
    let accepted = server
        .send_turn(
            account,
            &conversation_id,
            "held-key",
            "A held adapter question",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn = accepted["turn_id"].as_str().expect("turn").to_owned();
    tokio::time::timeout(Duration::from_secs(20), provider.wait_entered())
        .await
        .expect("the adapter model call started");

    server.request_shutdown();
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut server.task)
            .await
            .is_err(),
        "shutdown must wait for the in-flight adapter turn"
    );
    provider.release();
    let result = tokio::time::timeout(Duration::from_secs(20), &mut server.task)
        .await
        .expect("the server stopped")
        .expect("the server task joined");
    assert!(result.is_ok(), "serve result: {result:?}");
    let key = AdapterTurnKey {
        org: account.org,
        conversation: conversation_id.parse().expect("conversation id"),
        turn: turn.parse().expect("turn id"),
    };
    let stored = fixture.store.adapter_chat().turn(key).expect("turn state");
    assert_eq!(stored.status, "succeeded", "{stored:?}");
    assert_eq!(
        stored.reply_text.as_deref(),
        Some("Adapter reply after drain.")
    );
    assert_eq!(provider.calls(), 1, "the adapter turn ran exactly once");

    let restarted = fixture
        .start(Arc::new(FakeProvider::with_scripts(Vec::new())))
        .await;
    let status = restarted
        .turn(account, &conversation_id, &turn, StatusCode::OK)
        .await;
    assert_eq!(status["status"], "succeeded", "{status}");
    assert_eq!(
        provider.calls(),
        1,
        "recovery did not rerun the finished turn"
    );
}

#[tokio::test]
async fn short_drain_timeout_aborts_adapter_turn_and_recovery_marks_it_once() {
    let fixture = Fixture::new();
    let account = &fixture.account;
    let provider = Arc::new(GatedProvider::new("never delivered"));
    let mut server = fixture
        .start_controlled(provider.clone(), Some(Duration::from_millis(100)))
        .await;
    let conversation = server
        .open(
            account,
            account.agent,
            "adapter-timeout",
            StatusCode::CREATED,
        )
        .await;
    let conversation_id = conversation["id"]
        .as_str()
        .expect("conversation")
        .to_owned();
    let accepted = server
        .send_turn(
            account,
            &conversation_id,
            "timeout-key",
            "An adapter question that outlives the drain timeout",
            StatusCode::ACCEPTED,
        )
        .await;
    let turn = accepted["turn_id"].as_str().expect("turn").to_owned();
    tokio::time::timeout(Duration::from_secs(20), provider.wait_entered())
        .await
        .expect("the adapter model call started");

    server.request_shutdown();
    let result = tokio::time::timeout(Duration::from_secs(5), &mut server.task)
        .await
        .expect("the server must stop after the short drain timeout")
        .expect("the server task joined");
    assert!(result.is_ok(), "serve result: {result:?}");
    provider.release();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let restarted = fixture
        .start(Arc::new(FakeProvider::with_scripts(Vec::new())))
        .await;
    let status = restarted
        .turn(account, &conversation_id, &turn, StatusCode::OK)
        .await;
    assert_eq!(status["status"], "failed", "{status}");
    assert_eq!(status["error_code"], "server_restarted", "{status}");
    assert_eq!(provider.calls(), 1, "no concurrent adapter turn ran");
    let key = AdapterTurnKey {
        org: account.org,
        conversation: conversation_id.parse().expect("conversation id"),
        turn: turn.parse().expect("turn id"),
    };
    let stored = fixture.store.adapter_chat().turn(key).expect("turn state");
    assert_eq!(stored.status, "failed");
    assert_eq!(stored.error_code.as_deref(), Some("server_restarted"));
}
