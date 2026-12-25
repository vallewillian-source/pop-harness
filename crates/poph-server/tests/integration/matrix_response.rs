use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use poph_evolution::webhook::SECRET_HEADER;
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient};
use poph_matrix::{ClientConfig, GhostIds, MatrixClient};
use poph_server::evolution::EvolutionChannel;
use poph_server::{AsReceiver, AttendantResponse, HarnessResponsePort, ResponsePort, ServerState};
use poph_store::error::StoreError;
use poph_store::{
    HumanResponse, NewAgent, NewConversation, NewHumanResponse, NewOrg, Origin, OutboxState, Page,
    Store,
};
use poph_types::{ConversationId, HarnessConfig, IntegrationId, OrgId, Secret};
use reqwest::{Client, StatusCode as StatusHttp};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const PREFIX: &str = "ph";
const SERVER_NAME: &str = "matrix-dev.local";

const HS_TOKEN: &str = "CANARIO-HS-mx18-5f3c-TAO-SECRETO";

const AS_TOKEN: &str = "CANARIO-AS-mx18-91ab-TAO-SECRETO";

const INSTANCE_A: &str = "shop-a";
const INSTANCE_B: &str = "shop-b";
const EVO_KEY: &str = "chave-evo-mx18-teste";
const WEBHOOK_SECRET: &str = "segredo-webhook-mx18";

const PHONE: &str = "5511999990000";
const JID: &str = "5511999990000@s.whatsapp.net";

const ATTENDANT: &str = "@ana:matrix-dev.local";
const ATTENDANT_NAME: &str = "Ana Attendant";

const ROOM: &str = "!sala-a:matrix-dev.local";
const ROOM_B: &str = "!sala-b:matrix-dev.local";

#[derive(Clone, Debug)]
struct Write {
    room: String,
    kind: String,
    txn: String,
    disfarcado: Option<String>,
    authorization: Option<String>,
    body: Value,
}

#[derive(Clone, Default)]
struct FakeSynapse {
    profiles: Arc<Mutex<HashMap<String, String>>>,
    writes: Arc<Mutex<Vec<Write>>>,
    profiles_read: Arc<AtomicUsize>,
}

async fn fake_profile(
    State(fake): State<FakeSynapse>,
    Path(user): Path<String>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    fake.profiles_read.fetch_add(1, Ordering::SeqCst);
    let _ = headers;
    let profiles = fake.profiles.lock().unwrap();
    match profiles.get(&user) {
        Some(name) => (
            StatusCode::OK,
            Json(json!({ "displayname": name, "avatar_url": null })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "errcode": "M_NOT_FOUND" })),
        ),
    }
}

async fn send_fake(
    State(fake): State<FakeSynapse>,
    Path((room, kind, txn)): Path<(String, String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let mut writes = fake.writes.lock().unwrap();
    let position = writes.len() + 1;
    writes.push(Write {
        room,
        kind,
        txn,
        disfarcado: query.get("user_id").cloned(),
        authorization,
        body,
    });
    (
        StatusCode::OK,
        Json(json!({ "event_id": format!("$escrito-{position}:matrix-dev.local") })),
    )
}

async fn boot_fake_synapse() -> (String, FakeSynapse) {
    let fake = FakeSynapse::default();
    {
        let mut profiles = fake.profiles.lock().unwrap();
        profiles.insert(ATTENDANT.to_owned(), ATTENDANT_NAME.to_owned());
    }
    let router = Router::new()
        .route("/pronto", get(|| async { StatusCode::OK }))
        .route("/_matrix/client/v3/profile/{user}", get(fake_profile))
        .route(
            "/_matrix/client/v3/rooms/{room}/send/{kind}/{txn}",
            put(send_fake),
        )
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Synapse");
    let address = listener.local_addr().expect("address of the fake Synapse");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake)
}

async fn wait_synapse(url: &str) {
    let client = Client::new();
    let start = Instant::now();
    loop {
        let reply = client.get(format!("{url}/pronto")).send().await;
        if reply.is_ok() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "fake Synapse did not start"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[derive(Clone, Default)]
struct FakeEvolution {
    sends: Arc<Mutex<Vec<Value>>>,
}

async fn send_via_whatsapp(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut sends = fake.sends.lock().unwrap();
    sends.push(body);
    let position = sends.len();
    (
        StatusCode::OK,
        Json(json!({ "key": { "id": format!("MSG-EVO-{position}") } })),
    )
}

async fn boot_fake_evolution() -> (String, FakeEvolution) {
    let fake = FakeEvolution::default();
    let router = Router::new()
        .route("/message/sendText/{instance}", post(send_via_whatsapp))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{address}"), fake)
}

struct PortWithFailure {
    real: HarnessResponsePort,
    fail: AtomicBool,
}

impl PortWithFailure {
    fn fresh(store: Arc<Store>) -> Self {
        Self {
            real: HarnessResponsePort::fresh(store),
            fail: AtomicBool::new(true),
        }
    }

    fn fix(&self) {
        self.fail.store(false, Ordering::SeqCst);
    }
}

impl ResponsePort for PortWithFailure {
    fn room_conversation(
        &self,
        room: &str,
    ) -> Result<Option<poph_server::matrix_response::RoomConversation>, StoreError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(StoreError::Internal("banco fora do ar (teste)".to_owned()));
        }
        self.real.room_conversation(room)
    }

    fn conversation_agent(
        &self,
        target: poph_server::matrix_response::RoomConversation,
    ) -> Result<Option<poph_types::AgentId>, StoreError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(StoreError::Internal("banco fora do ar (teste)".to_owned()));
        }
        self.real.conversation_agent(target)
    }

    fn record_response(
        &self,
        target: poph_server::matrix_response::RoomConversation,
        fresh: NewHumanResponse<'_>,
    ) -> Result<HumanResponse, StoreError> {
        self.real.record_response(target, fresh)
    }

    fn record_response_with_file(
        &self,
        target: poph_server::matrix_response::RoomConversation,
        fresh: poph_store::HumanResponseWithFile<'_>,
    ) -> Result<HumanResponse, StoreError> {
        self.real.record_response_with_file(target, fresh)
    }
}

struct PortWithoutAgent {
    real: HarnessResponsePort,
}

impl ResponsePort for PortWithoutAgent {
    fn room_conversation(
        &self,
        room: &str,
    ) -> Result<Option<poph_server::matrix_response::RoomConversation>, StoreError> {
        self.real.room_conversation(room)
    }

    fn conversation_agent(
        &self,
        _target: poph_server::matrix_response::RoomConversation,
    ) -> Result<Option<poph_types::AgentId>, StoreError> {
        Ok(None)
    }

    fn record_response(
        &self,
        target: poph_server::matrix_response::RoomConversation,
        fresh: NewHumanResponse<'_>,
    ) -> Result<HumanResponse, StoreError> {
        self.real.record_response(target, fresh)
    }

    fn record_response_with_file(
        &self,
        target: poph_server::matrix_response::RoomConversation,
        fresh: poph_store::HumanResponseWithFile<'_>,
    ) -> Result<HumanResponse, StoreError> {
        self.real.record_response_with_file(target, fresh)
    }
}

struct ScenarioConversation {
    org: OrgId,
    conversation: ConversationId,
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    org_b: OrgId,
    conversation_b: ConversationId,
    synapse: FakeSynapse,
    evo: FakeEvolution,
    url_synapse: String,
    url_evo: String,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "poph-matrix-resposta-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test folder");
        let store = Arc::new(
            Store::open_at(&dir.join("harness.db"), &dir.join("rag.db"))
                .expect("opens the database"),
        );

        let a = Self::org_with_conversation(&store, "loja-a", "Sala A", "bia-a");
        let b = Self::org_with_conversation(&store, "loja-b", "Sala B", "bia-b");

        store
            .matrix()
            .enable(a.org)
            .expect("enables the module in org A");
        store
            .matrix()
            .ensure_room(a.org, a.conversation, ROOM, None)
            .expect("grava a sala da org A");
        store
            .matrix()
            .mark_room_ready(a.org, a.conversation)
            .expect("room ready");
        store
            .matrix()
            .enable(b.org)
            .expect("enables the module in org B");
        store
            .matrix()
            .ensure_room(b.org, b.conversation, ROOM_B, None)
            .expect("grava a sala da org B");
        store
            .matrix()
            .mark_room_ready(b.org, b.conversation)
            .expect("sala B pronta");

        let (url_synapse, synapse) = boot_fake_synapse().await;
        wait_synapse(&url_synapse).await;
        let (url_evo, evo) = boot_fake_evolution().await;
        Self {
            dir,
            store,
            org: a.org,
            conversation: a.conversation,
            org_b: b.org,
            conversation_b: b.conversation,
            synapse,
            evo,
            url_synapse,
            url_evo,
        }
    }

    fn org_with_conversation(
        store: &Store,
        slug: &str,
        agent_name: &str,
        agent_slug: &str,
    ) -> ScenarioConversation {
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: agent_name.to_owned(),
                    slug: agent_slug.to_owned(),
                    ..NewAgent::default()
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
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(PHONE.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;
        ScenarioConversation { org, conversation }
    }

    fn channel(&self, org: OrgId, conversation: ConversationId, url_evo: &str) -> EvolutionChannel {
        let instance = self.instance_for(org);
        let client = EvolutionClient::new(
            ConfigEvolution::new(
                url_evo.to_owned(),
                instance,
                Secret::new(EVO_KEY.to_owned()),
            )
            .expect("fake Evolution configuration"),
        )
        .expect("fake Evolution client");
        let integration = self
            .store
            .conversations()
            .get(org, conversation)
            .expect("reads the conversation")
            .integration_id
            .expect("the conversation has an integration");
        EvolutionChannel {
            org,
            instance: instance.to_owned(),
            integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client: Some(client),
            attachment_limit: ATTACHMENT_CAP,
        }
    }

    fn instance_for(&self, org: OrgId) -> &'static str {
        if org == self.org {
            INSTANCE_A
        } else {
            INSTANCE_B
        }
    }

    async fn boot(&self, port: Arc<dyn ResponsePort>) -> Server {
        self.boot_with_matrix(port, true).await
    }

    async fn boot_without_matrix(&self, port: Arc<dyn ResponsePort>) -> Server {
        self.boot_with_matrix(port, false).await
    }

    async fn boot_with_matrix(&self, port: Arc<dyn ResponsePort>, with_matrix: bool) -> Server {
        let channels = vec![
            self.channel(self.org, self.conversation, &self.url_evo),
            self.channel(self.org_b, self.conversation_b, &self.url_evo),
        ];
        let matrix_customer = MatrixClient::new(
            ClientConfig::new(
                self.url_synapse.clone(),
                SERVER_NAME.to_owned(),
                Secret::new(AS_TOKEN.to_owned()),
            )
            .expect("Matrix client configuration"),
        )
        .expect("Matrix client");
        let ids = GhostIds::new(PREFIX, SERVER_NAME).expect("ghost ids");
        let delivery = Arc::new(
            AttendantResponse::new(port, Some(matrix_customer), ids)
                .with_blob_folder(self.dir.join("blobs")),
        );

        let mut state = ServerState::new(Arc::clone(&self.store), HarnessConfig::default())
            .expect("server state")
            .with_evolution_channels(channels);
        if with_matrix {
            state = state.with_matrix_as(Arc::new(AsReceiver::new(
                PREFIX,
                SERVER_NAME,
                Secret::new(HS_TOKEN.to_owned()),
                delivery.clone(),
            )));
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
        let server = Server {
            base: format!("http://{address}"),
            org_a: self.org,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            delivery,
            disable: Some(disable),
        };
        server.wait_boot().await;
        server
    }

    fn org_conversation(&self, org: OrgId) -> ConversationId {
        if org == self.org {
            self.conversation
        } else {
            self.conversation_b
        }
    }

    fn status(&self, org: OrgId) -> poph_store::ConversationStatus {
        self.store
            .conversations()
            .get(org, self.org_conversation(org))
            .expect("reads the conversation")
            .status
    }

    fn messages(&self, org: OrgId) -> Vec<poph_store::Message> {
        self.store
            .messages()
            .list(org, self.org_conversation(org), Page::with_limit(50))
            .expect("lists the messages")
    }

    fn sent(&self, org: OrgId) -> u64 {
        self.store
            .outbox()
            .count_by_state(org, OutboxState::Sent)
            .expect("counts the outbox")
    }

    fn pending(&self, org: OrgId) -> u64 {
        self.store
            .outbox()
            .count_by_state(org, OutboxState::Pending)
            .expect("counts the outbox")
    }

    fn whatsapp_sends(&self) -> Vec<Value> {
        self.evo.sends.lock().unwrap().clone()
    }

    fn synapse_writes(&self) -> Vec<Write> {
        self.synapse.writes.lock().unwrap().clone()
    }

    fn agent_ghost(&self) -> String {
        let agent = self
            .store
            .conversations()
            .get(self.org, self.conversation)
            .expect("reads the conversation")
            .agent_id;
        GhostIds::new(PREFIX, SERVER_NAME)
            .expect("ghost ids")
            .agent(&agent.to_string())
            .expect("agent ghost")
            .user_id()
            .to_owned()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Server {
    base: String,
    org_a: OrgId,
    client: Client,
    delivery: Arc<AttendantResponse>,
    disable: Option<oneshot::Sender<()>>,
}

impl Server {
    fn instance_for(&self, org: OrgId) -> &'static str {
        if org == self.org_a {
            INSTANCE_A
        } else {
            INSTANCE_B
        }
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
                Ok(reply) if reply.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    async fn transaction(&self, txn: &str, body: &Value) -> (StatusHttp, Value) {
        let reply = self
            .client
            .put(format!("{}/_matrix/app/v1/transactions/{txn}", self.base))
            .header("authorization", format!("Bearer {HS_TOKEN}"))
            .json(body)
            .send()
            .await
            .expect("delivers the transaction");
        let status = reply.status();
        let value = reply.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    async fn attendant_text(
        &self,
        txn: &str,
        room: &str,
        event: &str,
        text: &str,
    ) -> (StatusHttp, Value) {
        self.transaction(
            txn,
            &json!({
                "events": [{
                    "type": "m.room.message",
                    "room_id": room,
                    "sender": ATTENDANT,
                    "event_id": event,
                    "origin_server_ts": 1_795_300_000_000i64,
                    "content": { "msgtype": "m.text", "body": text }
                }]
            }),
        )
        .await
    }

    async fn webhook(&self, org: OrgId, body: &Value) -> (StatusHttp, Value) {
        let instance = self.instance_for(org);
        let reply = self
            .client
            .post(format!("{}/webhook/evolution/{org}/{instance}", self.base))
            .header(SECRET_HEADER, WEBHOOK_SECRET)
            .json(body)
            .send()
            .await
            .expect("delivers the webhook");
        let status = reply.status();
        let value = reply.json::<Value>().await.unwrap_or(Value::Null);
        (status, value)
    }

    fn counters(&self) -> &poph_server::matrix_response::ResponseCounters {
        self.delivery.counters()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
    }
}

async fn wait(label: &str, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    loop {
        if condition() {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "did not happen in time: {label}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn texts_sent(sends: &[Value]) -> Vec<String> {
    sends
        .iter()
        .map(|send| {
            send.get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn module_absent_keeps_the_whatsapp_webhook_and_answers_404_on_the_application_service() {
    let scenario = Scenario::new("module-absent").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot_without_matrix(port).await;

    let reply = server
        .client
        .put(format!(
            "{}/_matrix/app/v1/transactions/txn-module-absent",
            server.base
        ))
        .header("authorization", format!("Bearer {HS_TOKEN}"))
        .json(&json!({"events": []}))
        .send()
        .await
        .expect("Application Service request");
    assert_eq!(reply.status(), StatusHttp::NOT_FOUND);

    let (status, _) = server
        .webhook(
            scenario.org,
            &json!({
                "event": "connection.update",
                "instance": scenario.instance_for(scenario.org),
                "apikey": EVO_KEY,
                "data": {"state": "open"}
            }),
        )
        .await;
    assert_eq!(status, StatusHttp::OK);

    let reply = server
        .client
        .get(format!("{}/metrics", server.base))
        .send()
        .await
        .expect("metrics request");
    assert_eq!(reply.status(), StatusHttp::OK);
    let metrics = reply.text().await.expect("metrics body");
    assert!(
        !metrics.contains("poph_matrix_"),
        "a disabled module may not publish a matrix metric"
    );
}

#[tokio::test]
async fn attendant_reply_becomes_prefixed_send_and_transfers() {
    let scenario = Scenario::new("a2").await;
    let server = scenario
        .boot(Arc::new(HarnessResponsePort::fresh(Arc::clone(
            &scenario.store,
        ))))
        .await;

    let (status, body) = server
        .attendant_text(
            "txn-1",
            ROOM,
            "$evento-1:matrix-dev.local",
            "hello, how are you?",
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    assert_eq!(body, json!({}));

    wait("the sending goes out through Evolution", || {
        !scenario.whatsapp_sends().is_empty() && scenario.sent(scenario.org) == 1
    })
    .await;
    let sends = scenario.whatsapp_sends();
    assert_eq!(sends.len(), 1, "one attendant message = one sending");
    assert_eq!(
        texts_sent(&sends),
        vec!["*[Ana Attendant]*:\nhello, how are you?".to_owned()]
    );

    assert_eq!(
        scenario.status(scenario.org),
        poph_store::ConversationStatus::Transferred
    );

    let messages = scenario.messages(scenario.org);
    assert_eq!(messages.len(), 1);
    let message = &messages[0];
    assert_eq!(message.origin, Origin::Human);
    assert_eq!(message.text, "hello, how are you?");
    assert_eq!(
        message.external_id.as_deref(),
        Some("$evento-1:matrix-dev.local")
    );
    assert_eq!(message.author_name.as_deref(), Some("Ana Attendant"));

    assert_eq!(scenario.sent(scenario.org), 1);
    assert_eq!(scenario.pending(scenario.org), 0);

    let (status, _) = server
        .webhook(
            scenario.org,
            &json!({
                "event": "messages.upsert",
                "instance": scenario.instance_for(scenario.org),
                "apikey": EVO_KEY,
                "destination": "http://harness.test/webhook/evolution/x/store",
                "data": {
                    "key": { "id": "MSG-CLIENTE-1", "remoteJid": JID, "fromMe": false },
                    "pushName": "Test Customer",
                    "messageType": "conversation",
                    "message": { "conversation": "and now?" },
                    "messageTimestamp": 1_795_300_100i64
                }
            }),
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    wait("a mensagem do cliente ser gravada", || {
        scenario.messages(scenario.org).len() == 2
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        scenario.whatsapp_sends().len(),
        1,
        "the agent did not answer"
    );
    assert_eq!(
        scenario.status(scenario.org),
        poph_store::ConversationStatus::Transferred
    );

    assert_eq!(
        scenario.status(scenario.org_b),
        poph_store::ConversationStatus::Open
    );
    assert_eq!(scenario.sent(scenario.org_b), 0);
}

#[tokio::test]
async fn resend_of_same_transaction_or_event_makes_no_second_send() {
    let scenario = Scenario::new("a3").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (first, _) = server
        .attendant_text(
            "txn-repetida",
            ROOM,
            "$evento-repetido:matrix-dev.local",
            "oi",
        )
        .await;
    let (second, _) = server
        .attendant_text(
            "txn-repetida",
            ROOM,
            "$evento-repetido:matrix-dev.local",
            "oi",
        )
        .await;
    let (third, _) = server
        .attendant_text("txn-other", ROOM, "$evento-repetido:matrix-dev.local", "oi")
        .await;

    assert_eq!(first, StatusHttp::OK);
    assert_eq!(second, StatusHttp::OK);
    assert_eq!(third, StatusHttp::OK);

    wait("the sending goes out through Evolution", || {
        scenario.sent(scenario.org) == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        scenario.whatsapp_sends().len(),
        1,
        "a resend does not duplicate the sending"
    );
    assert_eq!(
        scenario.messages(scenario.org).len(),
        1,
        "one message in the history"
    );
    assert_eq!(
        server.counters().duplicates.load(Ordering::SeqCst),
        1,
        "the resend with a new transaction was recognized as duplicated"
    );
}

#[tokio::test]
async fn event_from_one_org_does_not_touch_other_org_conversation() {
    let scenario = Scenario::new("a9").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, _) = server
        .attendant_text(
            "txn-a",
            ROOM,
            "$evento-a:matrix-dev.local",
            "resposta da org A",
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    wait("o envio da org A sair", || scenario.sent(scenario.org) == 1).await;

    assert_eq!(
        scenario.status(scenario.org),
        poph_store::ConversationStatus::Transferred
    );
    assert_eq!(
        scenario.status(scenario.org_b),
        poph_store::ConversationStatus::Open,
        "the conversation of org B stays open"
    );
    assert!(
        scenario.messages(scenario.org_b).is_empty(),
        "nothing written in org B"
    );
    assert_eq!(scenario.sent(scenario.org_b), 0, "nothing sent by org B");

    let (status, _) = server
        .attendant_text(
            "txn-b",
            ROOM_B,
            "$evento-b:matrix-dev.local",
            "resposta da org B",
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    wait("o envio da org B sair", || {
        scenario.sent(scenario.org_b) == 1
    })
    .await;
    assert_eq!(
        scenario.messages(scenario.org).len(),
        1,
        "org A stayed as it was"
    );
    assert_eq!(scenario.sent(scenario.org), 1);
}

#[tokio::test]
async fn closed_conversation_does_not_send_and_notifies_room() {
    let scenario = Scenario::new("encerrada").await;
    let conversation = scenario
        .store
        .conversations()
        .get(scenario.org, scenario.conversation)
        .expect("reads the conversation");
    scenario
        .store
        .conversations()
        .close_audited(
            scenario.org,
            scenario.conversation,
            conversation.version,
            "teste".to_owned(),
        )
        .expect("ends the conversation");
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, _) = server
        .attendant_text(
            "txn-fechada",
            ROOM,
            "$evento-fechado:matrix-dev.local",
            "oi",
        )
        .await;
    assert_eq!(
        status,
        StatusHttp::OK,
        "a closed conversation is not a transport error"
    );

    wait("the notice appears in the room", || {
        !scenario.synapse_writes().is_empty()
    })
    .await;
    let writes = scenario.synapse_writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0].body.get("body").and_then(Value::as_str),
        Some(poph_server::matrix_response::CLOSED_CONVERSATION_NOTICE)
    );
    assert_eq!(
        writes[0].body.get("msgtype").and_then(Value::as_str),
        Some("m.notice")
    );
    assert_eq!(
        scenario.whatsapp_sends().len(),
        0,
        "nothing goes to the customer"
    );
    assert!(
        scenario.messages(scenario.org).is_empty(),
        "nothing written in the history"
    );
    assert_eq!(
        scenario.status(scenario.org),
        poph_store::ConversationStatus::Closed
    );
}

#[tokio::test]
async fn unknown_room_is_ignored_with_200() {
    let scenario = Scenario::new("unknown").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, body) = server
        .attendant_text(
            "txn-estranha",
            "!room-that-does-not-exist:matrix-dev.local",
            "$evento-x:matrix-dev.local",
            "oi",
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    assert_eq!(body, json!({}));
    assert_eq!(server.counters().unknown_rooms.load(Ordering::SeqCst), 1);
    assert!(scenario.messages(scenario.org).is_empty());
    assert!(scenario.messages(scenario.org_b).is_empty());
    assert_eq!(scenario.sent(scenario.org), 0);
}

#[tokio::test]
async fn db_failure_gives_503_and_resend_processes() {
    let scenario = Scenario::new("failure").await;
    let port = Arc::new(PortWithFailure::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port.clone()).await;

    let (status, _) = server
        .attendant_text(
            "txn-instavel",
            ROOM,
            "$evento-instavel:matrix-dev.local",
            "oi",
        )
        .await;
    assert_eq!(
        status,
        StatusHttp::SERVICE_UNAVAILABLE,
        "our transient error is 5xx (Synapse resends), never 4xx"
    );

    port.fix();
    let (status, _) = server
        .attendant_text(
            "txn-instavel",
            ROOM,
            "$evento-instavel:matrix-dev.local",
            "oi",
        )
        .await;
    assert_eq!(
        status,
        StatusHttp::OK,
        "the same transaction is reprocessed"
    );

    wait("the send goes out after the resend", || {
        scenario.sent(scenario.org) == 1
    })
    .await;
    assert_eq!(scenario.whatsapp_sends().len(), 1);
}

#[tokio::test]
async fn file_synapse_no_longer_delivers_becomes_notice_not_sent_to_customer() {
    let scenario = Scenario::new("midia").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, _) = server
        .transaction(
            "txn-midia",
            &json!({
                "events": [{
                    "type": "m.room.message",
                    "room_id": ROOM,
                    "sender": ATTENDANT,
                    "event_id": "$evento-midia:matrix-dev.local",
                    "content": {
                        "msgtype": "m.image",
                        "body": "foto.png",
                        "url": "mxc://matrix-dev.local/nao-existe"
                    }
                }]
            }),
        )
        .await;
    assert_eq!(status, StatusHttp::OK);

    wait("the media notice appears in the room", || {
        !scenario.synapse_writes().is_empty()
    })
    .await;
    let writes = scenario.synapse_writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0].body.get("body").and_then(Value::as_str),
        Some(
            "I could not send the file to the customer: I could not download the file from the room"
        )
    );
    assert_eq!(
        writes[0].body.get("msgtype").and_then(Value::as_str),
        Some("m.notice")
    );
    assert_eq!(
        scenario.whatsapp_sends().len(),
        0,
        "without the file, nothing goes out to the customer"
    );
    assert!(scenario.messages(scenario.org).is_empty());
    assert_eq!(
        scenario.status(scenario.org),
        poph_store::ConversationStatus::Open,
        "without a file, the conversation is not transferred"
    );
}

#[tokio::test]
async fn attendant_name_is_read_once_and_cached() {
    let scenario = Scenario::new("cache-nome").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, _) = server
        .attendant_text("txn-n1", ROOM, "$evento-n1:matrix-dev.local", "first")
        .await;
    assert_eq!(status, StatusHttp::OK);
    let (status, _) = server
        .attendant_text("txn-n2", ROOM, "$evento-n2:matrix-dev.local", "second")
        .await;
    assert_eq!(status, StatusHttp::OK);

    wait("both sendings go out", || {
        scenario.whatsapp_sends().len() == 2
    })
    .await;
    assert_eq!(
        scenario.synapse.profiles_read.load(Ordering::SeqCst),
        1,
        "the profile of the same attendant is read only once within the validity"
    );
    let sends = scenario.whatsapp_sends();
    assert!(
        texts_sent(&sends)
            .iter()
            .all(|text| text.starts_with("*[Ana Attendant]*:\n"))
    );
    assert!(server.delivery.name_ttl() > Duration::ZERO);
}

#[tokio::test]
async fn conversation_without_agent_does_not_fetch_media_or_invent_signature() {
    let scenario = Scenario::new("without-agent").await;
    let port = Arc::new(PortWithoutAgent {
        real: HarnessResponsePort::fresh(Arc::clone(&scenario.store)),
    });
    let server = scenario.boot(port).await;

    let (status, _) = server
        .transaction(
            "txn-without-agent",
            &json!({
                "events": [{
                    "type": "m.room.message",
                    "room_id": ROOM,
                    "sender": ATTENDANT,
                    "event_id": "$without-agent:matrix-dev.local",
                    "content": {
                        "msgtype": "m.image",
                        "body": "foto.png",
                        "url": "mxc://matrix-dev.local/sem-agente"
                    }
                }]
            }),
        )
        .await;
    assert_eq!(
        status,
        StatusHttp::OK,
        "without a signature it is a reported failure, not a transport error"
    );

    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        scenario.synapse_writes().is_empty(),
        "without the agent ghost there is no notice in the room: {:?}",
        scenario.synapse_writes()
    );
    assert!(
        scenario.whatsapp_sends().is_empty(),
        "the file does not go to the customer"
    );
    assert_eq!(
        server
            .delivery
            .counters()
            .unsigned_assets
            .load(Ordering::SeqCst),
        1,
        "the case is counted to appear in the operation"
    );
}

#[tokio::test]
async fn synapse_and_harness_tokens_do_not_leak_to_customer_or_room() {
    let scenario = Scenario::new("canario").await;
    let port = Arc::new(HarnessResponsePort::fresh(Arc::clone(&scenario.store)));
    let server = scenario.boot(port).await;

    let (status, body) = server
        .attendant_text(
            "txn-canario",
            ROOM,
            "$evento-canario:matrix-dev.local",
            "oi",
        )
        .await;
    assert_eq!(status, StatusHttp::OK);
    let reply_text = body.to_string();
    assert!(!reply_text.contains(HS_TOKEN));
    assert!(!reply_text.contains(AS_TOKEN));

    let (status, _) = server
        .transaction(
            "txn-canario-midia",
            &json!({
                "events": [{
                    "type": "m.room.message",
                    "room_id": ROOM,
                    "sender": ATTENDANT,
                    "event_id": "$evento-canario-midia:matrix-dev.local",
                    "content": { "msgtype": "m.file", "body": "contrato.pdf", "url": "mxc://x/y" }
                }]
            }),
        )
        .await;
    assert_eq!(status, StatusHttp::OK);

    wait("the sendings go out", || {
        scenario.whatsapp_sends().len() == 1 && !scenario.synapse_writes().is_empty()
    })
    .await;

    let for_customer =
        serde_json::to_string(&scenario.whatsapp_sends()).expect("serializa o envio");
    assert!(!for_customer.contains(HS_TOKEN));
    assert!(!for_customer.contains(AS_TOKEN));

    let writes = scenario.synapse_writes();
    let for_synapse = writes
        .iter()
        .map(|write| {
            format!(
                "{} {} {} {} {}",
                write.room,
                write.kind,
                write.txn,
                write.disfarcado.clone().unwrap_or_default(),
                serde_json::to_string(&write.body).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!for_synapse.contains(HS_TOKEN));
    assert!(
        !for_synapse.contains(AS_TOKEN),
        "the token goes only in the header"
    );
    assert!(
        writes[0]
            .authorization
            .as_deref()
            .is_some_and(|value| value == format!("Bearer {AS_TOKEN}")),
        "the Harness token travels in the Authorization header"
    );
    let ghost = scenario.agent_ghost();
    assert_eq!(
        writes[0].disfarcado.as_deref(),
        Some(ghost.as_str()),
        "the notice is written in the name of the agent ghost, never the human attendant"
    );
    assert!(
        !ghost.starts_with(ATTENDANT),
        "sanity: the agent ghost is from the AS namespace, and the attendant is not"
    );
}
