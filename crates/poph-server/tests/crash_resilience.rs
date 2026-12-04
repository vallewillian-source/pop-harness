use std::fs;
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
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, Script};
use poph_server::ServerState;
use poph_server::turn_input::INTERRUPTED_REASON;
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, Page, Role, Store, TurnState,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{ConversationId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, StatusCode};
use serde_json::Value;
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-hr57";
const QUESTION: &str = "what is the delivery deadline?";
const RESPONSE: &str = "the deadline is five business days";

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash argon2")
        .to_string()
}

fn multipart(text: &str) -> (String, Vec<u8>) {
    let limit = "hr57-boundary";
    let body = format!(
        "--{limit}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n{text}\r\n--{limit}--\r\n"
    )
    .into_bytes();
    (format!("multipart/form-data; boundary={limit}"), body)
}

fn test_folder(label: &str) -> PathBuf {
    let timestamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let folder = std::env::temp_dir().join(format!(
        "poph-resiliencia-{label}-{}-{timestamp}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("dados")).expect("data folder");
    folder
}

fn configuration(folder: &Path) -> HarnessConfig {
    let mut config = HarnessConfig::default();
    config.data.directory = folder.join("dados");
    config.server.port = 7484;
    config.admin.global_tokens = vec![GlobalTokenConfig {
        label: "teste".to_owned(),
        hash: hash_argon2(TOKEN_GLOBAL),
    }];
    config.validate().expect("valid configuration");
    config
}

fn open_store(folder: &Path) -> (Arc<Store>, HarnessConfig) {
    let config = configuration(folder);
    let store = Arc::new(Store::open(&config).expect("opens the database"));
    (store, config)
}

fn seed_org_and_agent(store: &Store) -> (OrgId, poph_types::AgentId) {
    let org = store
        .orgs()
        .create(NewOrg {
            name: "Org HR-57".to_owned(),
            slug: "org-hr57".to_owned(),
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
                grouping_window_ms: 1,
                ..Default::default()
            },
        )
        .expect("agente")
        .id;
    (org, agent)
}

fn open_conversation(
    store: &Store,
    org: OrgId,
    agent: poph_types::AgentId,
    channel: &str,
) -> ConversationId {
    store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: channel.to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("conversa")
        .id
}

fn record_question(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
) -> poph_types::MessageId {
    store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect("mensagem")
        .id
}

struct Server {
    base: String,
    client: Client,
    store: Arc<Store>,
    org: OrgId,
    agent: poph_types::AgentId,
    disable: Option<oneshot::Sender<()>>,
    folder: PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Server {
    async fn boot(
        label: &str,
        prepare: impl FnOnce(&Store) -> (OrgId, poph_types::AgentId),
        scripts: Vec<Script>,
        reservation_expiry: Option<Duration>,
    ) -> Self {
        let folder = test_folder(label);
        let (store, config) = open_store(&folder);
        let (org, agent) = prepare(&store);

        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let provider: Arc<dyn LlmProvider> = fake.clone();
        let engine = TurnEngine::new(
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
        let engine = Arc::new(engine);
        let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::new(Arc::clone(&store), actors, FlowOptions::default());
        processor.attach_io(flow.clone());

        let mut state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_engine(engine)
            .with_turn(flow, Duration::from_millis(20));
        if let Some(expiry) = reservation_expiry {
            state = state.with_reservation_ttl(expiry);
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
        let server = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            store,
            org,
            agent,
            disable: Some(disable),
            folder,
        };
        server.wait_boot().await;
        server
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
        body["id"].as_str().expect("conversation id").to_owned()
    }

    async fn send(&self, conversation: &str, text: &str) -> reqwest::Response {
        let (kind, body) = multipart(text);
        self.client
            .post(format!(
                "{}{}/{conversation}/messages",
                self.base,
                self.root()
            ))
            .bearer_auth(TOKEN_GLOBAL)
            .header("content-type", kind)
            .body(body)
            .send()
            .await
            .expect("sends the message")
    }

    async fn wait_turn_finish(&self, conversation: ConversationId) -> (String, Option<String>) {
        let start = Instant::now();
        loop {
            let turns = self
                .store
                .turns()
                .list(self.org, conversation, Page::with_limit(50))
                .expect("turnos");
            if let Some(turn) = turns.last()
                && turn.state != TurnState::Running
            {
                return (turn.state.as_text().to_owned(), turn.error.clone());
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "the turn did not finish in time: {turns:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn outbound_messages(&self, conversation: ConversationId) -> usize {
        self.store
            .messages()
            .list(self.org, conversation, Page::with_limit(200))
            .expect("mensagens")
            .iter()
            .filter(|message| message.direction == Direction::Outbound)
            .count()
    }

    fn inbound_messages(&self, conversation: ConversationId) -> usize {
        self.store
            .messages()
            .list(self.org, conversation, Page::with_limit(200))
            .expect("mensagens")
            .iter()
            .filter(|message| message.direction == Direction::Inbound)
            .count()
    }
}

fn scripted_ok() -> Script {
    Script::Events(vec![
        LlmEvent::Text(RESPONSE.into()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

#[tokio::test]
async fn turn_interrupted_becomes_failed_on_boot_and_the_conversation_accepts_the_next_message() {
    let (previous_conversation, previous_turn) =
        (std::cell::Cell::new(None), std::cell::Cell::new(None));
    let server = Server::boot(
        "orfao",
        |store| {
            let (org, agent) = seed_org_and_agent(store);
            let conversation = open_conversation(store, org, agent, "test");
            record_question(store, org, conversation, QUESTION);
            let turn = store
                .turns()
                .start(org, conversation, Some(agent))
                .expect("turn of the previous process");
            previous_conversation.set(Some(conversation));
            previous_turn.set(Some(turn.id));
            (org, agent)
        },
        vec![scripted_ok(), scripted_ok()],
        None,
    )
    .await;

    let conversation = previous_conversation.get().expect("conversa semeada");
    let turn = previous_turn.get().expect("turno semeado");

    let recorded = server
        .store
        .turns()
        .get(server.org, turn)
        .expect("turn recorded");
    assert_eq!(recorded.state, TurnState::Failed);
    assert_eq!(recorded.error.as_deref(), Some(INTERRUPTED_REASON));
    assert!(
        recorded.finished_at.is_some(),
        "the orphan turn gets an end time"
    );

    assert_eq!(server.inbound_messages(conversation), 1);
    assert_eq!(server.outbound_messages(conversation), 0);

    let response = server.send(&conversation.to_string(), "e o frete?").await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "without 409 turn_in_progress"
    );
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("event: fim"), "o turno novo fecha: {body}");
    assert!(
        body.contains("\"state\":\"done\""),
        "the new turn finishes: {body}"
    );

    let (state, error) = server.wait_turn_finish(conversation).await;
    assert_eq!(state, "done", "the last turn finished: {error:?}");
    assert_eq!(
        server.outbound_messages(conversation),
        1,
        "a single agent reply in the conversation"
    );
}

#[tokio::test]
async fn model_unavailable_leaves_turn_failed_without_losing_the_message() {
    let server = Server::boot(
        "indisponivel",
        seed_org_and_agent,
        vec![
            Script::Failure(LlmError::Unavailable {
                attempts: 2,
                last_error: "HTTP 503".to_owned(),
            }),
            scripted_ok(),
        ],
        None,
    )
    .await;
    let conversation = server.create_conversation().await;

    let response = server.send(&conversation, QUESTION).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(
        body.contains("\"state\":\"failed\""),
        "the turn end says it failed: {body}"
    );
    assert!(
        !body.contains("\"state\":\"done\""),
        "it never finishes without an answer: {body}"
    );

    let id: ConversationId = conversation.parse().expect("conversa");
    let (state, error) = server.wait_turn_finish(id).await;
    assert_eq!(state, "failed");
    assert!(
        error.as_deref().is_some_and(|error| !error.is_empty()),
        "the failure reason is recorded: {error:?}"
    );
    assert_eq!(server.inbound_messages(id), 1, "the message is not lost");
    assert_eq!(
        server.outbound_messages(id),
        0,
        "it does not invent an answer"
    );

    let response = server.send(&conversation, "can it try again?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(
        body.contains("\"state\":\"done\""),
        "the second turn finishes: {body}"
    );
    assert_eq!(
        server.outbound_messages(id),
        1,
        "one answer, without duplicating"
    );
}

#[tokio::test]
async fn cut_stream_leaves_turn_failed_without_partial_reply() {
    let server = Server::boot(
        "stream-cortado",
        seed_org_and_agent,
        vec![
            Script::Pending {
                events: vec![LlmEvent::Text("the deadline is ".into())],
                after: Duration::from_millis(50),
                error: LlmError::ConnectionInterrupted("connection dropped".to_owned()),
            },
            scripted_ok(),
        ],
        None,
    )
    .await;
    let conversation = server.create_conversation().await;

    let response = server.send(&conversation, QUESTION).await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(
        body.contains("\"state\":\"failed\""),
        "the turn fails: {body}"
    );

    let id: ConversationId = conversation.parse().expect("conversa");
    let (state, error) = server.wait_turn_finish(id).await;
    assert_eq!(state, "failed");
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("dropped")),
        "the cutoff reason is recorded: {error:?}"
    );
    assert_eq!(
        server.outbound_messages(id),
        0,
        "partial text does not become a reply in the conversation"
    );

    let response = server.send(&conversation, "what's up?").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await.expect("SSE body");
    assert!(body.contains("\"state\":\"done\""));
}

#[tokio::test]
async fn console_outbox_stuck_in_sending_is_confirmed_on_boot() {
    let server = Server::boot(
        "console-preso",
        |store| {
            let (org, agent) = seed_org_and_agent(store);
            let conversation = open_conversation(store, org, agent, "test");
            let turn = store
                .turns()
                .start(org, conversation, Some(agent))
                .expect("turn of the previous process");
            let (_, item) = store
                .outbox()
                .enqueue(
                    org,
                    poph_store::NewOutboxItem {
                        conversation_id: conversation,
                        turn_id: turn.id,
                        seq: 0,
                        kind: "text".to_owned(),
                        content_json: "{\"text\":\"answer already shown\"}".to_owned(),
                    },
                )
                .expect("queues the reply");
            store
                .outbox()
                .start_send(org, item.id)
                .expect("marks as sending");
            (org, agent)
        },
        Vec::new(),
        None,
    )
    .await;

    let start = Instant::now();
    loop {
        let sent = server
            .store
            .outbox()
            .count_by_state(server.org, poph_store::OutboxState::Sent)
            .expect("conta a fila");
        if sent == 1 {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the item stuck in `sending` was not confirmed at start"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        server
            .store
            .outbox()
            .count_by_state(server.org, poph_store::OutboxState::Sending)
            .expect("conta a fila"),
        0,
        "nothing stays in sending"
    );
}

#[tokio::test]
async fn test_turn_reservation_expires() {
    let folder = test_folder("reserva");
    let (store, config) = open_store(&folder);
    let (org, agent) = seed_org_and_agent(&store);
    let conversation = open_conversation(&store, org, agent, "test");
    let state = ServerState::new(store, config)
        .expect("estado")
        .with_reservation_ttl(Duration::from_millis(60));

    assert!(state.reserve_test_turn(conversation));
    assert!(
        !state.reserve_test_turn(conversation),
        "while it is valid, the second tab receives 409"
    );
    tokio::time::sleep(Duration::from_millis(90)).await;
    assert!(
        state.reserve_test_turn(conversation),
        "once the reservation expires, the conversation accepts a message again"
    );
    state.release_test_turn(conversation);
    assert!(state.reserve_test_turn(conversation));
    let _ = fs::remove_dir_all(&folder);
}
