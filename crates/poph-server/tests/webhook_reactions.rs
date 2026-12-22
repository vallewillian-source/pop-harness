use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, LlmProvider};
use poph_evolution::webhook::SECRET_HEADER;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, REACTION_PAGE_SIZE};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_server::reaction_sync;
use poph_store::{
    EVENT_MESSAGE_REACTIONS, MessageReactions, NewAgent, NewChannelInboxItem, NewDepartment,
    NewDeviceMessage, NewOrg, OrgEvent, REACTION_PERIODIC_WINDOW_MS, REACTION_STARTUP_WINDOW_MS,
    ReactionChatScope, ReactorKind, Store,
};
use poph_types::{AgentId, ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret};
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tracing_subscriber::fmt::MakeWriter;

const WEBHOOK_SECRET: &str = "webhook-secret-rx03-test";
const EVOLUTION_KEY: &str = "evolution-key-rx03-test";
const PHONE: &str = "5511999990000";
const JID: &str = "5511999990000@s.whatsapp.net";
const PHONE_B: &str = "5511999990001";
const JID_B: &str = "5511999990001@s.whatsapp.net";
const GROUP_JID: &str = "120363000000000000@g.us";
const TS_MS: i64 = 1_797_226_636_157;

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .extend_from_slice(bytes);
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

fn reaction_log_lines(org: OrgId) -> Vec<String> {
    let org = org.to_string();
    let logs = captured_logs();
    let text = String::from_utf8_lossy(&logs.lock().unwrap_or_else(|poison| poison.into_inner()))
        .into_owned();
    text.lines()
        .filter(|line| line.contains("poph_server::reaction_sync") && line.contains(&org))
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone)]
struct ReactionCall {
    instance: String,
    body: Value,
}

#[derive(Clone, Default)]
struct FakeEvolution {
    calls: Arc<Mutex<Vec<ReactionCall>>>,
    responses: Arc<Mutex<HashMap<String, Vec<Value>>>>,
    failing: Arc<Mutex<HashSet<String>>>,
    active: Arc<AtomicUsize>,
    max_active: Arc<AtomicUsize>,
    delay_ms: Arc<AtomicU64>,
}

impl FakeEvolution {
    fn calls(&self) -> Vec<ReactionCall> {
        self.calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn clear_calls(&self) {
        self.calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
    }

    fn set_records(&self, jid: &str, records: Vec<Value>) {
        self.responses
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(jid.to_owned(), records);
    }

    fn fail(&self, jid: &str) {
        self.failing
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(jid.to_owned());
    }

    fn set_delay(&self, delay: Duration) {
        self.delay_ms
            .store(delay.as_millis() as u64, Ordering::SeqCst);
    }

    fn active(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }

    fn max_active(&self) -> usize {
        self.max_active.load(Ordering::SeqCst)
    }

    fn reset_concurrency(&self) {
        self.max_active.store(0, Ordering::SeqCst);
    }
}

async fn find_messages(
    State(evo): State<FakeEvolution>,
    Path(instance): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let active = evo.active.fetch_add(1, Ordering::SeqCst) + 1;
    evo.max_active.fetch_max(active, Ordering::SeqCst);
    let jid = body["where"]["key"]["remoteJid"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    evo.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(ReactionCall {
            instance,
            body: body.clone(),
        });
    let delay = evo.delay_ms.load(Ordering::SeqCst);
    if delay > 0 {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    let response = if evo
        .failing
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .contains(&jid)
    {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({
                "message": "CANARY-LEAK 5511999990010@s.whatsapp.net 👍 CANARY-NAME"
            })),
        )
    } else {
        let records = evo
            .responses
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .get(&jid)
            .cloned()
            .unwrap_or_default();
        let page = body["page"].as_u64().unwrap_or(1).max(1) as usize;
        let offset = body["offset"].as_u64().unwrap_or(50).max(1) as usize;
        let start = (page - 1).saturating_mul(offset);
        let slice: Vec<Value> = records.iter().skip(start).take(offset).cloned().collect();
        let pages = records.len().div_ceil(offset).max(1);
        (
            StatusCode::OK,
            Json(json!({
                "messages": {
                    "total": records.len(),
                    "pages": pages,
                    "currentPage": page,
                    "records": slice
                }
            })),
        )
    };
    evo.active.fetch_sub(1, Ordering::SeqCst);
    response
}

async fn fetch_instances(State(_evo): State<FakeEvolution>) -> Json<Value> {
    Json(json!([]))
}

async fn connection_state(
    State(_evo): State<FakeEvolution>,
    Path(instance): Path<String>,
) -> Json<Value> {
    Json(json!({"instance": {"instanceName": instance, "state": "open"}}))
}

async fn start_fake_evolution(fake: FakeEvolution) -> String {
    let router = Router::new()
        .route("/chat/findMessages/{instance}", post(find_messages))
        .route("/instance/fetchInstances", get(fetch_instances))
        .route(
            "/instance/connectionState/{instance}",
            get(connection_state),
        )
        .with_state(fake);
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

struct Response {
    status: StatusCode,
    body: Value,
    raw: String,
}

struct Scenario {
    folder: PathBuf,
    config: HarnessConfig,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    other_integration: IntegrationId,
    foreign_org: OrgId,
    foreign_integration: IntegrationId,
    fake: FakeEvolution,
    evo_url: String,
    base: String,
    client: Client,
    disable: Option<oneshot::Sender<()>>,
    server: Option<tokio::task::JoinHandle<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        captured_logs();
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-webhook-reactions-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Reaction Store".to_owned(),
                slug: format!("reaction-store-{label}"),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Reaction Agent".to_owned(),
                    slug: format!("reaction-agent-{label}"),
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
        let other_integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the second integration")
            .id
            .parse()
            .expect("second integration id");

        let foreign_org = store
            .orgs()
            .create(NewOrg {
                name: "Foreign Store".to_owned(),
                slug: format!("foreign-store-{label}"),
                config_json: String::new(),
            })
            .expect("creates the foreign org")
            .id;
        let foreign_agent = store
            .agents()
            .create(
                foreign_org,
                NewAgent {
                    name: "Foreign Agent".to_owned(),
                    slug: format!("foreign-agent-{label}"),
                    ..Default::default()
                },
            )
            .expect("creates the foreign agent")
            .id;
        let foreign_integration: IntegrationId = store
            .create_integration(
                foreign_org,
                foreign_agent,
                "whatsapp".to_owned(),
                "active".to_owned(),
            )
            .expect("creates the foreign integration")
            .id
            .parse()
            .expect("foreign integration id");

        let fake = FakeEvolution::default();
        let evo_url = start_fake_evolution(fake.clone()).await;
        Self {
            folder,
            config,
            store,
            org,
            agent,
            integration,
            other_integration,
            foreign_org,
            foreign_integration,
            fake,
            evo_url,
            base: String::new(),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            disable: None,
            server: None,
        }
    }

    fn channel(&self, org: OrgId, instance: &str, integration: IntegrationId) -> EvolutionChannel {
        let client = EvolutionClient::new(
            ConfigEvolution::new(
                self.evo_url.clone(),
                instance,
                Secret::new(EVOLUTION_KEY.to_owned()),
            )
            .expect("fake Evolution configuration"),
        )
        .expect("fake Evolution client");
        EvolutionChannel {
            org,
            instance: instance.to_owned(),
            integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }
    }

    fn channels(&self) -> Vec<EvolutionChannel> {
        vec![
            self.channel(self.org, "loja", self.integration),
            self.channel(self.org, "other", self.other_integration),
            self.channel(self.foreign_org, "loja-b", self.foreign_integration),
        ]
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(self.channels())
    }

    fn state_with_engine(&self) -> (ServerState, Arc<FakeProvider>) {
        let state = self.state();
        let fake = Arc::new(FakeProvider::with_scripts(Vec::new()));
        let provider: Arc<dyn LlmProvider> = fake.clone();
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
            MetricsTurn::register(&state.registry).expect("turn metrics"),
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
            FlowOptions::default(),
            MetricsFlow::register(&state.registry).expect("flow metrics"),
        );
        processor.attach_io(flow.clone());
        (state.with_turn(flow, Duration::from_millis(20)), fake)
    }

    async fn serve(&mut self) {
        let state = self.state();
        self.serve_state(state).await;
    }

    async fn serve_state(&mut self, state: ServerState) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        let server = tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });
        self.base = format!("http://{address}");
        self.disable = Some(disable);
        self.server = Some(server);
        self.wait_until_up().await;
    }

    async fn shutdown(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(server) = self.server.take() {
            let _ = tokio::time::timeout(Duration::from_secs(5), server).await;
        }
    }

    async fn wait_until_up(&self) {
        for _ in 0..500 {
            if let Ok(response) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && response.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    async fn webhook(
        &self,
        instance: &str,
        org: &str,
        secret: Option<&str>,
        body: Value,
    ) -> Response {
        let mut request = self
            .client
            .post(format!("{}/webhook/evolution/{org}/{instance}", self.base));
        if let Some(secret) = secret {
            request = request.header(SECRET_HEADER, secret);
        }
        let response = request.json(&body).send().await.expect("webhook response");
        let status = response.status();
        let raw = response.text().await.expect("response body");
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Response { status, body, raw }
    }

    async fn deliver(&self, body: Value) -> Response {
        self.webhook("loja", &self.org.to_string(), Some(WEBHOOK_SECRET), body)
            .await
    }

    fn seed_channel(
        &self,
        peer: &str,
        external_id: &str,
        remote_jid: &str,
    ) -> (ConversationId, MessageId) {
        let event = json!({
            "integration": self.integration.to_string(),
            "external_id": external_id,
            "peer": peer,
            "sender": null,
            "text": "seed message",
            "attachments": [],
            "occurred_at": 1,
            "metadata": {
                "canal": "whatsapp",
                "remote_jid": remote_jid,
                "from_me": false,
                "grupo": peer.ends_with("@g.us"),
                "instance": "loja"
            }
        });
        let received = self
            .store
            .inbox()
            .receive_from_channel(
                self.org,
                NewChannelInboxItem {
                    integration_id: self.integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: peer.to_owned(),
                    event_json: event.to_string(),
                    text: "seed message".to_owned(),
                    attachments: Vec::new(),
                    customer_name: None,
                },
            )
            .expect("seeds the channel message");
        (received.message.conversation_id, received.message.id)
    }

    fn seed_device(
        &self,
        peer: &str,
        external_id: &str,
        text: &str,
    ) -> (ConversationId, MessageId) {
        let received = self
            .store
            .inbox()
            .receive_from_device(
                self.org,
                NewDeviceMessage {
                    integration_id: self.integration,
                    channel: "whatsapp".to_owned(),
                    peer: peer.to_owned(),
                    external_id: external_id.to_owned(),
                    text: text.to_owned(),
                    media: None,
                    occurred_at: 1_795_177_000_000,
                },
            )
            .expect("seeds the device message");
        (received.conversation, received.message.id)
    }

    fn connection(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.store.harness_path()).expect("opens the database")
    }

    fn view(
        &self,
        org: OrgId,
        conversation: ConversationId,
        message: MessageId,
    ) -> MessageReactions {
        self.store
            .reactions()
            .reactions_for(org, conversation, &[message])
            .expect("reads the reactions")
            .remove(&message)
            .expect("a view for the message")
    }

    fn reaction_events(&self, org: OrgId) -> Vec<OrgEvent> {
        self.store
            .org_events()
            .list_since(org, None, 1000)
            .expect("lists events")
            .into_iter()
            .filter(|event| event.kind == EVENT_MESSAGE_REACTIONS)
            .collect()
    }

    async fn wait_for(&self, label: &str, mut condition: impl FnMut() -> bool) {
        for _ in 0..400 {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("condition did not hold in time: {label}");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        if let Some(server) = self.server.take() {
            server.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn scalar(conn: &rusqlite::Connection, sql: &str, parameters: impl rusqlite::Params) -> i64 {
    conn.query_row(sql, parameters, |row| row.get(0))
        .expect("reads the count")
}

fn row_text(conn: &rusqlite::Connection, sql: &str, parameters: impl rusqlite::Params) -> String {
    conn.query_row(sql, parameters, |row| {
        let mut values = Vec::new();
        for index in 0..row.as_ref().column_count() {
            let value = match row.get_ref(index)? {
                rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                rusqlite::types::ValueRef::Integer(number) => number.to_string(),
                rusqlite::types::ValueRef::Real(number) => number.to_string(),
                rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                rusqlite::types::ValueRef::Blob(_) => "<blob>".to_owned(),
            };
            values.push(value);
        }
        Ok(values.join("|"))
    })
    .expect("reads the row")
}

fn counts(conn: &rusqlite::Connection, tables: &[&str]) -> Vec<i64> {
    tables
        .iter()
        .map(|table| scalar(conn, &format!("SELECT count(*) FROM {table}"), []))
        .collect()
}

fn reaction_events_count(conn: &rusqlite::Connection) -> i64 {
    scalar(conn, "SELECT count(*) FROM message_reaction_events", [])
}

type RouteEntry = (u64, Vec<(ReactorKind, Option<String>)>);

fn route_reactions(view: &MessageReactions, emoji: &str) -> Option<RouteEntry> {
    view.reactions.iter().find_map(|group| {
        (group.emoji == emoji).then(|| {
            (
                group.count,
                group
                    .reactors
                    .iter()
                    .map(|actor| (actor.kind, actor.name.clone()))
                    .collect(),
            )
        })
    })
}

fn text_event_on(jid: &str, id: &str, text: &str, from_me: bool) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {"id": id, "remoteJid": jid, "fromMe": from_me},
            "pushName": "Customer",
            "messageType": "conversation",
            "message": {"conversation": text},
            "messageTimestamp": 1795177000
        }
    })
}

fn text_event(id: &str, text: &str) -> Value {
    text_event_on(JID, id, text, false)
}

fn state_event(state: &str) -> Value {
    json!({
        "event": "connection.update",
        "instance": "loja",
        "data": {"state": state}
    })
}

fn reaction_event(
    jid: &str,
    envelope_id: &str,
    target_id: &str,
    from_me: bool,
    emoji: &str,
    ts_ms: i64,
    target_from_me: bool,
) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {"id": envelope_id, "remoteJid": jid, "fromMe": from_me},
            "pushName": "Customer",
            "messageType": "reactionMessage",
            "message": {
                "reactionMessage": {
                    "key": {
                        "id": target_id,
                        "remoteJid": jid,
                        "fromMe": target_from_me
                    },
                    "text": emoji,
                    "senderTimestampMs": ts_ms
                }
            },
            "messageTimestamp": ts_ms / 1000
        }
    })
}

fn group_reaction_event(
    envelope_id: &str,
    participant: &str,
    participant_alt: &str,
    emoji: &str,
    ts_ms: i64,
) -> Value {
    json!({
        "event": "messages.upsert",
        "instance": "loja",
        "data": {
            "key": {
                "id": envelope_id,
                "remoteJid": GROUP_JID,
                "fromMe": false,
                "participant": participant,
                "participantAlt": participant_alt
            },
            "pushName": "Participant One",
            "messageType": "reactionMessage",
            "message": {
                "reactionMessage": {
                    "key": {
                        "id": "MSG-GROUP-TARGET",
                        "remoteJid": GROUP_JID,
                        "fromMe": false
                    },
                    "text": emoji,
                    "senderTimestampMs": ts_ms
                }
            },
            "messageTimestamp": ts_ms / 1000
        }
    })
}

fn reaction_record(
    jid: &str,
    envelope_id: &str,
    target_id: &str,
    from_me: bool,
    emoji: &str,
    ts_ms: i64,
    push_name: &str,
) -> Value {
    json!({
        "id": envelope_id,
        "key": {"id": envelope_id, "remoteJid": jid, "fromMe": from_me},
        "pushName": push_name,
        "messageType": "reactionMessage",
        "message": {
            "reactionMessage": {
                "key": {
                    "id": target_id,
                    "remoteJid": jid,
                    "fromMe": !from_me
                },
                "text": emoji,
                "senderTimestampMs": ts_ms
            }
        },
        "messageTimestamp": ts_ms / 1000
    })
}

fn payload(event: &OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload JSON")
}

fn payload_keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value
        .as_object()
        .expect("payload object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

fn assert_reaction_payload(
    event: &OrgEvent,
    conversation: ConversationId,
    message: MessageId,
    revision: u64,
) {
    let value = payload(event);
    assert_eq!(
        payload_keys(&value),
        vec!["conversation_id", "message_id", "revision"]
    );
    assert_eq!(value["conversation_id"], conversation.to_string());
    assert_eq!(value["message_id"], message.to_string());
    assert_eq!(value["revision"], revision);
    assert_eq!(event.conversation_id, Some(conversation));
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_delivery_records_state_event_and_duplicate_is_noop() {
    let mut scenario = Scenario::new("duplicate").await;
    scenario.serve().await;
    let received = scenario.deliver(text_event("MSG-TARGET-1", "hello")).await;
    assert_eq!(received.status, StatusCode::OK, "{}", received.raw);
    let message = response_message_id(&received);
    let conversation = conversation_of(&scenario, message);

    let conn = scenario.connection();
    let conversation_before = row_text(
        &conn,
        "SELECT * FROM conversations WHERE id = ?1",
        [conversation.to_string()],
    );
    let tables = [
        "inbox",
        "turns",
        "messages",
        "conversations",
        "outbox",
        "conversation_reads",
        "audit_log",
        "message_reactions",
        "message_reaction_events",
    ];
    let before = counts(&conn, &tables);
    drop(conn);

    let body = reaction_event(JID, "EV-DUP", "MSG-TARGET-1", true, "👍", TS_MS, false);
    let first = scenario.deliver(body.clone()).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    assert_eq!(first.body, json!({"received": true, "effect": "reaction"}));

    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    let (count, reactors) = route_reactions(&view, "👍").expect("thumbs reaction");
    assert_eq!(count, 1);
    assert_eq!(reactors, vec![(ReactorKind::Account, None)]);

    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 1);
    assert_reaction_payload(&events[0], conversation, message, 1);

    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        1
    );
    assert_eq!(reaction_events_count(&conn), 1);
    assert_eq!(
        row_text(
            &conn,
            "SELECT * FROM conversations WHERE id = ?1",
            [conversation.to_string()]
        ),
        conversation_before
    );
    let mut expected_before = before.clone();
    expected_before[7] = 1;
    expected_before[8] = 1;
    assert_eq!(counts(&conn, &tables), expected_before);
    drop(conn);

    let duplicate = scenario.deliver(body).await;
    assert_eq!(duplicate.status, StatusCode::OK, "{}", duplicate.raw);
    assert_eq!(
        duplicate.body,
        json!({"received": true, "effect": "reaction"})
    );
    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        1
    );
    assert_eq!(reaction_events_count(&conn), 1);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE source_event_id = 'EV-DUP'",
            []
        ),
        1
    );
    assert_eq!(
        row_text(
            &conn,
            "SELECT * FROM conversations WHERE id = ?1",
            [conversation.to_string()]
        ),
        conversation_before
    );
    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 1);
    assert_eq!(
        scenario
            .view(scenario.org, conversation, message)
            .reactions_revision,
        1
    );
}

fn response_message_id(response: &Response) -> MessageId {
    response.body["message_id"]
        .as_str()
        .expect("message id in response")
        .parse()
        .expect("valid message id")
}

fn conversation_of(scenario: &Scenario, message: MessageId) -> ConversationId {
    let conn = scenario.connection();
    let text: String = conn
        .query_row(
            "SELECT conversation_id FROM messages WHERE id = ?1",
            [message.to_string()],
            |row| row.get(0),
        )
        .expect("conversation of message");
    text.parse().expect("conversation id")
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_webhook_requires_secret_without_writing() {
    let mut scenario = Scenario::new("secret").await;
    scenario.serve().await;
    let received = scenario
        .deliver(text_event("MSG-TARGET-SECRET", "hello"))
        .await;
    assert_eq!(received.status, StatusCode::OK, "{}", received.raw);

    let org = scenario.org.to_string();
    let body = reaction_event(
        JID,
        "EV-SECRET",
        "MSG-TARGET-SECRET",
        true,
        "👍",
        TS_MS,
        false,
    );
    let missing = scenario.webhook("loja", &org, None, body.clone()).await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED, "{}", missing.raw);
    let wrong = scenario
        .webhook("loja", &org, Some("wrong-secret"), body)
        .await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "{}", wrong.raw);

    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        0
    );
    assert_eq!(reaction_events_count(&conn), 0);
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reaction_pending", []),
        0
    );
    for response in [&missing, &wrong] {
        assert!(!response.raw.contains(PHONE));
        assert!(!response.raw.contains("@s.whatsapp.net"));
        assert!(!response.raw.contains(WEBHOOK_SECRET));
        assert!(!response.raw.contains("👍"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_from_another_org_or_integration_cannot_reach_the_message() {
    let mut scenario = Scenario::new("isolation").await;
    scenario.serve().await;
    let received = scenario
        .deliver(text_event("MSG-TARGET-ISO", "hello"))
        .await;
    assert_eq!(received.status, StatusCode::OK, "{}", received.raw);
    let target = response_message_id(&received);
    let conversation = conversation_of(&scenario, target);

    let foreign_org = scenario.foreign_org.to_string();
    let foreign_path = scenario
        .webhook(
            "loja",
            &foreign_org,
            Some(WEBHOOK_SECRET),
            reaction_event(
                JID,
                "EV-FOREIGN-PATH",
                "MSG-TARGET-ISO",
                true,
                "👍",
                TS_MS,
                false,
            ),
        )
        .await;
    assert_eq!(
        foreign_path.status,
        StatusCode::NOT_FOUND,
        "{}",
        foreign_path.raw
    );

    let foreign_instance = scenario
        .webhook(
            "loja-b",
            &foreign_org,
            Some(WEBHOOK_SECRET),
            reaction_event(
                JID,
                "EV-FOREIGN-INSTANCE",
                "MSG-TARGET-ISO",
                true,
                "👍",
                TS_MS,
                false,
            ),
        )
        .await;
    assert_eq!(
        foreign_instance.status,
        StatusCode::OK,
        "{}",
        foreign_instance.raw
    );
    assert_eq!(foreign_instance.body["effect"], "reaction");

    let other_integration = scenario
        .webhook(
            "other",
            &scenario.org.to_string(),
            Some(WEBHOOK_SECRET),
            reaction_event(
                JID,
                "EV-OTHER-INTEGRATION",
                "MSG-TARGET-ISO",
                true,
                "👍",
                TS_MS,
                false,
            ),
        )
        .await;
    assert_eq!(
        other_integration.status,
        StatusCode::OK,
        "{}",
        other_integration.raw
    );
    assert_eq!(other_integration.body["effect"], "reaction");

    let conn = scenario.connection();
    for table in [
        "message_reactions",
        "message_reaction_events",
        "message_reaction_pending",
    ] {
        assert_eq!(
            scalar(&conn, &format!("SELECT count(*) FROM {table}"), []),
            0,
            "a foreign delivery wrote to {table}"
        );
    }
    drop(conn);
    assert!(
        scenario
            .view(scenario.org, conversation, target)
            .reactions
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_reorder_converges_to_the_newest_delivery() {
    let mut scenario = Scenario::new("order").await;
    scenario.serve().await;
    let jid_b = JID_B;
    let first = scenario.deliver(text_event("MSG-ORDER-A", "hello a")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let second = scenario
        .deliver(text_event_on(jid_b, "MSG-ORDER-B", "hello b", false))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    let message_a = response_message_id(&first);
    let conversation_a = conversation_of(&scenario, message_a);
    let message_b = response_message_id(&second);
    let conversation_b = conversation_of(&scenario, message_b);

    let newer = scenario
        .deliver(reaction_event(
            JID,
            "EV-ORDER-NEW",
            "MSG-ORDER-A",
            true,
            "❤️",
            2_000,
            false,
        ))
        .await;
    assert_eq!(newer.status, StatusCode::OK, "{}", newer.raw);
    let older = scenario
        .deliver(reaction_event(
            JID,
            "EV-ORDER-OLD",
            "MSG-ORDER-A",
            true,
            "👍",
            1_000,
            false,
        ))
        .await;
    assert_eq!(older.status, StatusCode::OK, "{}", older.raw);

    let view_a = scenario.view(scenario.org, conversation_a, message_a);
    assert_eq!(view_a.reactions_revision, 1);
    assert!(route_reactions(&view_a, "❤️").is_some());
    assert!(route_reactions(&view_a, "👍").is_none());

    let old_first = scenario
        .deliver(reaction_event(
            jid_b,
            "EV-ORDER-OLD-B",
            "MSG-ORDER-B",
            true,
            "👍",
            1_000,
            false,
        ))
        .await;
    assert_eq!(old_first.status, StatusCode::OK, "{}", old_first.raw);
    let new_later = scenario
        .deliver(reaction_event(
            jid_b,
            "EV-ORDER-NEW-B",
            "MSG-ORDER-B",
            true,
            "❤️",
            2_000,
            false,
        ))
        .await;
    assert_eq!(new_later.status, StatusCode::OK, "{}", new_later.raw);

    let view_b = scenario.view(scenario.org, conversation_b, message_b);
    assert_eq!(view_b.reactions_revision, 2);
    assert!(route_reactions(&view_b, "❤️").is_some());
    assert!(route_reactions(&view_b, "👍").is_none());

    let events = scenario.reaction_events(scenario.org);
    let for_a: Vec<&OrgEvent> = events
        .iter()
        .filter(|event| payload(event)["message_id"] == message_a.to_string())
        .collect();
    let for_b: Vec<&OrgEvent> = events
        .iter()
        .filter(|event| payload(event)["message_id"] == message_b.to_string())
        .collect();
    assert_eq!(for_a.len(), 1);
    assert_eq!(payload(for_a[0])["revision"], 1);
    assert_eq!(for_b.len(), 2);
    assert_eq!(payload(for_b[0])["revision"], 1);
    assert_eq!(payload(for_b[1])["revision"], 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_before_message_is_held_and_attaches_when_recorded() {
    let mut scenario = Scenario::new("hold").await;
    scenario.serve().await;
    let seed = scenario.deliver(text_event("MSG-SEED-HOLD", "seed")).await;
    assert_eq!(seed.status, StatusCode::OK, "{}", seed.raw);

    let early = scenario
        .deliver(reaction_event(
            JID,
            "EV-EARLY",
            "MSG-LATER",
            true,
            "👍",
            TS_MS,
            false,
        ))
        .await;
    assert_eq!(early.status, StatusCode::OK, "{}", early.raw);
    assert_eq!(early.body["effect"], "reaction");
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-LATER'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-LATER'",
            []
        ),
        0
    );
    drop(conn);
    assert!(scenario.reaction_events(scenario.org).is_empty());

    let later = scenario
        .deliver(text_event("MSG-LATER", "the late message"))
        .await;
    assert_eq!(later.status, StatusCode::OK, "{}", later.raw);
    let message = response_message_id(&later);
    let conversation = conversation_of(&scenario, message);
    let view = scenario.view(scenario.org, conversation, message);
    let (count, reactors) = route_reactions(&view, "👍").expect("attached reaction");
    assert_eq!(count, 1);
    assert_eq!(reactors, vec![(ReactorKind::Account, None)]);
    assert_eq!(view.reactions_revision, 1);

    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-LATER'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-EARLY'",
            []
        ),
        1
    );
    drop(conn);
    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 1);
    assert_reaction_payload(&events[0], conversation, message, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn own_reaction_applies_with_matrix_off_and_own_text_pauses_conversation() {
    let mut scenario = Scenario::new("own-reaction").await;
    scenario.serve().await;
    let received = scenario
        .deliver(text_event("MSG-OWN-TARGET", "hello"))
        .await;
    assert_eq!(received.status, StatusCode::OK, "{}", received.raw);
    let target = response_message_id(&received);
    let conversation = conversation_of(&scenario, target);
    let matrix = scenario
        .store
        .matrix()
        .state(scenario.org)
        .expect("matrix state");
    assert!(!matrix.linked, "the Matrix module starts off in this test");

    let own = scenario
        .deliver(reaction_event(
            JID,
            "EV-OWN-REACTION",
            "MSG-OWN-TARGET",
            true,
            "👍",
            TS_MS,
            false,
        ))
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.raw);
    assert_eq!(own.body["effect"], "reaction");
    let view = scenario.view(scenario.org, conversation, target);
    let (count, reactors) = route_reactions(&view, "👍").expect("own reaction");
    assert_eq!(count, 1);
    assert_eq!(reactors, vec![(ReactorKind::Account, None)]);
    assert_eq!(scenario.reaction_events(scenario.org).len(), 1);

    let own_text = scenario
        .deliver(text_event_on(
            JID,
            "MSG-OWN-TEXT",
            "typed on the phone",
            true,
        ))
        .await;
    assert_eq!(own_text.status, StatusCode::OK, "{}", own_text.raw);
    assert_eq!(own_text.body["effect"], "device", "{}", own_text.raw);
    assert_eq!(own_text.body["situation"], "new", "{}", own_text.raw);
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM inbox WHERE external_message_id = 'MSG-OWN-TEXT'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM messages WHERE external_id = 'MSG-OWN-TEXT' AND origin = 'device'
               AND direction = 'out' AND turn_id IS NULL",
            []
        ),
        1
    );
    assert_eq!(scalar(&conn, "SELECT count(*) FROM turns", []), 0);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM audit_log WHERE action = 'device_takeover'",
            []
        ),
        1
    );
    assert_eq!(scalar(&conn, "SELECT count(*) FROM conversations", []), 1);
    let status: String = conn
        .query_row(
            "SELECT status FROM conversations WHERE id = ?1",
            [conversation.to_string()],
            |row| row.get(0),
        )
        .expect("conversation status");
    assert_eq!(status, "transferred");
    assert!(
        !scenario
            .store
            .matrix()
            .state(scenario.org)
            .expect("matrix state")
            .linked
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reactions_cause_no_inbox_turn_message_conversation_or_llm_activity() {
    let mut scenario = Scenario::new("no-side-effects").await;
    let (conversation, message) = scenario.seed_device(PHONE, "MSG-SILENT", "seed message");
    let (state, llm) = scenario.state_with_engine();
    scenario.serve_state(state).await;
    scenario
        .wait_for("startup reconciliation", || {
            !scenario.fake.calls().is_empty()
        })
        .await;
    tokio::time::sleep(Duration::from_millis(60)).await;

    let conn = scenario.connection();
    let conversation_before = row_text(
        &conn,
        "SELECT * FROM conversations WHERE id = ?1",
        [conversation.to_string()],
    );
    let tables = [
        "inbox",
        "turns",
        "messages",
        "conversations",
        "outbox",
        "conversation_reads",
        "audit_log",
    ];
    let before = counts(&conn, &tables);
    drop(conn);
    assert_eq!(before, vec![0, 0, 1, 1, 0, 0, 1]);
    assert!(llm.received().is_empty());

    let deliveries = [
        reaction_event(JID, "EV-SILENT-1", "MSG-SILENT", true, "👍", 2_000, true),
        reaction_event(JID, "EV-SILENT-2", "MSG-SILENT", false, "❤️", 2_100, true),
        reaction_event(JID, "EV-SILENT-3", "MSG-SILENT", true, "😂", 2_200, true),
        reaction_event(JID, "EV-SILENT-4", "MSG-SILENT", true, "", 2_300, true),
    ];
    for body in deliveries {
        let response = scenario.deliver(body).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.raw);
        assert_eq!(response.body["effect"], "reaction");
    }

    let view = scenario.view(scenario.org, conversation, message);
    let (count, reactors) = route_reactions(&view, "❤️").expect("contact reaction remains");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Customer".to_owned()))]
    );
    assert_eq!(scenario.reaction_events(scenario.org).len(), 4);

    tokio::time::sleep(Duration::from_millis(160)).await;
    let conn = scenario.connection();
    assert_eq!(counts(&conn, &tables), before);
    assert_eq!(
        row_text(
            &conn,
            "SELECT * FROM conversations WHERE id = ?1",
            [conversation.to_string()]
        ),
        conversation_before
    );
    drop(conn);
    assert!(
        llm.received().is_empty(),
        "reactions triggered {} LLM requests",
        llm.received().len()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_store_failure_gives_503_and_retry_applies() {
    let mut scenario = Scenario::new("store-failure").await;
    scenario.serve().await;
    let received = scenario
        .deliver(text_event("MSG-TARGET-FAIL", "hello"))
        .await;
    assert_eq!(received.status, StatusCode::OK, "{}", received.raw);
    let target = response_message_id(&received);
    let conversation = conversation_of(&scenario, target);
    {
        let conn = scenario.connection();
        conn.execute_batch(
            "CREATE TRIGGER fail_reaction_insert BEFORE INSERT ON message_reactions
             BEGIN SELECT RAISE(ABORT, 'simulated reaction failure'); END;",
        )
        .expect("creates the failure trigger");
    }

    let body = reaction_event(JID, "EV-FAIL", "MSG-TARGET-FAIL", true, "👍", TS_MS, false);
    let failure = scenario.deliver(body.clone()).await;
    assert_eq!(
        failure.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        failure.raw
    );
    assert_eq!(failure.body["code"], "unavailable");
    assert!(!failure.raw.contains("MSG-TARGET-FAIL"));
    assert!(!failure.raw.contains(PHONE));
    assert!(!failure.raw.contains(WEBHOOK_SECRET));
    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        0
    );
    assert_eq!(reaction_events_count(&conn), 0);
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reaction_pending", []),
        0
    );
    conn.execute_batch("DROP TRIGGER fail_reaction_insert;")
        .expect("drops the failure trigger");
    drop(conn);

    let retry = scenario.deliver(body).await;
    assert_eq!(retry.status, StatusCode::OK, "{}", retry.raw);
    assert_eq!(retry.body["effect"], "reaction");
    let view = scenario.view(scenario.org, conversation, target);
    assert!(route_reactions(&view, "👍").is_some());
    assert_eq!(view.reactions_revision, 1);
    assert_eq!(scenario.reaction_events(scenario.org).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_event_is_scoped_to_assignee_and_department() {
    let mut scenario = Scenario::new("visibility").await;
    let (conversation_a, message_a) = scenario.seed_channel(PHONE, "MSG-VIS-A", JID);
    let (conversation_b, message_b) = scenario.seed_channel(PHONE_B, "MSG-VIS-B", JID_B);
    let support = scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department")
        .id;
    let billing = scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: "Billing".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the second department")
        .id;
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, support, &["user:member".to_owned()])
        .expect("adds the member");
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, billing, &["user:other".to_owned()])
        .expect("adds the other member");
    {
        let conn = scenario.connection();
        conn.execute(
            "UPDATE conversations SET assignee_id = 'user:assignee' WHERE id = ?1",
            [conversation_a.to_string()],
        )
        .expect("assigns the conversation");
        conn.execute(
            "UPDATE conversations SET target_department_id = ?1 WHERE id = ?2",
            rusqlite::params![support.to_string(), conversation_b.to_string()],
        )
        .expect("transfers the conversation");
    }
    scenario.serve().await;

    let first = scenario
        .deliver(reaction_event(
            JID,
            "EV-VIS-A",
            "MSG-VIS-A",
            true,
            "👍",
            TS_MS,
            false,
        ))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let second = scenario
        .deliver(reaction_event(
            JID_B,
            "EV-VIS-B",
            "MSG-VIS-B",
            true,
            "❤️",
            TS_MS,
            false,
        ))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);

    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 2);
    let event_a = events
        .iter()
        .find(|event| payload(event)["message_id"] == message_a.to_string())
        .expect("event for the assigned conversation");
    let event_b = events
        .iter()
        .find(|event| payload(event)["message_id"] == message_b.to_string())
        .expect("event for the department conversation");
    assert_reaction_payload(event_a, conversation_a, message_a, 1);
    assert_reaction_payload(event_b, conversation_b, message_b, 1);

    let visible = |org: OrgId, viewer: Option<&str>| -> Vec<String> {
        let mut found: Vec<String> = scenario
            .store
            .org_events()
            .list_visible_since(org, viewer, None, 1000)
            .expect("visible events")
            .into_iter()
            .filter(|event| event.kind == EVENT_MESSAGE_REACTIONS)
            .map(|event| {
                event
                    .conversation_id
                    .expect("reaction event has a conversation")
                    .to_string()
            })
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        visible(scenario.org, Some("user:assignee")),
        vec![conversation_a.to_string()]
    );
    assert_eq!(
        visible(scenario.org, Some("user:member")),
        vec![conversation_b.to_string()]
    );
    assert!(visible(scenario.org, Some("user:other")).is_empty());
    assert!(visible(scenario.org, Some("user:stranger")).is_empty());
    let mut both = vec![conversation_a.to_string(), conversation_b.to_string()];
    both.sort();
    assert_eq!(visible(scenario.org, None), both);
    assert!(visible(scenario.foreign_org, Some("user:assignee")).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn group_reaction_uses_participant_identity_and_replaces_per_participant() {
    let mut scenario = Scenario::new("group").await;
    let (conversation, message) = scenario.seed_channel(GROUP_JID, "MSG-GROUP-TARGET", GROUP_JID);
    scenario.serve().await;

    let first = scenario
        .deliver(group_reaction_event(
            "EV-GRP-1",
            "5511000000001@s.whatsapp.net",
            "100000000000001@lid",
            "👍",
            TS_MS,
        ))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    let group = view
        .reactions
        .iter()
        .find(|group| group.emoji == "👍")
        .expect("participant thumbs reaction");
    assert_eq!(group.count, 1);
    let actor = &group.reactors[0];
    assert_eq!(actor.kind, ReactorKind::Participant);
    assert_eq!(actor.name.as_deref(), Some("Participant One"));
    assert_eq!(actor.participant_number, Some(1));

    let change = scenario
        .deliver(group_reaction_event(
            "EV-GRP-2",
            "100000000000001@lid",
            "5511000000001@s.whatsapp.net",
            "❤️",
            TS_MS + 1_000,
        ))
        .await;
    assert_eq!(change.status, StatusCode::OK, "{}", change.raw);
    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 2);
    assert_eq!(view.reactions.len(), 1);
    let group = &view.reactions[0];
    assert_eq!(group.emoji, "❤️");
    assert_eq!(group.count, 1);
    assert_eq!(group.reactors[0].kind, ReactorKind::Participant);
    assert_eq!(group.reactors[0].name.as_deref(), Some("Participant One"));
    assert_eq!(scenario.reaction_events(scenario.org).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_restores_lost_delivery_and_second_pass_changes_nothing() {
    let scenario = Scenario::new("restore").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-RECON-TARGET", JID);
    scenario.fake.set_records(
        JID,
        vec![reaction_record(
            JID,
            "EV-RECON",
            "MSG-RECON-TARGET",
            false,
            "👍",
            TS_MS,
            "Ana Customer",
        )],
    );
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    let (count, reactors) = route_reactions(&view, "👍").expect("reconciled reaction");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Ana Customer".to_owned()))]
    );
    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 1);
    assert_reaction_payload(&events[0], conversation, message, 1);

    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].instance, "loja");
    let body = &calls[0].body;
    assert_eq!(body["where"]["messageType"], "reactionMessage");
    assert_eq!(body["where"]["key"]["remoteJid"], JID);
    assert_eq!(body["where"]["key"]["remoteJidAlt"], JID);
    let since = body["where"]["messageTimestamp"]["gte"]
        .as_i64()
        .expect("gte in milliseconds");
    let until = body["where"]["messageTimestamp"]["lte"]
        .as_i64()
        .expect("lte in milliseconds");
    assert!(
        since > 1_000_000_000_000,
        "millisecond lower bound: {since}"
    );
    assert!(until >= since);
    assert_eq!(until - since, REACTION_STARTUP_WINDOW_MS);
    assert_eq!(body["page"], 1);
    assert_eq!(body["offset"], REACTION_PAGE_SIZE);

    let conn = scenario.connection();
    let reaction_row = row_text(
        &conn,
        "SELECT * FROM message_reactions WHERE message_id = ?1",
        [message.to_string()],
    );
    let events_rows = reaction_events_count(&conn);
    assert_eq!(events_rows, 1);
    drop(conn);

    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;
    let conn = scenario.connection();
    assert_eq!(
        row_text(
            &conn,
            "SELECT * FROM message_reactions WHERE message_id = ?1",
            [message.to_string()]
        ),
        reaction_row,
        "a second pass must not rewrite the reaction row"
    );
    assert_eq!(reaction_events_count(&conn), events_rows);
    drop(conn);
    assert_eq!(scenario.reaction_events(scenario.org).len(), 1);
    assert_eq!(
        scenario
            .view(scenario.org, conversation, message)
            .reactions_revision,
        1
    );
    assert_eq!(scenario.fake.calls().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_ignores_unknown_targets_and_unknown_chats() {
    let scenario = Scenario::new("unknown").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-RECON-TARGET", JID);
    let (old_conversation, _) = scenario.seed_channel(PHONE_B, "MSG-OLD-TARGET", JID_B);
    {
        let conn = scenario.connection();
        conn.execute(
            "UPDATE conversations
                SET last_message_at = 1, updated_at = 1, created_at = 1
              WHERE id = ?1",
            [old_conversation.to_string()],
        )
        .expect("ages the old conversation");
    }
    let unknown_jid = "5511888888888@s.whatsapp.net";
    scenario.fake.set_records(
        JID,
        vec![
            reaction_record(
                JID,
                "EV-VALID",
                "MSG-RECON-TARGET",
                false,
                "👍",
                TS_MS,
                "Ana Customer",
            ),
            reaction_record(
                JID,
                "EV-UNKNOWN-TARGET",
                "MSG-UNKNOWN-TARGET",
                false,
                "❤️",
                TS_MS + 1,
                "Ana Customer",
            ),
            reaction_record(
                unknown_jid,
                "EV-UNKNOWN-CHAT",
                "MSG-RECON-TARGET",
                false,
                "😂",
                TS_MS + 2,
                "Ghost",
            ),
        ],
    );
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1, "only the known selected chat is queried");
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    assert_ne!(calls[0].body["where"]["key"]["remoteJid"], JID_B);
    assert_ne!(calls[0].body["where"]["key"]["remoteJid"], unknown_jid);

    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    let (count, reactors) = route_reactions(&view, "👍").expect("only the valid reaction");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Ana Customer".to_owned()))]
    );
    assert!(route_reactions(&view, "😂").is_none());
    assert!(route_reactions(&view, "❤️").is_none());

    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        1
    );
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reaction_pending", []),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE target_external_id = 'MSG-UNKNOWN-TARGET'",
            []
        ),
        0
    );
    assert_eq!(reaction_events_count(&conn), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_selects_recent_and_dirty_chats_only() {
    let scenario = Scenario::new("selection").await;
    scenario.seed_channel(PHONE, "MSG-RECENT", JID);
    let (old_conversation, _) = scenario.seed_channel(PHONE_B, "MSG-OLD", JID_B);
    {
        let conn = scenario.connection();
        conn.execute(
            "UPDATE conversations
                SET last_message_at = 1, updated_at = 1, created_at = 1
              WHERE id = ?1",
            [old_conversation.to_string()],
        )
        .expect("ages the old conversation");
    }
    let state = scenario.state();
    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    let since = calls[0].body["where"]["messageTimestamp"]["gte"]
        .as_i64()
        .expect("gte");
    let until = calls[0].body["where"]["messageTimestamp"]["lte"]
        .as_i64()
        .expect("lte");
    assert_eq!(until - since, REACTION_STARTUP_WINDOW_MS);

    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Periodic).await;
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    let since = calls[0].body["where"]["messageTimestamp"]["gte"]
        .as_i64()
        .expect("gte");
    let until = calls[0].body["where"]["messageTimestamp"]["lte"]
        .as_i64()
        .expect("lte");
    assert_eq!(until - since, REACTION_PERIODIC_WINDOW_MS);

    scenario
        .store
        .reactions()
        .mark_dirty(scenario.org, scenario.integration, PHONE_B)
        .expect("marks the old chat dirty");
    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Periodic).await;
    let mut queried: Vec<String> = scenario
        .fake
        .calls()
        .into_iter()
        .map(|call| {
            call.body["where"]["key"]["remoteJid"]
                .as_str()
                .expect("remoteJid")
                .to_owned()
        })
        .collect();
    queried.sort();
    let mut expected = vec![JID_B.to_owned(), JID.to_owned()];
    expected.sort();
    assert_eq!(queried, expected);
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats",
            []
        ),
        0,
        "a successful pass clears the dirty mark"
    );
    drop(conn);

    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Periodic).await;
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1, "the clean old chat is not queried again");
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_bounds_pages_per_chat() {
    let scenario = Scenario::new("pages").await;
    scenario.seed_channel(PHONE, "MSG-PAGE-TARGET", JID);
    let records: Vec<Value> = (0..250)
        .map(|index| {
            reaction_record(
                JID,
                &format!("EV-PAGE-{index}"),
                "MSG-PAGE-UNKNOWN",
                true,
                "👍",
                TS_MS,
                "Account",
            )
        })
        .collect();
    scenario.fake.set_records(JID, records);
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let pages: Vec<u64> = scenario
        .fake
        .calls()
        .iter()
        .map(|call| call.body["page"].as_u64().expect("page"))
        .collect();
    assert_eq!(
        pages,
        vec![1, 2, 3, 4, reaction_sync::MAX_PAGES_PER_CHAT as u64]
    );
    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        0
    );
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reaction_pending", []),
        0
    );
    assert_eq!(reaction_events_count(&conn), 0);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats",
            []
        ),
        0,
        "a complete multi-page chat is not left dirty"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_failure_logs_category_and_does_not_abort_other_chats() {
    let scenario = Scenario::new("failure-log").await;
    let bad_jid = "5511999990010@s.whatsapp.net";
    let good_jid = "5511999990011@s.whatsapp.net";
    let (bad_conversation, bad_message) =
        scenario.seed_channel("5511999990010", "MSG-BAD", bad_jid);
    let (good_conversation, good_message) =
        scenario.seed_channel("5511999990011", "MSG-GOOD", good_jid);
    scenario.fake.fail(bad_jid);
    scenario.fake.set_records(
        good_jid,
        vec![reaction_record(
            good_jid,
            "EV-GOOD",
            "MSG-GOOD",
            false,
            "❤️",
            TS_MS,
            "CANARY-CONTACT",
        )],
    );
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let good = scenario.view(scenario.org, good_conversation, good_message);
    let (count, reactors) = route_reactions(&good, "❤️").expect("the healthy chat is applied");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("CANARY-CONTACT".to_owned()))]
    );
    assert!(
        scenario
            .view(scenario.org, bad_conversation, bad_message)
            .reactions
            .is_empty()
    );
    assert_eq!(scenario.reaction_events(scenario.org).len(), 1);
    let mut called: Vec<String> = scenario
        .fake
        .calls()
        .into_iter()
        .map(|call| {
            call.body["where"]["key"]["remoteJid"]
                .as_str()
                .expect("remoteJid")
                .to_owned()
        })
        .collect();
    called.sort();
    let mut expected = vec![bad_jid.to_owned(), good_jid.to_owned()];
    expected.sort();
    assert_eq!(called, expected);

    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE chat_key = '5511999990010'",
            []
        ),
        1,
        "a failed chat is re-marked dirty for the next pass"
    );
    drop(conn);

    let lines = reaction_log_lines(scenario.org);
    assert!(!lines.is_empty(), "the failing chat left no log line");
    assert!(
        lines.iter().any(|line| line.contains("evolution_response")),
        "no log line carries the reason category: {lines:?}"
    );
    let org = scenario.org.to_string();
    for line in &lines {
        assert!(line.contains(&org), "log lacks the org: {line}");
        assert!(line.contains("loja"), "log lacks the instance: {line}");
        for forbidden in [
            "CANARY",
            "5511999990010",
            "5511999990011",
            "@s.whatsapp.net",
            "👍",
            "❤️",
            "MSG-GOOD",
            "MSG-BAD",
            "Customer",
        ] {
            assert!(
                !line.contains(forbidden),
                "reaction log leaked `{forbidden}`: {line}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn server_start_runs_one_reconciliation_pass() {
    let mut scenario = Scenario::new("startup").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-START-TARGET", JID);
    scenario.fake.set_records(
        JID,
        vec![reaction_record(
            JID,
            "EV-START",
            "MSG-START-TARGET",
            false,
            "👍",
            TS_MS,
            "Ana Customer",
        )],
    );
    scenario.fake.clear_calls();
    scenario.serve().await;
    scenario
        .wait_for("startup reaction applied", || {
            !scenario
                .view(scenario.org, conversation, message)
                .reactions
                .is_empty()
        })
        .await;

    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    assert!(route_reactions(&view, "👍").is_some());
    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 1);
    assert_reaction_payload(&events[0], conversation, message, 1);
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    let since = calls[0].body["where"]["messageTimestamp"]["gte"]
        .as_i64()
        .expect("gte");
    let until = calls[0].body["where"]["messageTimestamp"]["lte"]
        .as_i64()
        .expect("lte");
    assert_eq!(until - since, REACTION_STARTUP_WINDOW_MS);
}

#[tokio::test(flavor = "multi_thread")]
async fn connected_state_runs_one_reconciliation_pass_and_close_does_not() {
    let mut scenario = Scenario::new("connected").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-CONNECTED-TARGET", JID);
    scenario.fake.clear_calls();
    scenario.serve().await;
    scenario
        .wait_for("startup reconciliation request", || {
            !scenario.fake.calls().is_empty()
        })
        .await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        scenario
            .view(scenario.org, conversation, message)
            .reactions
            .is_empty()
    );

    scenario.fake.clear_calls();
    scenario.fake.set_records(
        JID,
        vec![reaction_record(
            JID,
            "EV-CONNECTED",
            "MSG-CONNECTED-TARGET",
            false,
            "❤️",
            TS_MS,
            "Ana Customer",
        )],
    );
    let open = scenario.deliver(state_event("open")).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.raw);
    assert_eq!(open.body["effect"], "state");
    scenario
        .wait_for("connected reconciliation applied", || {
            !scenario
                .view(scenario.org, conversation, message)
                .reactions
                .is_empty()
        })
        .await;

    let view = scenario.view(scenario.org, conversation, message);
    assert_eq!(view.reactions_revision, 1);
    assert!(route_reactions(&view, "❤️").is_some());
    assert_eq!(scenario.reaction_events(scenario.org).len(), 1);
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    let since = calls[0].body["where"]["messageTimestamp"]["gte"]
        .as_i64()
        .expect("gte");
    let until = calls[0].body["where"]["messageTimestamp"]["lte"]
        .as_i64()
        .expect("lte");
    assert_eq!(until - since, REACTION_STARTUP_WINDOW_MS);

    scenario.fake.clear_calls();
    let close = scenario.deliver(state_event("close")).await;
    assert_eq!(close.status, StatusCode::OK, "{}", close.raw);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        scenario.fake.calls().is_empty(),
        "a disconnected state must not run reconciliation"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_worker_ticks_periodically_and_stops_when_aborted() {
    assert_eq!(
        reaction_sync::RECONCILIATION_INTERVAL,
        Duration::from_secs(60)
    );
    let scenario = Scenario::new("tick").await;
    scenario.seed_channel(PHONE, "MSG-TICK-TARGET", JID);
    scenario.fake.clear_calls();
    let state = scenario.state();
    let handle = reaction_sync::start_with_interval(&state, Duration::from_millis(100))
        .expect("reconciliation worker");
    scenario
        .wait_for("first two reconciliation passes", || {
            scenario.fake.calls().len() >= 2
        })
        .await;
    let calls = scenario.fake.calls();
    let windows: Vec<i64> = calls
        .iter()
        .map(|call| {
            call.body["where"]["messageTimestamp"]["lte"]
                .as_i64()
                .expect("lte")
                - call.body["where"]["messageTimestamp"]["gte"]
                    .as_i64()
                    .expect("gte")
        })
        .collect();
    assert_eq!(
        windows[0], REACTION_STARTUP_WINDOW_MS,
        "the first pass is Startup"
    );
    assert!(
        windows
            .iter()
            .skip(1)
            .any(|window| *window == REACTION_PERIODIC_WINDOW_MS),
        "a tick runs a Periodic pass: {windows:?}"
    );
    assert!(calls.iter().all(|call| call.instance == "loja"));
    handle.abort();
    let join = handle.await.expect_err("aborted worker");
    assert!(join.is_cancelled(), "abort must cancel the worker");
    scenario.fake.clear_calls();
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert!(
        scenario.fake.calls().is_empty(),
        "an aborted worker must not tick again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn connected_flap_is_single_flight_and_coalesces_wakes() {
    let mut scenario = Scenario::new("flap").await;
    scenario.seed_channel(PHONE, "MSG-FLAP-TARGET", JID);
    scenario.fake.clear_calls();
    scenario.serve().await;
    scenario
        .wait_for("startup pass", || {
            !scenario.fake.calls().is_empty() && scenario.fake.active() == 0
        })
        .await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    scenario.fake.clear_calls();
    scenario.fake.reset_concurrency();
    scenario.fake.set_delay(Duration::from_millis(300));
    let first = scenario.deliver(state_event("open")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    scenario
        .wait_for("first connected pass active", || {
            scenario.fake.active() >= 1
        })
        .await;
    let second = scenario.deliver(state_event("open")).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.raw);
    let third = scenario.deliver(state_event("open")).await;
    assert_eq!(third.status, StatusCode::OK, "{}", third.raw);
    scenario
        .wait_for("second sequential pass", || {
            scenario.fake.calls().len() >= 2
        })
        .await;
    scenario
        .wait_for("passes quiescent", || scenario.fake.active() == 0)
        .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(
        scenario.fake.max_active(),
        1,
        "two connected passes must not overlap"
    );
    assert_eq!(
        scenario.fake.calls().len(),
        2,
        "a flap must not queue one pass per event"
    );
    assert!(
        scenario
            .fake
            .calls()
            .iter()
            .all(|call| call.body["where"]["key"]["remoteJid"] == JID)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_mark_written_mid_pass_survives() {
    let scenario = Scenario::new("mid-pass-dirty").await;
    let (conversation, _) = scenario.seed_channel(PHONE, "MSG-MID-DIRTY", JID);
    scenario.fake.set_delay(Duration::from_millis(300));
    scenario.fake.clear_calls();
    let state = scenario.state();
    let worker_state = scenario.state();
    let task = tokio::spawn(async move {
        reaction_sync::run_pass(&worker_state, ReactionChatScope::Periodic).await;
    });
    scenario
        .wait_for("fetch in flight", || scenario.fake.active() >= 1)
        .await;
    scenario
        .store
        .reactions()
        .mark_dirty(scenario.org, scenario.integration, PHONE)
        .expect("marks dirty mid-pass");
    task.await.expect("pass task");
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE chat_key = ?1",
            [PHONE]
        ),
        1,
        "a mark written during the pass survives"
    );
    conn.execute(
        "UPDATE conversations
            SET last_message_at = 1, updated_at = 1, created_at = 1
          WHERE id = ?1",
        [conversation.to_string()],
    )
    .expect("ages conversation");
    drop(conn);
    scenario.fake.clear_calls();
    scenario.fake.set_delay(Duration::ZERO);
    reaction_sync::run_pass(&state, ReactionChatScope::Periodic).await;
    let calls = scenario.fake.calls();
    assert_eq!(
        calls.len(),
        1,
        "the aged chat is selected because its mid-pass mark survived"
    );
    assert_eq!(calls[0].body["where"]["key"]["remoteJid"], JID);
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats",
            []
        ),
        0,
        "a successful pass clears the mark it consumed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_keeps_dirty_when_pages_are_truncated() {
    let scenario = Scenario::new("truncated").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-TRUNC-TARGET", JID);
    let mut records = vec![reaction_record(
        JID,
        "EV-TRUNC-KNOWN",
        "MSG-TRUNC-TARGET",
        false,
        "👍",
        TS_MS,
        "Ana Customer",
    )];
    for index in 0..299 {
        records.push(reaction_record(
            JID,
            &format!("EV-TRUNC-{index}"),
            "MSG-TRUNC-UNKNOWN",
            true,
            "❤️",
            TS_MS + index,
            "Account",
        ));
    }
    scenario.fake.set_records(JID, records);
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let pages: Vec<u64> = scenario
        .fake
        .calls()
        .iter()
        .map(|call| call.body["page"].as_u64().expect("page"))
        .collect();
    assert_eq!(pages, vec![1, 2, 3, 4, 5]);
    let view = scenario.view(scenario.org, conversation, message);
    let (count, reactors) = route_reactions(&view, "👍").expect("known target applied");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Ana Customer".to_owned()))]
    );
    let conn = scenario.connection();
    assert_eq!(reaction_events_count(&conn), 1);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE chat_key = ?1",
            [PHONE]
        ),
        1,
        "truncation keeps the chat dirty"
    );
    conn.execute(
        "UPDATE conversations
            SET last_message_at = 1, updated_at = 1, created_at = 1
          WHERE id = ?1",
        [conversation.to_string()],
    )
    .expect("ages conversation");
    drop(conn);

    scenario.fake.clear_calls();
    reaction_sync::run_pass(&state, ReactionChatScope::Periodic).await;
    let pages: Vec<u64> = scenario
        .fake
        .calls()
        .iter()
        .map(|call| call.body["page"].as_u64().expect("page"))
        .collect();
    assert_eq!(
        pages,
        vec![1, 2, 3, 4, 5],
        "the next pass retries the chat and stays bounded"
    );
    let conn = scenario.connection();
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE chat_key = ?1",
            [PHONE]
        ),
        1
    );
    assert_eq!(
        reaction_events_count(&conn),
        1,
        "replaying unchanged records emits nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_applies_lid_and_alias_chats() {
    let lid = "100000000000001@lid";
    let alias_lid = "100000000000002@lid";
    let alias_jid = "5511999990001@s.whatsapp.net";
    let scenario = Scenario::new("lid").await;
    let (lid_conversation, lid_message) = scenario.seed_channel(lid, "MSG-LID-TARGET", lid);
    let (alias_conversation, alias_message) =
        scenario.seed_channel(PHONE_B, "MSG-LID-ALIAS-TARGET", alias_lid);
    scenario.fake.set_records(
        lid,
        vec![reaction_record(
            lid,
            "EV-LID",
            "MSG-LID-TARGET",
            false,
            "👍",
            TS_MS,
            "Ana LID",
        )],
    );
    let alias_record = json!({
        "id": "EV-LID-ALIAS",
        "key": {
            "id": "EV-LID-ALIAS",
            "remoteJid": alias_lid,
            "remoteJidAlt": alias_jid,
            "fromMe": false
        },
        "pushName": "Alias Contact",
        "messageType": "reactionMessage",
        "message": {
            "reactionMessage": {
                "key": {
                    "id": "MSG-LID-ALIAS-TARGET",
                    "remoteJid": alias_lid,
                    "fromMe": true
                },
                "text": "❤️",
                "senderTimestampMs": TS_MS
            }
        },
        "messageTimestamp": TS_MS / 1000
    });
    scenario.fake.set_records(alias_lid, vec![alias_record]);
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;

    let calls = scenario.fake.calls();
    let mut queried: Vec<String> = calls
        .iter()
        .map(|call| {
            call.body["where"]["key"]["remoteJid"]
                .as_str()
                .expect("remoteJid")
                .to_owned()
        })
        .collect();
    queried.sort();
    let mut expected = vec![lid.to_owned(), alias_lid.to_owned()];
    expected.sort();
    assert_eq!(queried, expected);
    assert!(calls.iter().all(|call| {
        call.body["where"]["key"]["remoteJidAlt"] == call.body["where"]["key"]["remoteJid"]
    }));
    let lid_view = scenario.view(scenario.org, lid_conversation, lid_message);
    let (count, reactors) = route_reactions(&lid_view, "👍").expect("LID chat reaction");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Ana LID".to_owned()))]
    );
    let alias_view = scenario.view(scenario.org, alias_conversation, alias_message);
    let (count, reactors) = route_reactions(&alias_view, "❤️").expect("alias chat reaction");
    assert_eq!(count, 1);
    assert_eq!(
        reactors,
        vec![(ReactorKind::Contact, Some("Alias Contact".to_owned()))]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_caps_selection_at_two_hundred_chats() {
    let scenario = Scenario::new("cap").await;
    let conn = scenario.connection();
    let now = scenario.store.now();
    for index in 0..205 {
        conn.execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 created_at, updated_at, last_message_at)
             VALUES (?1, ?2, ?3, ?4, 'whatsapp', ?5, 'open', ?6, ?6, ?6)",
            rusqlite::params![
                ConversationId::generate().to_string(),
                scenario.org.to_string(),
                scenario.agent.to_string(),
                scenario.integration.to_string(),
                format!("5511888{index:07}"),
                now
            ],
        )
        .expect("inserts the conversation");
    }
    drop(conn);
    scenario.fake.clear_calls();
    let state = scenario.state();
    reaction_sync::run_pass(&state, ReactionChatScope::Startup).await;
    let calls = scenario.fake.calls();
    assert_eq!(calls.len(), 200, "the store cap bounds the pass");
    let unique: HashSet<String> = calls
        .iter()
        .map(|call| {
            call.body["where"]["key"]["remoteJid"]
                .as_str()
                .expect("remoteJid")
                .to_owned()
        })
        .collect();
    assert_eq!(unique.len(), 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn reaction_during_reconciliation_pass_is_applied_without_loss() {
    let mut scenario = Scenario::new("during-pass").await;
    let (conversation, message) = scenario.seed_channel(PHONE, "MSG-DURING-TARGET", JID);
    scenario.fake.clear_calls();
    scenario.serve().await;
    scenario
        .wait_for("startup pass", || {
            !scenario.fake.calls().is_empty() && scenario.fake.active() == 0
        })
        .await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    scenario.fake.clear_calls();
    scenario.fake.set_delay(Duration::from_millis(250));
    scenario.fake.set_records(
        JID,
        vec![reaction_record(
            JID,
            "EV-DURING-RECON",
            "MSG-DURING-TARGET",
            false,
            "👍",
            TS_MS,
            "Ana Customer",
        )],
    );
    let open = scenario.deliver(state_event("open")).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.raw);
    scenario
        .wait_for("reconciliation fetch active", || {
            scenario.fake.active() >= 1
        })
        .await;
    let live = scenario
        .deliver(reaction_event(
            JID,
            "EV-DURING-WEBHOOK",
            "MSG-DURING-TARGET",
            true,
            "❤️",
            TS_MS + 1_000,
            true,
        ))
        .await;
    assert_eq!(live.status, StatusCode::OK, "{}", live.raw);
    assert_eq!(live.body["effect"], "reaction");
    scenario
        .wait_for("reconciliation applied", || {
            let view = scenario.view(scenario.org, conversation, message);
            route_reactions(&view, "❤️").is_some() && route_reactions(&view, "👍").is_some()
        })
        .await;
    let view = scenario.view(scenario.org, conversation, message);
    let (heart, heart_reactors) = route_reactions(&view, "❤️").expect("webhook reaction");
    assert_eq!(heart, 1);
    assert_eq!(heart_reactors, vec![(ReactorKind::Account, None)]);
    let (thumb, thumb_reactors) = route_reactions(&view, "👍").expect("reconciled reaction");
    assert_eq!(thumb, 1);
    assert_eq!(
        thumb_reactors,
        vec![(ReactorKind::Contact, Some("Ana Customer".to_owned()))]
    );
    let events = scenario.reaction_events(scenario.org);
    assert_eq!(events.len(), 2);
    let mut revisions: Vec<u64> = events
        .iter()
        .map(|event| payload(event)["revision"].as_u64().expect("revision"))
        .collect();
    revisions.sort();
    assert_eq!(revisions, vec![1, 2]);
    for event in &events {
        let value = payload(event);
        assert_eq!(
            payload_keys(&value),
            vec!["conversation_id", "message_id", "revision"]
        );
        assert_eq!(value["message_id"], message.to_string());
        assert_eq!(event.conversation_id, Some(conversation));
    }
    let conn = scenario.connection();
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_reactions", []),
        2
    );
    assert_eq!(reaction_events_count(&conn), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn server_shutdown_cancels_pending_connected_pass() {
    let mut scenario = Scenario::new("shutdown").await;
    scenario.seed_channel(PHONE, "MSG-SHUTDOWN-TARGET", JID);
    scenario.fake.clear_calls();
    scenario.serve().await;
    scenario
        .wait_for("startup pass", || {
            !scenario.fake.calls().is_empty() && scenario.fake.active() == 0
        })
        .await;
    tokio::time::sleep(Duration::from_millis(60)).await;
    scenario.fake.clear_calls();
    scenario.fake.reset_concurrency();
    scenario.fake.set_delay(Duration::from_millis(300));
    let first = scenario.deliver(state_event("open")).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    scenario
        .wait_for("connected pass active", || scenario.fake.active() >= 1)
        .await;
    let pending = scenario.deliver(state_event("open")).await;
    assert_eq!(pending.status, StatusCode::OK, "{}", pending.raw);
    scenario.shutdown().await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    assert_eq!(
        scenario.fake.calls().len(),
        1,
        "shutdown must not leave a detached pass behind"
    );
    assert_eq!(
        scenario.fake.max_active(),
        1,
        "the pending wake never runs after shutdown"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reconciliation_without_client_logs_failure_category() {
    let scenario = Scenario::new("no-client").await;
    scenario.seed_channel(PHONE, "MSG-NO-CLIENT", JID);
    let mut channel = scenario.channel(scenario.org, "loja", scenario.integration);
    channel.client = None;
    let state = scenario.state();
    reaction_sync::run_channel(&state, &channel, ReactionChatScope::Startup).await;
    let lines = reaction_log_lines(scenario.org);
    assert!(
        lines.iter().any(|line| line.contains("client_unavailable")),
        "no log line carries client_unavailable: {lines:?}"
    );
    for line in &lines {
        assert!(line.contains("loja"), "log lacks the instance: {line}");
        assert!(
            line.contains(&scenario.org.to_string()),
            "log lacks the org: {line}"
        );
    }
    assert!(scenario.fake.calls().is_empty());
}
