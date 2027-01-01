use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use futures::StreamExt;
use futures::future::BoxFuture;
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Request, Script, Usage,
    validate_request,
};
use poph_evolution::webhook::SECRET_HEADER;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_server::ServerState;
use poph_server::cipher::CipherKey;
use poph_server::evolution::{EvolutionChannel, EvolutionRuntime};
use poph_store::{
    ActiveContactDestination, ActiveContactExistingChoice, ActiveContactOpenRequest,
    ActiveContactTarget, AgentChange, ConversationStatus, Direction, IntegrationOwner, NewAgent,
    NewConversation, NewDepartment, NewHumanMessage, NewOrg, NewOutboxItem, Origin, OutboxState,
    Page, Status, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, HarnessConfig, IntegrationId, OrgId, Registry, Secret};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const SECRET: &str = "segredo-webhook-turno-26h";
const EVO_KEY: &str = "chave-evo-turno-26h-teste";
const PHONE: &str = "5511999990001";
const JID: &str = "5511999990001@s.whatsapp.net";
const QUESTION: &str = "what is the delivery deadline of order four four seven one";
const REPLY: &str = "the deadline is five business days after the confirmation";
const INSTANCE: &str = "loja";
const CIPHER_VALUE: &str = "wa05-turn-cipher-test";

fn captured_logs() -> Arc<Mutex<Vec<u8>>> {
    crate::common::logs::captured_debug()
}

fn logs_so_far() -> String {
    let bytes = captured_logs()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[derive(Debug, Clone)]
struct Send {
    apikey: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct FakeEvolution {
    sends: Arc<Mutex<Vec<Send>>>,
    script: Arc<Mutex<VecDeque<u16>>>,
    counter: Arc<AtomicUsize>,
}

impl FakeEvolution {
    fn sends(&self) -> Vec<Send> {
        self.sends
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

async fn send_fake(
    State(evo): State<FakeEvolution>,
    Path(_instance): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let apikey = headers
        .get("apikey")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    evo.sends
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(Send { apikey, body });
    let n = evo.counter.fetch_add(1, Ordering::SeqCst) + 1;
    let status = evo
        .script
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .pop_front()
        .unwrap_or(200);
    (
        StatusCode::from_u16(status).expect("script status"),
        Json(json!({"key": {"id": format!("MSG-SAIDA-{n}")}})),
    )
}

async fn start_fake_evolution(evo: FakeEvolution) -> String {
    let router = Router::new()
        .route("/message/sendText/{instance}", post(send_fake))
        .route("/message/sendMedia/{instance}", post(send_fake))
        .with_state(evo);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{address}")
}

#[derive(Clone)]
struct GateProvider {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    calls: Arc<AtomicUsize>,
}

impl GateProvider {
    fn new() -> Self {
        Self {
            entered: Arc::new(tokio::sync::Notify::new()),
            release: Arc::new(tokio::sync::Notify::new()),
            calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

impl LlmProvider for GateProvider {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        let calls = Arc::clone(&self.calls);
        Box::pin(async move {
            validate_request(&request, true)?;
            calls.fetch_add(1, Ordering::SeqCst);
            let first = futures::stream::once(async move {
                entered.notify_one();
                Ok(LlmEvent::Text(REPLY.to_owned()))
            });
            let rest = futures::stream::once(async move {
                release.notified().await;
                Ok(LlmEvent::Usage(Usage {
                    input: 10,
                    output: 5,
                }))
            })
            .chain(futures::stream::once(async {
                Ok(LlmEvent::End(FinishReason::Completed))
            }));
            Ok(Box::pin(first.chain(rest)) as LlmStream)
        })
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    evo: FakeEvolution,
    url_evo: String,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-turno-26h-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("test folder");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Loja Turno".to_owned(),
                slug: format!("loja-turno-{label}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Atendente Loja".to_owned(),
                    slug: "atendente-loja".to_owned(),
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                "{}",
                "# Attendant\n\nYou serve the store.",
                true,
            )
            .expect("writes the instructions");
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");

        let evo = FakeEvolution::default();
        let url_evo = start_fake_evolution(evo.clone()).await;
        Self {
            folder,
            store,
            org,
            agent,
            integration,
            evo,
            url_evo,
        }
    }

    fn channel(&self) -> EvolutionChannel {
        let client = EvolutionClient::new(
            ConfigEvolution::new(
                self.url_evo.clone(),
                INSTANCE,
                Secret::new(EVO_KEY.to_owned()),
            )
            .expect("fake Evolution configuration"),
        )
        .expect("fake Evolution client");
        EvolutionChannel {
            org: self.org,
            instance: INSTANCE.to_owned(),
            integration: self.integration,
            secret: Some(Secret::new(SECRET.to_owned())),
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }
    }

    fn flow(
        &self,
        registration: &Registry,
        scripts: Vec<Script>,
        options: FlowOptions,
    ) -> (Flow, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let provider: Arc<dyn LlmProvider> = fake.clone();
        let flow = self.flow_provider(registration, provider, options);
        (flow, fake)
    }

    fn flow_provider(
        &self,
        registration: &Registry,
        provider: Arc<dyn LlmProvider>,
        options: FlowOptions,
    ) -> Flow {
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
            MetricsTurn::register(registration).expect("turn metrics"),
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
            options,
            MetricsFlow::register(registration).expect("queue metrics"),
        );
        processor.attach_io(flow.clone());
        flow
    }

    async fn start_provider(&self, provider: Arc<dyn LlmProvider>) -> Server {
        let state = ServerState::new(Arc::clone(&self.store), HarnessConfig::default())
            .expect("server state")
            .with_evolution_channels(vec![self.channel()]);
        let flow = self.flow_provider(&state.registry, provider, FlowOptions::default());
        let state = state.with_turn(flow, Duration::from_millis(20));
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
        Server {
            base: format!("http://{address}"),
            client: Client::new(),
            org: self.org,
            llm: None,
            disable: Some(disable),
        }
    }

    async fn start(&self, scripts: Vec<Script>, enable_turn: bool) -> Server {
        self.start_with(scripts, enable_turn, FlowOptions::default())
            .await
    }

    async fn start_with(
        &self,
        scripts: Vec<Script>,
        enable_turn: bool,
        options: FlowOptions,
    ) -> Server {
        self.start_with_channels(scripts, enable_turn, options, Vec::new())
            .await
    }

    async fn start_with_channels(
        &self,
        scripts: Vec<Script>,
        enable_turn: bool,
        options: FlowOptions,
        extra_channels: Vec<EvolutionChannel>,
    ) -> Server {
        let mut channels = vec![self.channel()];
        channels.extend(extra_channels);
        let state = ServerState::new(Arc::clone(&self.store), HarnessConfig::default())
            .expect("server state")
            .with_evolution_channels(channels);
        let (state, llm) = if enable_turn {
            let (flow, llm) = self.flow(&state.registry, scripts, options);
            (state.with_turn(flow, Duration::from_millis(20)), Some(llm))
        } else {
            (state, None)
        };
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
        Server {
            base: format!("http://{address}"),
            client: Client::new(),
            org: self.org,
            llm,
            disable: Some(disable),
        }
    }

    fn derived_instance(&self) -> String {
        format!("poph-{}", self.integration.to_string().replace('-', ""))
    }

    fn derived_secret(&self, cipher: &CipherKey) -> String {
        cipher
            .webhook_secret(self.org, self.integration)
            .expose()
            .clone()
    }

    async fn start_db_channel(&self, scripts: Vec<Script>) -> Server {
        let cipher = CipherKey::derive(CIPHER_VALUE).expect("cipher key");
        let runtime = EvolutionRuntime::new(self.url_evo.clone(), Secret::new(EVO_KEY.to_owned()))
            .expect("Evolution runtime");
        let base_state = ServerState::new(Arc::clone(&self.store), HarnessConfig::default())
            .expect("server state")
            .with_evolution_runtime(runtime)
            .with_encryption_key(Some(cipher));
        let (flow, fake) = self.flow(&base_state.registry, scripts, FlowOptions::default());
        let state = base_state.with_turn(flow, Duration::from_millis(20));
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
        Server {
            base: format!("http://{address}"),
            client: Client::new(),
            org: self.org,
            llm: Some(fake),
            disable: Some(disable),
        }
    }

    fn conversation(&self) -> Option<ConversationId> {
        self.store
            .conversations()
            .list(self.org, None, Page::with_limit(10))
            .ok()?
            .first()
            .map(|conversation| conversation.id)
    }

    fn pending_inputs(&self) -> u64 {
        self.store
            .inbox()
            .count_pending(self.org)
            .expect("conta a fila de entrada")
    }

    fn outputs(&self, state: OutboxState) -> u64 {
        self.store
            .outbox()
            .count_by_state(self.org, state)
            .expect("counts the outbox")
    }

    fn turns(&self) -> Vec<poph_store::Turn> {
        match self.conversation() {
            Some(conversation) => self
                .store
                .turns()
                .list(self.org, conversation, Page::with_limit(50))
                .expect("lista os turnos"),
            None => Vec::new(),
        }
    }

    fn stored_replies(&self) -> Vec<String> {
        let Some(conversation) = self.conversation() else {
            return Vec::new();
        };
        self.store
            .messages()
            .list(self.org, conversation, Page::with_limit(100))
            .expect("lists the messages")
            .into_iter()
            .filter(|message| message.direction == Direction::Outbound)
            .map(|message| message.text)
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Server {
    base: String,
    client: Client,
    org: OrgId,
    llm: Option<Arc<FakeProvider>>,
    disable: Option<oneshot::Sender<()>>,
}

impl Server {
    async fn webhook(&self, body: Value) -> (StatusCode, Value) {
        let url = format!("{}/webhook/evolution/{}/{INSTANCE}", self.base, self.org);
        let response = self
            .client
            .post(url)
            .header(SECRET_HEADER, SECRET)
            .json(&body)
            .send()
            .await
            .expect("delivers the webhook");
        let status = response.status();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn webhook_to(&self, instance: &str, secret: &str, body: Value) -> (StatusCode, Value) {
        let url = format!("{}/webhook/evolution/{}/{instance}", self.base, self.org);
        let response = self
            .client
            .post(url)
            .header(SECRET_HEADER, secret)
            .json(&body)
            .send()
            .await
            .expect("delivers the webhook");
        let status = response.status();
        let value = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn metrics(&self) -> String {
        self.client
            .get(format!("{}/metrics", self.base))
            .send()
            .await
            .expect("reads the metrics")
            .text()
            .await
            .expect("metrics text")
    }

    fn llm_received(&self) -> usize {
        self.llm.as_ref().map_or(0, |llm| llm.received().len())
    }

    async fn disable(mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
}

fn info_line(logs: &str, text: &str) -> bool {
    logs.lines()
        .any(|line| line.contains(" INFO ") && line.contains(text))
}

fn metric_value(text: &str, name: &str) -> f64 {
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if parts.next() == Some(name)
            && let Some(value) = parts
                .next()
                .and_then(|raw_bytes| raw_bytes.parse::<f64>().ok())
        {
            return value;
        }
    }
    0.0
}

async fn wait(label: &str, mut condition: impl FnMut() -> bool) {
    for _ in 0..400 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let logs = logs_so_far();
    let cauda: String = logs
        .chars()
        .rev()
        .take(2500)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    panic!("did not happen in time: {label}\n--- log tail ---\n{cauda}");
}

fn text_event(id: &str, text: &str) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": INSTANCE,
        "apikey": EVO_KEY,
        "destination": "http://harness.test/webhook/evolution/x/store",
        "data": {
            "key": {"id": id, "remoteJid": JID, "fromMe": false},
            "pushName": "Test Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
}

fn device_event(id: &str, text: &str) -> Value {
    let mut body = text_event(id, text);
    body["data"]["key"]["fromMe"] = json!(true);
    body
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

#[tokio::test]
async fn client_message_becomes_reply_via_evolution_once() {
    let scenario = Scenario::new("feliz").await;
    let server = scenario.start(vec![response(REPLY)], true).await;

    let (status, _) = server.webhook(text_event("MSG-FELIZ-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);

    wait("the reply goes out through Evolution", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    assert_eq!(server.llm_received(), 1, "one turn, one call to the model");
    let sends = scenario.evo.sends();
    assert_eq!(sends.len(), 1, "the answer goes out once");
    assert_eq!(sends[0].apikey.as_deref(), Some(EVO_KEY));
    assert!(
        sends[0].body.to_string().contains(REPLY),
        "the sending carries the agent reply"
    );
    assert!(
        !sends[0].body.to_string().contains(EVO_KEY),
        "the key does not go in the sending body"
    );

    assert_eq!(scenario.pending_inputs(), 0);
    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Completed);
    assert_eq!(scenario.stored_replies(), vec![REPLY.to_owned()]);

    let logs = logs_so_far();
    assert!(
        info_line(&logs, "turn completed"),
        "the turn left an info line"
    );
    for forbidden in [QUESTION, REPLY, PHONE, JID, EVO_KEY, SECRET] {
        assert!(
            !logs.contains(forbidden),
            "log may not contain `{forbidden}`"
        );
    }

    server.disable().await;
}

#[tokio::test]
async fn redelivery_of_same_event_does_not_open_second_turn() {
    let scenario = Scenario::new("reentrega").await;
    let server = scenario.start(vec![response(REPLY)], true).await;

    let (_, first_one) = server.webhook(text_event("MSG-REENT-1", QUESTION)).await;
    assert_eq!(first_one["situation"], "new");
    wait("the first reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    let (status, second_one) = server.webhook(text_event("MSG-REENT-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second_one["situation"], "duplicate");
    tokio::time::sleep(Duration::from_millis(300)).await;

    assert_eq!(
        server.llm_received(),
        1,
        "the redelivery does not open a turn"
    );
    assert_eq!(
        scenario.evo.sends().len(),
        1,
        "the redelivery does not generate a second sending"
    );
    assert_eq!(scenario.stored_replies().len(), 1);

    server.disable().await;
}

#[tokio::test]
async fn transferred_conversation_does_not_reply_and_closes_with_reason() {
    let scenario = Scenario::new("transferida").await;
    let server = scenario
        .start(
            vec![response(REPLY), response("this must not go out")],
            true,
        )
        .await;

    server.webhook(text_event("MSG-TRANS-1", QUESTION)).await;
    wait("the first reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    let conversation = scenario.conversation().expect("a conversa existe");
    let current = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    scenario
        .store
        .conversations()
        .change_status(
            scenario.org,
            conversation,
            current.version,
            ConversationStatus::Transferred,
            None,
        )
        .expect("transfere a conversa");

    server
        .webhook(text_event("MSG-TRANS-2", "I am waiting for someone"))
        .await;
    wait("the entry to be completed", || {
        scenario.pending_inputs() == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    assert_eq!(
        server.llm_received(),
        1,
        "a transferred one does not call the model again"
    );
    assert_eq!(
        scenario.evo.sends().len(),
        1,
        "nothing goes out after the transfer"
    );
    assert_eq!(scenario.outputs(OutboxState::Pending), 0);
    let turns = scenario.turns();
    let last = turns.last().expect("there is a turn");
    assert_eq!(last.state, TurnState::Skipped);
    assert!(
        last.error
            .as_deref()
            .unwrap_or_default()
            .contains("does not answer"),
        "the reason is recorded in the turn"
    );
    assert_eq!(scenario.stored_replies().len(), 1);

    server.disable().await;
}

#[tokio::test]
async fn closed_conversation_reopens_and_turn_replies() {
    let scenario = Scenario::new("reaberta").await;
    let server = scenario
        .start(vec![response(REPLY), response("the reopened reply")], true)
        .await;

    server.webhook(text_event("MSG-REOPEN-1", QUESTION)).await;
    wait("the first reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    let conversation = scenario.conversation().expect("the conversation exists");
    let current = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    scenario
        .store
        .conversations()
        .change_status(
            scenario.org,
            conversation,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");

    let (status, _) = server
        .webhook(text_event("MSG-REOPEN-2", "are you still there?"))
        .await;
    assert_eq!(status, StatusCode::OK);
    wait("the reply to the reopened conversation goes out", || {
        scenario.outputs(OutboxState::Sent) == 2
    })
    .await;

    assert_eq!(
        scenario.conversation(),
        Some(conversation),
        "the same conversation was reused"
    );
    let listed = scenario
        .store
        .conversations()
        .list(scenario.org, None, Page::with_limit(10))
        .expect("lists the conversations");
    assert_eq!(listed.len(), 1, "no new conversation was created");
    let after = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    assert_eq!(after.status, ConversationStatus::Open);
    assert_eq!(
        server.llm_received(),
        2,
        "the turn ran again after reopening"
    );
    assert_eq!(
        scenario.stored_replies(),
        vec![REPLY.to_owned(), "the reopened reply".to_owned()]
    );
    let turns = scenario.turns();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].state, TurnState::Completed);
    assert_eq!(scenario.pending_inputs(), 0);

    server.disable().await;
}

#[tokio::test]
async fn device_echo_on_closed_conversation_is_discarded_over_http() {
    let scenario = Scenario::new("device-echo-http").await;
    scenario
        .store
        .matrix()
        .enable(scenario.org)
        .expect("enables the Matrix module of the org");
    let server = scenario.start(vec![response(REPLY)], false).await;
    let conversation = scenario
        .store
        .conversations()
        .create(
            scenario.org,
            NewConversation {
                agent_id: scenario.agent,
                integration_id: Some(scenario.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    let turn = poph_types::TurnId::generate();
    scenario
        .store
        .messages()
        .write(
            scenario.org,
            poph_store::NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
        )
        .expect("records the reply");
    let current = scenario
        .store
        .conversations()
        .get(scenario.org, conversation.id)
        .expect("reads the conversation");
    scenario
        .store
        .conversations()
        .change_status(
            scenario.org,
            conversation.id,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");
    let now_ms = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    rusqlite::Connection::open(scenario.store.harness_path())
        .expect("opens the database to seed")
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, last_error, created_at, sent_at, message_id)
             VALUES (?1, ?2, ?3, ?4, 0, 'text', ?5, 'sending', 1, NULL, ?6, NULL, NULL)",
            rusqlite::params![
                poph_types::OutboxId::generate().to_string(),
                scenario.org.to_string(),
                conversation.id.to_string(),
                turn.to_string(),
                "{\"text\":\"hi\"}",
                now_ms,
            ],
        )
        .expect("seeds the sending item");
    let (status, body) = server
        .webhook(device_event("MSG-ECHO-HTTP-1", "typed on the phone"))
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["effect"], "echo");
    assert_eq!(server.llm_received(), 0, "the model is not called");
    let listed = scenario
        .store
        .conversations()
        .list(scenario.org, None, Page::with_limit(10))
        .expect("lists the conversations");
    assert_eq!(listed.len(), 1, "no new conversation was created");
    assert_eq!(listed[0].status, ConversationStatus::Closed);
    let stored = scenario
        .store
        .messages()
        .list(scenario.org, conversation.id, Page::with_limit(20))
        .expect("lists the messages");
    assert_eq!(stored.len(), 1, "the echo text is not stored");

    server.disable().await;
}

#[tokio::test]
async fn device_message_is_not_answered_by_agent() {
    let scenario = Scenario::new("device").await;
    scenario
        .store
        .matrix()
        .enable(scenario.org)
        .expect("enables the Matrix module of the org");
    let server = scenario
        .start(
            vec![response(REPLY), response("this must not go out")],
            true,
        )
        .await;

    let (status, body) = server.webhook(device_event("MSG-AP-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["effect"], "device");
    assert_eq!(body["situation"], "new");

    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(server.llm_received(), 0, "the model is not called");
    assert!(
        scenario.evo.sends().is_empty(),
        "nothing goes out to the customer"
    );
    assert_eq!(
        scenario.pending_inputs(),
        0,
        "the device message does not enter the turn queue"
    );
    assert_eq!(scenario.outputs(OutboxState::Pending), 0, "empty outbox");
    assert!(scenario.turns().is_empty(), "nenhum turno aberto");

    let conversation = scenario.conversation().expect("a conversa existe no banco");
    let stored = scenario
        .store
        .messages()
        .list(scenario.org, conversation, Page::with_limit(20))
        .expect("lists the messages");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].direction, Direction::Outbound);
    assert_eq!(stored[0].origin, Origin::Device);
    assert!(stored[0].turn_id.is_none());

    server.webhook(text_event("MSG-AP-2", QUESTION)).await;
    wait("the entry to be completed", || {
        scenario.pending_inputs() == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        server.llm_received(),
        0,
        "a conversation transferred by the device does not call the model"
    );
    assert_eq!(
        scenario.evo.sends().len(),
        0,
        "nothing goes out after the pause"
    );
    let turns = scenario.turns();
    let last = turns.last().expect("there is a turn");
    assert_eq!(last.state, TurnState::Skipped);

    server.disable().await;
}

#[tokio::test]
async fn inactive_integration_does_not_reply_and_closes_with_reason() {
    let scenario = Scenario::new("inativa").await;
    let server = scenario.start(vec![response(REPLY)], true).await;

    let current = scenario
        .store
        .get_integration(scenario.org, scenario.agent, scenario.integration)
        .expect("reads the integration");
    scenario
        .store
        .update_integration(
            scenario.org,
            scenario.agent,
            scenario.integration,
            poph_store::IntegrationChange {
                version: current.version,
                status: Some("inactive"),
                ..Default::default()
            },
        )
        .expect("disables the integration");

    let (status, _) = server.webhook(text_event("MSG-INAT-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK, "the delivery is accepted");
    wait("the entry to be completed", || {
        scenario.pending_inputs() == 0
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    assert_eq!(
        server.llm_received(),
        0,
        "an inactive integration does not call the model"
    );
    assert!(
        scenario.evo.sends().is_empty(),
        "nothing goes out through Evolution"
    );
    assert_eq!(scenario.outputs(OutboxState::Pending), 0);
    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Skipped);
    assert!(
        turns[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("not answered"),
        "the reason is recorded in the turn"
    );
    assert_eq!(
        scenario.stored_replies().len(),
        0,
        "the customer message does not generate a reply"
    );
    let logs = logs_so_far();
    assert!(
        info_line(&logs, "turn without a reply"),
        "the reason for not answering goes out in the log, at info"
    );
    assert!(
        !logs.contains(QUESTION),
        "the customer text does not go to the log"
    );

    server.disable().await;
}

#[tokio::test]
async fn without_turn_message_stays_queued_and_is_answered_on_start() {
    let scenario = Scenario::new("without-turn").await;

    let stopped = scenario.start(Vec::new(), false).await;
    let (status, _) = stopped.webhook(text_event("MSG-FILA-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);
    wait("a mensagem entrar na fila", || {
        scenario.pending_inputs() == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        scenario.pending_inputs(),
        1,
        "the message goes on in the queue, without being lost"
    );
    assert!(scenario.evo.sends().is_empty());
    stopped.disable().await;

    let server = scenario.start(vec![response(REPLY)], true).await;
    wait("a resposta da fila sair", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    assert_eq!(server.llm_received(), 1);
    assert_eq!(scenario.evo.sends().len(), 1);
    assert_eq!(scenario.pending_inputs(), 0);

    server.disable().await;
}

#[tokio::test]
async fn reply_stuck_in_sending_after_crash_goes_out_on_start() {
    let scenario = Scenario::new("queda").await;

    let conversation = scenario
        .store
        .conversations()
        .create(
            scenario.org,
            NewConversation {
                agent_id: scenario.agent,
                integration_id: Some(scenario.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(PHONE.to_owned()),
                target_department: None,
            },
        )
        .expect("opens the conversation")
        .id;
    let turn = scenario
        .store
        .turns()
        .start(scenario.org, conversation, Some(scenario.agent))
        .expect("opens the turn");
    let (_, item) = scenario
        .store
        .outbox()
        .enqueue(
            scenario.org,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn.id,
                seq: 1,
                kind: "text".to_owned(),
                content_json: json!({"text": REPLY}).to_string(),
            },
        )
        .expect("queues the reply");
    scenario
        .store
        .outbox()
        .start_send(scenario.org, item.id)
        .expect("marks as sending");
    assert_eq!(scenario.outputs(OutboxState::Sending), 1);

    let server = scenario.start(Vec::new(), false).await;
    wait("the resumed reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    let sends = scenario.evo.sends();
    assert_eq!(sends.len(), 1, "goes out once, on the resume");
    assert!(sends[0].body.to_string().contains(REPLY));

    server.disable().await;
}

#[tokio::test]
async fn interrupted_turn_after_crash_resumes_once_on_start() {
    let scenario = Scenario::new("queda-turno").await;

    let delivery = scenario
        .store
        .inbox()
        .receive_from_channel(
            scenario.org,
            poph_store::NewChannelInboxItem {
                integration_id: scenario.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-QUEDA-TURNO".to_owned(),
                peer: PHONE.to_owned(),
                event_json: json!({"text": QUESTION}).to_string(),
                text: QUESTION.to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("entrega do processo anterior");
    let conversation = delivery.message.conversation_id;
    let interrupted_turn = scenario
        .store
        .turns()
        .start(scenario.org, conversation, Some(scenario.agent))
        .expect("turn of the previous process");

    let server = scenario
        .start(vec![response(REPLY), response(REPLY)], true)
        .await;
    wait("the resumed reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    let stored = scenario
        .store
        .turns()
        .get(scenario.org, interrupted_turn.id)
        .expect("turno interrompido");
    assert_eq!(stored.state, TurnState::Failed);
    assert_eq!(
        stored.error.as_deref(),
        Some(poph_server::turn_input::INTERRUPTED_REASON)
    );

    assert_eq!(server.llm_received(), 1);
    assert_eq!(scenario.stored_replies(), vec![REPLY.to_owned()]);
    assert_eq!(
        scenario.evo.sends().len(),
        1,
        "goes out once, on the resume"
    );
    assert_eq!(scenario.pending_inputs(), 0);
    assert_eq!(
        scenario.outputs(OutboxState::Sending),
        0,
        "nothing stuck in sending"
    );

    let (status, _) = server.webhook(text_event("MSG-QUEDA-2", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);
    wait("a segunda resposta sair", || {
        scenario.outputs(OutboxState::Sent) == 2
    })
    .await;
    assert_eq!(scenario.stored_replies().len(), 2);

    server.disable().await;
}

#[tokio::test]
async fn turn_metrics_appear_in_metrics() {
    let scenario = Scenario::new("metricas").await;
    let server = scenario.start(vec![response(REPLY)], true).await;

    server.webhook(text_event("MSG-MET-1", QUESTION)).await;
    wait("a resposta sair", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    let text = server.metrics().await;
    assert_eq!(metric_value(&text, "poph_turns_started_total"), 1.0);
    assert_eq!(metric_value(&text, "poph_turns_finished_total"), 1.0);
    assert_eq!(metric_value(&text, "poph_turns_faulty_total"), 0.0);

    server.disable().await;
}

fn provider_failure() -> Script {
    Script::Failure(poph_core::llm::LlmError::Unavailable {
        attempts: 3,
        last_error: "503 unavailable".to_owned(),
    })
}

#[tokio::test]
async fn model_failure_retries_and_reply_goes_out_once_via_evolution() {
    let scenario = Scenario::new("falha-repete").await;
    let options = FlowOptions::default().with_failure_model(3, Duration::from_millis(50));
    let server = scenario
        .start_with(
            vec![provider_failure(), provider_failure(), response(REPLY)],
            true,
            options,
        )
        .await;

    let (status, _) = server.webhook(text_event("MSG-FALHA-1", QUESTION)).await;
    assert_eq!(status, StatusCode::OK);

    wait("the reply goes out after the retries", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    assert_eq!(server.llm_received(), 3, "one call per attempt");
    let sends = scenario.evo.sends();
    assert_eq!(sends.len(), 1, "the answer goes out once");
    assert!(sends[0].body.to_string().contains(REPLY));
    assert_eq!(scenario.pending_inputs(), 0);
    let turns = scenario.turns();
    assert_eq!(
        turns
            .iter()
            .filter(|t| t.state == TurnState::Failed)
            .count(),
        2
    );
    assert_eq!(scenario.stored_replies(), vec![REPLY.to_owned()]);

    let metrics = server.metrics().await;
    assert_eq!(
        metric_value(&metrics, "poph_turns_model_failure_deferred_total"),
        2.0
    );
    assert_eq!(
        metric_value(&metrics, "poph_turns_model_failure_definitive_total"),
        0.0
    );
    let logs = logs_so_far();
    assert!(
        logs.contains("model failure: message deferred for a new attempt"),
        "the deferral left a line"
    );
    for forbidden in [QUESTION, REPLY, PHONE, JID, EVO_KEY, SECRET] {
        assert!(
            !logs.contains(forbidden),
            "log may not contain `{forbidden}`"
        );
    }

    server.disable().await;
}

#[tokio::test]
async fn model_failure_exhausted_sends_nothing_and_logs_reason() {
    let scenario = Scenario::new("falha-esgota").await;
    let options = FlowOptions::default().with_failure_model(3, Duration::from_millis(50));
    let server = scenario
        .start_with(
            vec![provider_failure(), provider_failure(), provider_failure()],
            true,
            options,
        )
        .await;

    server.webhook(text_event("MSG-ESGOTA-1", QUESTION)).await;

    wait("the entry leaves the queue after the last attempt", || {
        scenario.pending_inputs() == 0
    })
    .await;

    assert_eq!(server.llm_received(), 3);
    assert!(scenario.evo.sends().is_empty(), "nothing was sent");
    assert!(scenario.stored_replies().is_empty());
    assert_eq!(scenario.outputs(OutboxState::Sent), 0);

    let metrics = server.metrics().await;
    assert_eq!(
        metric_value(&metrics, "poph_turns_model_failure_definitive_total"),
        1.0
    );
    let logs = logs_so_far();
    assert!(
        logs.contains("attempts exhausted; message completed without a reply"),
        "the final failure left a line"
    );
    for forbidden in [QUESTION, PHONE, JID, EVO_KEY, SECRET] {
        assert!(
            !logs.contains(forbidden),
            "log may not contain `{forbidden}`"
        );
    }

    server.disable().await;
}

#[tokio::test]
async fn provider_refusal_401_does_not_retry_warns_operation_and_sends_nothing() {
    let scenario = Scenario::new("recusa-401").await;
    let options = FlowOptions::default().with_failure_model(3, Duration::from_millis(50));
    let server = scenario
        .start_with(
            vec![Script::Failure(poph_core::llm::LlmError::Rejected {
                status: 401,
                message: "chave recusada".to_owned(),
            })],
            true,
            options,
        )
        .await;

    server.webhook(text_event("MSG-401-1", QUESTION)).await;
    wait("a entrada sair da fila na primeira tentativa", || {
        scenario.pending_inputs() == 0
    })
    .await;

    assert_eq!(server.llm_received(), 1, "the refusal is not retried");
    assert!(scenario.evo.sends().is_empty(), "nothing was sent");
    assert!(scenario.stored_replies().is_empty());

    let metrics = server.metrics().await;
    assert_eq!(
        metric_value(&metrics, "poph_turns_model_failure_refused_total"),
        1.0
    );
    assert_eq!(
        metric_value(&metrics, "poph_turns_model_failure_deferred_total"),
        0.0
    );
    let logs = logs_so_far();
    assert!(
        logs.contains("provider refused the request"),
        "the refusal notice appeared in the log"
    );
    for forbidden in [QUESTION, REPLY, PHONE, JID, EVO_KEY, SECRET] {
        assert!(
            !logs.contains(forbidden),
            "log may not contain `{forbidden}`"
        );
    }

    server.disable().await;
}

#[tokio::test]
async fn database_channel_without_declared_instance_replies_through_evolution() {
    let scenario = Scenario::new("db-channel").await;
    let cipher = CipherKey::derive(CIPHER_VALUE).expect("cipher key");
    let secret = scenario.derived_secret(&cipher);
    let instance = scenario.derived_instance();
    let server = scenario.start_db_channel(vec![response(REPLY)]).await;

    let (status, _) = server
        .webhook_to(&instance, &secret, text_event("MSG-DB-1", QUESTION))
        .await;
    assert_eq!(status, StatusCode::OK);

    wait("the reply goes out through Evolution", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;

    assert_eq!(scenario.pending_inputs(), 0, "the inbox row was consumed");
    assert_eq!(server.llm_received(), 1, "one turn, one call to the model");
    let sends = scenario.evo.sends();
    assert_eq!(sends.len(), 1, "the answer reaches the fake Evolution once");
    assert_eq!(sends[0].apikey.as_deref(), Some(EVO_KEY));
    assert!(
        sends[0].body.to_string().contains(REPLY),
        "the sending carries the agent reply"
    );
    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Completed);
    assert_eq!(scenario.stored_replies(), vec![REPLY.to_owned()]);

    server.disable().await;
}

#[tokio::test]
async fn no_assistant_channel_gets_zero_model_calls_while_assistant_channel_replies() {
    let scenario = Scenario::new("no-assistant-zero-llm").await;
    let department = scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    let channel = scenario
        .store
        .create_org_integration(
            scenario.org,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "department_id": department.id.to_string() }),
            None,
        )
        .expect("creates the channel without an assistant");
    let no_assistant_integration: IntegrationId =
        channel.id.parse().expect("no assistant integration id");
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            scenario.url_evo.clone(),
            "without-assistant",
            Secret::new(EVO_KEY.to_owned()),
        )
        .expect("fake Evolution configuration"),
    )
    .expect("fake Evolution client");
    let no_assistant_channel = EvolutionChannel {
        org: scenario.org,
        instance: "without-assistant".to_owned(),
        integration: no_assistant_integration,
        secret: Some(Secret::new(SECRET.to_owned())),
        client: Some(client),
        attachment_limit: ATTACHMENT_CAP,
    };
    let server = scenario
        .start_with_channels(
            vec![response(REPLY)],
            true,
            FlowOptions::default(),
            vec![no_assistant_channel],
        )
        .await;

    for index in 0..3 {
        let mut body = text_event(&format!("MSG-NO-ASSIST-{index}"), QUESTION);
        body["instance"] = json!("without-assistant");
        let (status, value) = server.webhook_to("without-assistant", SECRET, body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        assert_eq!(value["situation"], "new");
    }
    assert_eq!(
        scenario.pending_inputs(),
        0,
        "no inbox item is left pending"
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        server.llm_received(),
        0,
        "no model call on the no-assistant channel"
    );

    let (status, _) = server
        .webhook(text_event("MSG-ASSIST-REGRESSION", QUESTION))
        .await;
    assert_eq!(status, StatusCode::OK);
    wait("the channel with an assistant still replies", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    assert_eq!(
        server.llm_received(),
        1,
        "only the assistant channel called the model"
    );
    let sends = scenario.evo.sends();
    assert_eq!(sends.len(), 1);
    assert!(sends[0].body.to_string().contains(REPLY));

    let conn =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens the database");
    let conversation_id: String = conn
        .query_row(
            "SELECT id FROM conversations WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![
                scenario.org.to_string(),
                no_assistant_integration.to_string()
            ],
            |row| row.get(0),
        )
        .expect("the no-assistant conversation");
    let turns: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE conversation_id = ?1",
            [&conversation_id],
            |row| row.get(0),
        )
        .expect("counts the turns");
    assert_eq!(turns, 0);
    let outbox: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE conversation_id = ?1",
            [&conversation_id],
            |row| row.get(0),
        )
        .expect("counts the outbox");
    assert_eq!(outbox, 0);
    let inbox_pending: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inbox
              WHERE integration_id = ?1 AND processed_at IS NULL",
            [no_assistant_integration.to_string()],
            |row| row.get(0),
        )
        .expect("counts the pending inbox");
    assert_eq!(inbox_pending, 0);
    let status: String = conn
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [&conversation_id],
            |row| row.get(0),
        )
        .expect("reads the status");
    assert_eq!(status, "transferred");
    server.disable().await;
}

struct MemberConversation {
    id: String,
    status: String,
    agent_id: String,
    assignee_id: Option<String>,
    target_department_id: Option<String>,
}

#[tokio::test]
async fn member_owned_channel_gets_assigned_owner_zero_model_calls_and_no_outbox() {
    let scenario = Scenario::new("member-zero-llm").await;
    let channel = scenario
        .store
        .create_org_integration(
            scenario.org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member-owned channel");
    let anchor = channel.agent_id;
    let member_integration: IntegrationId = channel.id.parse().expect("member integration id");
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            scenario.url_evo.clone(),
            "member-line",
            Secret::new(EVO_KEY.to_owned()),
        )
        .expect("fake Evolution configuration"),
    )
    .expect("fake Evolution client");
    let member_channel = EvolutionChannel {
        org: scenario.org,
        instance: "member-line".to_owned(),
        integration: member_integration,
        secret: Some(Secret::new(SECRET.to_owned())),
        client: Some(client),
        attachment_limit: ATTACHMENT_CAP,
    };
    let server = scenario
        .start_with_channels(
            vec![response(REPLY)],
            true,
            FlowOptions::default(),
            vec![member_channel],
        )
        .await;

    for index in 0..3 {
        let mut body = text_event(&format!("MSG-MEMBER-{index}"), QUESTION);
        body["instance"] = json!("member-line");
        let (status, value) = server.webhook_to("member-line", SECRET, body).await;
        assert_eq!(status, StatusCode::OK, "{value}");
        assert_eq!(value["situation"], "new");
    }
    assert_eq!(
        scenario.pending_inputs(),
        0,
        "no inbox item is left pending"
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(
        server.llm_received(),
        0,
        "no model call on the member-owned channel"
    );

    let (status, _) = server
        .webhook(text_event("MSG-MEMBER-ASSIST-REGRESSION", QUESTION))
        .await;
    assert_eq!(status, StatusCode::OK);
    wait("the channel with an assistant still replies", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    assert_eq!(
        server.llm_received(),
        1,
        "only the assistant channel called the model"
    );

    let conn =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("opens the database");
    let rows: Vec<MemberConversation> = conn
        .prepare(
            "SELECT id, status, agent_id, assignee_id, target_department_id
               FROM conversations WHERE org_id = ?1 AND integration_id = ?2",
        )
        .expect("prepares the conversation query")
        .query_map(
            rusqlite::params![scenario.org.to_string(), member_integration.to_string()],
            |row| {
                Ok(MemberConversation {
                    id: row.get(0)?,
                    status: row.get(1)?,
                    agent_id: row.get(2)?,
                    assignee_id: row.get(3)?,
                    target_department_id: row.get(4)?,
                })
            },
        )
        .expect("queries the member conversations")
        .collect::<Result<Vec<_>, _>>()
        .expect("reads the member conversations");
    assert_eq!(rows.len(), 1, "the member contact keeps one conversation");
    let conversation = &rows[0];
    assert_eq!(conversation.status, "transferred");
    assert_eq!(conversation.agent_id, anchor.to_string());
    assert_eq!(conversation.assignee_id.as_deref(), Some("user:alice"));
    assert_eq!(conversation.target_department_id, None);
    let conversation_id = &conversation.id;
    let turns: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE conversation_id = ?1",
            [conversation_id],
            |row| row.get(0),
        )
        .expect("counts the turns");
    assert_eq!(turns, 0);
    let outbox: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE conversation_id = ?1",
            [conversation_id],
            |row| row.get(0),
        )
        .expect("counts the outbox");
    assert_eq!(outbox, 0);
    let pending: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inbox
              WHERE integration_id = ?1 AND processed_at IS NULL",
            [member_integration.to_string()],
            |row| row.get(0),
        )
        .expect("counts the pending inbox");
    assert_eq!(pending, 0);
    server.disable().await;
}

fn device_event_at(id: &str, text: &str, timestamp_secs: i64) -> Value {
    let mut body = device_event(id, text);
    body["data"]["messageTimestamp"] = json!(timestamp_secs);
    body
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[tokio::test]
async fn v2_p1_phone_message_pauses_ai_and_next_customer_is_skipped() {
    let scenario = Scenario::new("v2-p1-pause").await;
    let server = scenario
        .start(
            vec![response(REPLY), response("this must not go out")],
            true,
        )
        .await;
    server.webhook(text_event("MSG-V2-P1-1", QUESTION)).await;
    wait("first reply goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    assert_eq!(server.llm_received(), 1);
    let conversation = scenario.conversation().expect("conversation exists");
    let before = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads conversation");

    let (status, body) = server
        .webhook(device_event("MSG-V2-P1-DEV", "answered on the phone"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    assert_eq!(body["situation"], "new", "{body}");
    let after = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads conversation");
    assert_eq!(after.status, ConversationStatus::Transferred);
    assert_eq!(after.version, before.version + 1);
    let assignment = scenario
        .store
        .conversations()
        .assignments(scenario.org, &[conversation])
        .expect("assignments")
        .remove(&conversation)
        .expect("assignment row");
    assert_eq!(assignment.assignee_id, None);
    let audit: (String, String) = rusqlite::Connection::open(scenario.store.harness_path())
        .expect("database")
        .query_row(
            "SELECT action, detail_json FROM audit_log
              WHERE org_id = ?1 AND entity_id = ?2 ORDER BY created_at DESC, rowid DESC LIMIT 1",
            rusqlite::params![scenario.org.to_string(), conversation.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("audit");
    assert_eq!(audit.0, "device_takeover");
    let detail: Value = serde_json::from_str(&audit.1).expect("detail json");
    assert_eq!(detail["transferred"], true);
    assert!(detail["message_id"].as_str().is_some());
    assert_eq!(scenario.pending_inputs(), 0);
    assert_eq!(scenario.turns().len(), 1);
    assert_eq!(scenario.evo.sends().len(), 1);

    server
        .webhook(text_event("MSG-V2-P1-2", "customer after phone"))
        .await;
    wait("next customer turn skipped", || {
        scenario.pending_inputs() == 0
            && scenario
                .turns()
                .iter()
                .any(|turn| turn.state == TurnState::Skipped)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(server.llm_received(), 1, "the model is not called again");
    assert_eq!(scenario.evo.sends().len(), 1, "no second reply");
    let turns = scenario.turns();
    assert_eq!(turns.last().expect("last turn").state, TurnState::Skipped);
    server.disable().await;
}

async fn run_turn_pause_parity(label: &str, phone: bool) -> (usize, usize, Vec<String>, usize) {
    let scenario = Scenario::new(label).await;
    let gate = GateProvider::new();
    let provider: Arc<dyn LlmProvider> = Arc::new(gate.clone());
    let server = scenario.start_provider(provider).await;

    server
        .webhook(text_event(&format!("MSG-{label}-1"), QUESTION))
        .await;
    tokio::time::timeout(Duration::from_secs(5), gate.entered.notified())
        .await
        .expect("model call enters");

    if phone {
        let (status, body) = server
            .webhook(device_event(&format!("MSG-{label}-DEV"), "phone pause"))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["effect"], "device", "{body}");
    } else {
        let conversation = scenario.conversation().expect("conversation");
        scenario
            .store
            .messages()
            .register_response_human_message(
                scenario.org,
                conversation,
                poph_store::NewHumanMessage {
                    client_message_id: &format!("console-{label}-1"),
                    raw_text: "console reply",
                    sent_text: "console reply",
                    author_id: "user:attendant",
                    author_name: "Attendant",
                    attachment_ids: &[],
                },
                None,
            )
            .expect("console message during the turn");
    }
    server
        .webhook(text_event(&format!("MSG-{label}-2"), "queued question"))
        .await;
    gate.release.notify_one();
    let expected_sends = if phone { 1 } else { 2 };
    wait("first reply and queued turn settle", || {
        scenario.outputs(OutboxState::Sent) as usize >= expected_sends
            && scenario.pending_inputs() == 0
            && scenario
                .turns()
                .iter()
                .any(|turn| turn.state == TurnState::Skipped)
    })
    .await;

    let conversation = scenario.conversation().expect("conversation");
    let state = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("conversation state");
    assert_eq!(state.status, ConversationStatus::Transferred);

    server
        .webhook(text_event(&format!("MSG-{label}-3"), "after pause"))
        .await;
    wait("third message settles as skipped", || {
        scenario.pending_inputs() == 0 && scenario.turns().len() >= 3
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let calls = gate.calls.load(Ordering::SeqCst);
    let sends = scenario
        .evo
        .sends()
        .iter()
        .filter(|send| send.body.to_string().contains(REPLY))
        .count();
    let mut states: Vec<String> = scenario
        .turns()
        .iter()
        .map(|turn| turn.state.as_text().to_owned())
        .collect();
    states.sort();
    let replies = scenario
        .stored_replies()
        .into_iter()
        .filter(|text| text == REPLY)
        .count();
    server.disable().await;
    (calls, sends, states, replies)
}

#[tokio::test]
async fn v2_p2_running_turn_and_queued_message_match_console_pause() {
    let phone = run_turn_pause_parity("v2-p2-phone", true).await;
    let console = run_turn_pause_parity("v2-p2-console", false).await;
    assert_eq!(phone.0, 1, "one model call, the running turn");
    assert_eq!(phone.1, 1, "the running reply goes out once");
    assert_eq!(phone.3, 1, "one agent reply stored");
    assert_eq!(
        phone.2.iter().filter(|state| *state == "skipped").count(),
        2
    );
    assert_eq!(phone.0, console.0, "same model calls as Console");
    assert_eq!(phone.1, console.1, "same agent reply sends as Console");
    assert_eq!(phone.2, console.2, "same turn states as Console");
    assert_eq!(phone.3, console.3, "same agent replies as Console");
}

#[tokio::test]
async fn v2_p6_resume_after_handback_and_close() {
    let scenario = Scenario::new("v2-p6-resume").await;
    let server = scenario
        .start(
            vec![response(REPLY), response(REPLY), response(REPLY)],
            true,
        )
        .await;
    server.webhook(text_event("MSG-V2-P6-1", QUESTION)).await;
    wait("first reply", || scenario.outputs(OutboxState::Sent) == 1).await;
    let conversation = scenario.conversation().expect("conversation");
    let (status, body) = server
        .webhook(device_event_at(
            "MSG-V2-P6-DEV-1",
            "phone pause",
            now_secs(),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    server
        .webhook(text_event("MSG-V2-P6-2", "while paused"))
        .await;
    wait("paused customer skipped", || {
        scenario.pending_inputs() == 0
            && scenario
                .turns()
                .iter()
                .any(|turn| turn.state == TurnState::Skipped)
    })
    .await;
    assert_eq!(server.llm_received(), 1);

    scenario
        .store
        .conversations()
        .handback_audited(scenario.org, conversation, "user:attendant".to_owned())
        .expect("handback");
    let (status, repeat) = server
        .webhook(device_event_at(
            "MSG-V2-P6-DEV-1",
            "phone pause",
            now_secs(),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{repeat}");
    assert_eq!(repeat["situation"], "duplicate", "{repeat}");
    let open = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("conversation");
    assert_eq!(open.status, ConversationStatus::Open);
    server
        .webhook(text_event("MSG-V2-P6-3", "after handback"))
        .await;
    wait("reply after handback", || {
        server.llm_received() == 2 && scenario.outputs(OutboxState::Sent) == 2
    })
    .await;

    let (status, body) = server
        .webhook(device_event_at(
            "MSG-V2-P6-DEV-2",
            "phone pause again",
            now_secs(),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "device", "{body}");
    let current = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("conversation");
    scenario
        .store
        .conversations()
        .close_audited(
            scenario.org,
            conversation,
            current.version,
            "user:attendant".to_owned(),
        )
        .expect("close");
    server
        .webhook(text_event("MSG-V2-P6-4", "after close"))
        .await;
    wait("reply after close", || {
        server.llm_received() == 3 && scenario.outputs(OutboxState::Sent) == 3
    })
    .await;
    let reopened = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    server.disable().await;
}

#[tokio::test]
async fn v2_p4_echo_keeps_ai_active_for_next_customer() {
    let scenario = Scenario::new("v2-p4-echo-active").await;
    let server = scenario
        .start(vec![response(REPLY), response(REPLY)], true)
        .await;
    server
        .webhook(text_event("MSG-V2-ECHO-ACT-1", QUESTION))
        .await;
    wait("first reply", || scenario.outputs(OutboxState::Sent) == 1).await;
    let conversation = scenario.conversation().expect("conversation");
    let outbox_id = poph_types::OutboxId::generate().to_string();
    let turn_id = poph_types::TurnId::generate().to_string();
    rusqlite::Connection::open(scenario.store.harness_path())
        .expect("database")
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, 'text', '{\"text\":\"**echo hello**\"}',
                 'sending', 0, ?5)",
            rusqlite::params![
                outbox_id,
                scenario.org.to_string(),
                conversation.to_string(),
                turn_id,
                scenario.store.now(),
            ],
        )
        .expect("inserts pending echo");
    let (status, body) = server
        .webhook(device_event("MSG-V2-ECHO-ACT-DEV", "*echo hello*"))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["effect"], "echo", "{body}");
    let state = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("conversation");
    assert_eq!(state.status, ConversationStatus::Open);
    server
        .webhook(text_event("MSG-V2-ECHO-ACT-2", "customer after echo"))
        .await;
    wait("reply after echo", || {
        server.llm_received() == 2 && scenario.pending_inputs() == 0 && scenario.turns().len() >= 2
    })
    .await;
    assert!(
        scenario
            .turns()
            .iter()
            .all(|turn| turn.state == TurnState::Completed)
    );
    server.disable().await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LineAssistant {
    None,
    Other,
    Inactive,
}

struct ActiveAssistantSetup {
    assistant: AgentId,
    line_agent: Option<AgentId>,
    line: IntegrationId,
    instance: String,
    phone: String,
    conversation: ConversationId,
}

fn channel_for(
    scenario: &Scenario,
    integration: IntegrationId,
    instance: &str,
) -> EvolutionChannel {
    let client = EvolutionClient::new(
        ConfigEvolution::new(
            scenario.url_evo.clone(),
            instance,
            Secret::new(EVO_KEY.to_owned()),
        )
        .expect("fake Evolution configuration"),
    )
    .expect("fake Evolution client");
    EvolutionChannel {
        org: scenario.org,
        instance: instance.to_owned(),
        integration,
        secret: Some(Secret::new(SECRET.to_owned())),
        client: Some(client),
        attachment_limit: ATTACHMENT_CAP,
    }
}

fn text_event_to(instance: &str, id: &str, phone: &str, text: &str) -> Value {
    let mut body = text_event(id, text);
    body["instance"] = json!(instance);
    body["data"]["key"]["remoteJid"] = json!(format!("{phone}@s.whatsapp.net"));
    body
}

fn deactivate_agent(store: &Store, org: OrgId, agent: AgentId) {
    let current = store.agents().get(org, agent).expect("reads the agent");
    store
        .agents()
        .update(
            org,
            agent,
            current.version,
            AgentChange {
                status: Some(Status::Inactive),
                ..Default::default()
            },
        )
        .expect("deactivates the agent");
}

fn send_first_human_message(store: &Store, org: OrgId, conversation: ConversationId) {
    let sent = "*[Ana]*:\nhello customer";
    store
        .messages()
        .register_response_human_message(
            org,
            conversation,
            NewHumanMessage {
                client_message_id: "first-human-message",
                raw_text: "hello customer",
                sent_text: sent,
                author_id: "user:ana",
                author_name: "Ana",
                attachment_ids: &[],
            },
            None,
        )
        .expect("records the first human message");
}

fn assignee_of(store: &Store, org: OrgId, conversation: ConversationId) -> Option<String> {
    store
        .conversations()
        .assignments(org, &[conversation])
        .expect("reads the assignment")
        .remove(&conversation)
        .expect("the assignment row")
        .assignee_id
}

fn turns_in(store: &Store, org: OrgId, conversation: ConversationId) -> Vec<poph_store::Turn> {
    store
        .turns()
        .list(org, conversation, Page::with_limit(50))
        .expect("lists the turns")
}

async fn active_contact_setup(
    label: &str,
    line_kind: LineAssistant,
    phone: &str,
) -> (Scenario, ActiveAssistantSetup) {
    let scenario = Scenario::new(label).await;
    let department = scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    let assistant = scenario
        .store
        .agents()
        .create(
            scenario.org,
            NewAgent {
                name: "Department Assistant".to_owned(),
                slug: format!("department-assistant-{label}"),
                model: "gemini-3.8-flash-tiered".to_owned(),
                default_department: Some(department.id),
                ..Default::default()
            },
        )
        .expect("creates the department assistant");
    scenario
        .store
        .instructions()
        .save(
            scenario.org,
            assistant.id,
            0,
            "{}",
            "# Assistant\n\nYou serve the department.",
            true,
        )
        .expect("writes the instructions");
    let line_agent = match line_kind {
        LineAssistant::None => {
            let channel = scenario
                .store
                .create_org_integration(
                    scenario.org,
                    IntegrationOwner::None,
                    "whatsapp".to_owned(),
                    "active".to_owned(),
                    json!({ "department_id": department.id.to_string() }),
                    None,
                )
                .expect("creates the line without an assistant");
            (channel.id.parse::<IntegrationId>().expect("line id"), None)
        }
        LineAssistant::Other | LineAssistant::Inactive => {
            let bot = scenario
                .store
                .agents()
                .create(
                    scenario.org,
                    NewAgent {
                        name: "Line Bot".to_owned(),
                        slug: format!("line-bot-{label}"),
                        model: "gemini-3.8-flash-tiered".to_owned(),
                        ..Default::default()
                    },
                )
                .expect("creates the line assistant");
            let channel = scenario
                .store
                .create_org_integration(
                    scenario.org,
                    IntegrationOwner::Agent(bot.id),
                    "whatsapp".to_owned(),
                    "active".to_owned(),
                    json!({}),
                    None,
                )
                .expect("creates the line with another assistant");
            (
                channel.id.parse::<IntegrationId>().expect("line id"),
                Some(bot.id),
            )
        }
    };
    let (line, line_agent) = line_agent;
    scenario
        .store
        .set_integration_connection_state(scenario.org, line, "connected")
        .expect("connects the line");
    let opened = scenario
        .store
        .active_contact()
        .open(
            scenario.org,
            ActiveContactOpenRequest {
                actor_id: "user:ana".to_owned(),
                target: ActiveContactTarget::Phone(phone.to_owned()),
                integration_id: line,
                destination: ActiveContactDestination::Department(department.id),
                existing: ActiveContactExistingChoice::Reopen,
                expected_version: None,
                with_assistant: true,
            },
        )
        .expect("opens the active contact");
    let conversation = scenario
        .store
        .conversations()
        .get(scenario.org, opened.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.agent_id, assistant.id);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.target_department, Some(department.id));
    assert!(conversation.assistant_after_first_message);
    if line_kind == LineAssistant::Inactive {
        deactivate_agent(&scenario.store, scenario.org, line_agent.expect("line bot"));
    }
    let instance = format!("line-{label}");
    (
        scenario,
        ActiveAssistantSetup {
            assistant: assistant.id,
            line_agent,
            line,
            instance,
            phone: phone.to_owned(),
            conversation: opened.conversation_id,
        },
    )
}

async fn assert_first_message_reaches_conversation_assistant(
    scenario: Scenario,
    setup: ActiveAssistantSetup,
    event_id: &str,
) {
    let channel = channel_for(&scenario, setup.line, &setup.instance);
    let server = scenario
        .start_with_channels(
            vec![response(REPLY)],
            true,
            FlowOptions::default(),
            vec![channel],
        )
        .await;
    send_first_human_message(scenario.store.as_ref(), scenario.org, setup.conversation);
    wait("the human message goes out", || {
        scenario.outputs(OutboxState::Sent) >= 1
    })
    .await;
    let handed = scenario
        .store
        .conversations()
        .get(scenario.org, setup.conversation)
        .expect("reads the handed conversation");
    assert_eq!(handed.status, ConversationStatus::Open);
    assert_eq!(
        assignee_of(&scenario.store, scenario.org, setup.conversation),
        None
    );
    assert!(!handed.assistant_after_first_message);
    let body = text_event_to(&setup.instance, event_id, &setup.phone, QUESTION);
    let (status, value) = server.webhook_to(&setup.instance, SECRET, body).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    wait("the conversation assistant answers", || {
        scenario.outputs(OutboxState::Sent) >= 2
            && turns_in(&scenario.store, scenario.org, setup.conversation)
                .iter()
                .any(|turn| turn.state == TurnState::Completed)
    })
    .await;
    assert_eq!(server.llm_received(), 1, "one model call for the reply");
    let turns = turns_in(&scenario.store, scenario.org, setup.conversation);
    let completed = turns
        .iter()
        .find(|turn| turn.state == TurnState::Completed)
        .expect("completed turn");
    assert_eq!(completed.agent_id, Some(setup.assistant));
    assert!(
        scenario.stored_replies().iter().any(|text| text == REPLY),
        "the conversation assistant replied"
    );
    server.disable().await;
}

#[tokio::test]
async fn first_human_message_reaches_the_department_assistant_on_a_line_without_assistant() {
    let (scenario, setup) = active_contact_setup(
        "assistant-no-line-assistant",
        LineAssistant::None,
        "5511999990301",
    )
    .await;
    let line = scenario
        .store
        .channel_integration(scenario.org, setup.line)
        .expect("reads the line")
        .expect("line exists");
    assert!(!line.has_assistant);
    assert_first_message_reaches_conversation_assistant(scenario, setup, "MSG-CTA15-NO-LINE").await;
}

#[tokio::test]
async fn first_human_message_reaches_the_department_assistant_over_another_line_assistant() {
    let (scenario, setup) = active_contact_setup(
        "assistant-other-line",
        LineAssistant::Other,
        "5511999990302",
    )
    .await;
    let line = scenario
        .store
        .channel_integration(scenario.org, setup.line)
        .expect("reads the line")
        .expect("line exists");
    let line_agent = setup.line_agent.expect("line assistant");
    assert_eq!(line.agent_id, line_agent);
    assert_ne!(line.agent_id, setup.assistant);
    assert_first_message_reaches_conversation_assistant(scenario, setup, "MSG-CTA15-OTHER-LINE")
        .await;
}

#[tokio::test]
async fn line_assistant_deactivated_before_send_still_uses_the_conversation_assistant() {
    let (scenario, setup) = active_contact_setup(
        "assistant-line-inactive",
        LineAssistant::Inactive,
        "5511999990303",
    )
    .await;
    let line_agent = setup.line_agent.expect("line assistant");
    let agent = scenario
        .store
        .agents()
        .get(scenario.org, line_agent)
        .expect("reads the line assistant");
    assert_eq!(agent.status, Status::Inactive);
    assert_first_message_reaches_conversation_assistant(scenario, setup, "MSG-CTA15-LINE-OFF")
        .await;
}

#[tokio::test]
async fn conversation_assistant_deactivated_before_send_keeps_the_human_in_charge() {
    let (scenario, setup) = active_contact_setup(
        "assistant-conversation-inactive",
        LineAssistant::None,
        "5511999990304",
    )
    .await;
    deactivate_agent(&scenario.store, scenario.org, setup.assistant);
    let channel = channel_for(&scenario, setup.line, &setup.instance);
    let server = scenario
        .start_with_channels(
            vec![response(REPLY)],
            true,
            FlowOptions::default(),
            vec![channel],
        )
        .await;
    send_first_human_message(scenario.store.as_ref(), scenario.org, setup.conversation);
    let kept = scenario
        .store
        .conversations()
        .get(scenario.org, setup.conversation)
        .expect("reads the conversation");
    assert_eq!(kept.status, ConversationStatus::Transferred);
    assert_eq!(
        assignee_of(&scenario.store, scenario.org, setup.conversation).as_deref(),
        Some("user:ana")
    );
    assert!(!kept.assistant_after_first_message);
    wait("the human message goes out", || {
        scenario.outputs(OutboxState::Sent) == 1
    })
    .await;
    let body = text_event_to(
        &setup.instance,
        "MSG-CTA15-CONVERSATION-OFF",
        &setup.phone,
        QUESTION,
    );
    let (status, value) = server.webhook_to(&setup.instance, SECRET, body).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    wait("the customer message settles without a turn reply", || {
        scenario.pending_inputs() == 0
            && turns_in(&scenario.store, scenario.org, setup.conversation)
                .iter()
                .any(|turn| turn.state == TurnState::Skipped)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        server.llm_received(),
        0,
        "the inactive assistant is not called"
    );
    assert_eq!(
        scenario.outputs(OutboxState::Sent),
        1,
        "only the human message went out"
    );
    let stored = scenario
        .store
        .conversations()
        .get(scenario.org, setup.conversation)
        .expect("reads the conversation");
    assert_eq!(stored.status, ConversationStatus::Transferred);
    assert_eq!(
        assignee_of(&scenario.store, scenario.org, setup.conversation).as_deref(),
        Some("user:ana")
    );
    server.disable().await;
}
