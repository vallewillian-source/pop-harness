use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use poph_agent::actors::{ActorOptions, Actors, BoxFuture, Processor, Task};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{
    Backoff, Flow, FlowOptions, InputEvent, OutputTransport, ReceivedMessage, SendFailure,
    SendFuture,
};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::FakeProvider;
use poph_store::{
    Direction, NewAgent, NewConversation, NewInboxItem, NewMessage, NewOrg, NewOutboxItem,
    OutboxItem, OutboxState, Role, Store,
};
use poph_types::{ConversationId, IntegrationId, MessageId, OrgId, TurnId};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    integration: IntegrationId,
    conversation: ConversationId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("poph-hr12-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("cria a pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org HR-12".to_owned(),
                slug: format!("org-hr12-{label}"),
                config_json: String::new(),
            })
            .expect("cria a org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agente {label}"),
                    slug: format!("agente-{label}"),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("abre a conversa");
        Self {
            folder,
            store,
            org,
            integration: IntegrationId::generate(),
            conversation: conversation.id,
        }
    }

    fn reopen(&mut self) {
        self.store = Arc::new(
            Store::open_at(&self.folder.join("harness.db"), &self.folder.join("rag.db"))
                .expect("reabre o banco"),
        );
    }

    fn event(&self, message: MessageId) -> String {
        InputEvent {
            conversation: self.conversation,
            message,
        }
        .for_json()
        .expect("serializa o evento")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

struct ProcessorTest {
    registration: Arc<Record>,
    flow: Arc<OnceLock<Flow>>,
}

#[derive(Default)]
struct Record {
    arrived: Mutex<Vec<Task>>,
    wait: Duration,
}

impl Record {
    fn quantity(&self) -> usize {
        self.arrived.lock().expect("without poison").len()
    }
}

impl Processor for ProcessorTest {
    fn process(&self, task: Task) -> BoxFuture {
        let registration = Arc::clone(&self.registration);
        let flow = Arc::clone(&self.flow);
        Box::pin(async move {
            if !registration.wait.is_zero() {
                tokio::time::sleep(registration.wait).await;
            }
            registration
                .arrived
                .lock()
                .expect("without poison")
                .push(task);
            if let (Some(entry), Some(flow)) = (task.entry, flow.get()) {
                flow.concluir_entry(task.org, entry, None)?;
            }
            Ok(())
        })
    }
}

struct NoProcess;

impl Processor for NoProcess {
    fn process(&self, _task: Task) -> BoxFuture {
        Box::pin(async { Ok(()) })
    }
}

fn build_flow(
    scenario: &Scenario,
    options: FlowOptions,
    options_actors: ActorOptions,
    wait: Duration,
) -> (Flow, Actors, Arc<Record>) {
    let registration = Arc::new(Record {
        arrived: Mutex::new(Vec::new()),
        wait,
    });
    let flow_stored: Arc<OnceLock<Flow>> = Arc::new(OnceLock::new());
    let actors = Actors::new(
        Arc::new(ProcessorTest {
            registration: Arc::clone(&registration),
            flow: Arc::clone(&flow_stored),
        }),
        options_actors,
        MetricsMemory::own(),
    );
    let flow = Flow::new(Arc::clone(&scenario.store), actors.clone(), options);
    let _ = flow_stored.set(flow.clone());
    (flow, actors, registration)
}

fn options_fast() -> FlowOptions {
    FlowOptions {
        backoff: Backoff {
            base: Duration::ZERO,
            factor: 2,
            cap: Duration::ZERO,
        },
        ..FlowOptions::default()
    }
}

fn options_actors(cap_queue: usize) -> ActorOptions {
    ActorOptions {
        idleness: Duration::from_secs(60),
        queue_by_conversation: cap_queue,
        max_actors: 32,
    }
}

struct TransportTest {
    sends: AtomicUsize,
    received: Mutex<Vec<OutboxItem>>,
    failure: Mutex<Option<SendFailure>>,
    wait: Duration,
}

impl TransportTest {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            sends: AtomicUsize::new(0),
            received: Mutex::new(Vec::new()),
            failure: Mutex::new(None),
            wait: Duration::ZERO,
        })
    }

    fn with_wait(wait: Duration) -> Arc<Self> {
        let mut transport = Self::new();
        Arc::get_mut(&mut transport).expect("freshly-created").wait = wait;
        transport
    }

    fn with_failure(failure: SendFailure) -> Arc<Self> {
        let transport = Self::new();
        *transport.failure.lock().expect("without poison") = Some(failure);
        transport
    }

    fn sends(&self) -> usize {
        self.sends.load(Ordering::SeqCst)
    }
}

impl OutputTransport for TransportTest {
    fn send(&self, item: OutboxItem) -> SendFuture {
        self.sends.fetch_add(1, Ordering::SeqCst);
        self.received.lock().expect("without poison").push(item);
        let failure = self.failure.lock().expect("without poison").clone();
        let wait = self.wait;
        Box::pin(async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            match failure {
                Some(failure) => Err(failure),
                None => Ok(()),
            }
        })
    }
}

fn enqueue_text(flow: &Flow, scenario: &Scenario, turn: TurnId, seq: u32) -> OutboxItem {
    let (_new, item) = flow
        .enqueue_output(
            scenario.org,
            NewOutboxItem {
                conversation_id: scenario.conversation,
                turn_id: turn,
                seq,
                kind: "text".to_owned(),
                content_json: format!("{{\"text\":\"resposta {seq}\"}}"),
            },
        )
        .expect("enqueues the output");
    item
}

fn write_message(scenario: &Scenario, turn: Option<TurnId>) -> MessageId {
    scenario
        .store
        .messages()
        .write(
            scenario.org,
            NewMessage {
                conversation_id: scenario.conversation,
                direction: Direction::Inbound,
                role: Role::User,
                text: "oi".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: turn,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect("records the message")
        .id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_message_delivered_two_times_processed_once() {
    let scenario = Scenario::new("duplicada");
    let (flow, actors, registration) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    let message = write_message(&scenario, None);

    let first = flow
        .receive_message(
            scenario.org,
            ReceivedMessage {
                integration_id: scenario.integration,
                external_id: "wamid-1".to_owned(),
                conversation: scenario.conversation,
                text: "oi".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("primeira entrega");
    assert_eq!(
        first.situation,
        poph_store::Received::New,
        "the first delivery is new"
    );

    let second_one = flow
        .receive_message(
            scenario.org,
            ReceivedMessage {
                integration_id: scenario.integration,
                external_id: "wamid-1".to_owned(),
                conversation: scenario.conversation,
                text: "oi".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("redelivery is not an error");
    assert_eq!(
        second_one.situation,
        poph_store::Received::Duplicate,
        "the second delivery is discarded as duplicated"
    );
    assert_eq!(
        second_one.item.id, first.item.id,
        "both deliveries point to the same inbox item"
    );
    assert_eq!(
        second_one.message.id, first.message.id,
        "and to the same message"
    );

    let raw = flow
        .receive(
            scenario.org,
            NewInboxItem {
                integration_id: scenario.integration,
                external_id: "wamid-1".to_owned(),
                event_json: scenario.event(message),
            },
        )
        .expect("entrega crua");
    assert_eq!(raw, poph_store::Received::Duplicate);

    for _ in 0..3 {
        flow.dispatch(scenario.org).expect("despacha");
        assert!(actors.wait_queues_empty(Duration::from_secs(5)).await);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    assert_eq!(registration.quantity(), 1, "a single processing");
    assert_eq!(
        flow.statistics(scenario.org)
            .expect("statistics")
            .entry_pending,
        0,
        "the item left the queue after being finished"
    );
    assert_eq!(
        flow.metrics().entries_duplicated.value(),
        2,
        "both redeliveries count as duplicated"
    );
}

#[test]
fn child_records_entry_locks() {
    let Ok(label) = std::env::var("POPH_HR12_CHILD") else {
        return;
    };
    if label != "entrada" {
        return;
    }
    let folder = PathBuf::from(std::env::var("POPH_HR12_FOLDER").expect("pasta no ambiente"));
    let marker = PathBuf::from(std::env::var("POPH_HR12_MARKER").expect("marcador"));
    let org: OrgId = std::env::var("POPH_HR12_ORG")
        .expect("org")
        .parse()
        .expect("valid org");
    let conversation: ConversationId = std::env::var("POPH_HR12_CONVERSATION")
        .expect("conversa")
        .parse()
        .expect("valid conversation");
    let integration: IntegrationId = std::env::var("POPH_HR12_INTEGRATION")
        .expect("integration")
        .parse()
        .expect("valid integration");

    let store = Arc::new(
        Store::open_at(&folder.join("harness.db"), &folder.join("rag.db")).expect("abre o banco"),
    );
    let actors = Actors::new(Arc::new(NoProcess), options_actors(8), MetricsMemory::own());
    let flow = Flow::new(store, actors, options_fast());
    let stored = flow
        .receive_message(
            org,
            ReceivedMessage {
                integration_id: integration,
                external_id: "wamid-sigkill".to_owned(),
                conversation,
                text: "message that cannot be lost".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("records the entry");
    assert_eq!(stored.situation, poph_store::Received::New);

    std::fs::write(&marker, "written").expect("writes the marker");
    std::thread::sleep(Duration::from_secs(30));
    panic!("the parent should have killed the child before that");
}

#[test]
fn sigkill_between_write_process_not_loses_message() {
    let mut scenario = Scenario::new("sigkill-entrada");
    let org = scenario.org;
    let conversation = scenario.conversation;
    let integration = scenario.integration;
    let folder = scenario.folder.clone();
    let marker = folder.join("marcador-entrada");
    scenario.store = Arc::new(
        Store::open_at(&folder.join("harness.db"), &folder.join("rag.db")).expect("reabre"),
    );

    let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "child_records_entry_locks",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("POPH_HR12_CHILD", "entrada")
        .env("POPH_HR12_FOLDER", &folder)
        .env("POPH_HR12_MARKER", &marker)
        .env("POPH_HR12_ORG", org.to_string())
        .env("POPH_HR12_CONVERSATION", conversation.to_string())
        .env("POPH_HR12_INTEGRATION", integration.to_string())
        .spawn()
        .expect("inicia o filho");

    wait_marker(&marker);
    kill_child(child);

    scenario.reopen();
    assert_eq!(
        scenario.store.inbox().count_pending(org).expect("conta"),
        1,
        "the pending entry survived the crash"
    );
    let pending = scenario.store.inbox().list_pending(org, 10).expect("lista");
    assert_eq!(pending[0].external_id, "wamid-sigkill");

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let (flow, actors, registration) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    let transport = TransportTest::new();
    let resumed = runtime
        .block_on(async {
            let resumed = flow.retomar(transport.as_ref()).await?;
            assert!(actors.wait_queues_empty(Duration::from_secs(10)).await);
            Ok::<_, poph_agent::AgentError>(resumed)
        })
        .expect("retomada");

    assert_eq!(
        resumed.entry.dispatch, 1,
        "a retomada despachou o item pendente"
    );
    assert_eq!(
        registration.quantity(),
        1,
        "processed once on the resumption"
    );
    assert_eq!(
        scenario.store.inbox().count_pending(org).expect("conta"),
        0,
        "after processing, the queue is empty"
    );
    let messages = scenario
        .store
        .messages()
        .list(org, conversation, poph_store::Page::with_limit(10))
        .expect("lista mensagens");
    assert!(
        messages
            .iter()
            .any(|message| message.text == "message that cannot be lost"),
        "the message written in the same transaction is still there"
    );
}

#[test]
fn child_stays_sending_locks() {
    let Ok(label) = std::env::var("POPH_HR12_CHILD") else {
        return;
    };
    if label != "saida" {
        return;
    }
    let folder = PathBuf::from(std::env::var("POPH_HR12_FOLDER").expect("pasta"));
    let marker = PathBuf::from(std::env::var("POPH_HR12_MARKER").expect("marcador"));
    let org: OrgId = std::env::var("POPH_HR12_ORG")
        .expect("org")
        .parse()
        .expect("org");
    let conversation: ConversationId = std::env::var("POPH_HR12_CONVERSATION")
        .expect("conversa")
        .parse()
        .expect("conversa");
    let turn: TurnId = std::env::var("POPH_HR12_TURN")
        .expect("turno")
        .parse()
        .expect("turno");

    let store =
        Arc::new(Store::open_at(&folder.join("harness.db"), &folder.join("rag.db")).expect("abre"));
    let (_new, item) = store
        .outbox()
        .enqueue(
            org,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"resposta\"}".to_owned(),
            },
        )
        .expect("enfileira");
    store
        .outbox()
        .start_send(org, item.id)
        .expect("entra em sending");
    std::fs::write(&marker, "sending").expect("escreve o marcador");
    std::thread::sleep(Duration::from_secs(30));
    panic!("the parent should have killed the child before that");
}

#[test]
fn sigkill_between_sending_sent_resends_once() {
    let mut scenario = Scenario::new("sigkill-saida");
    let org = scenario.org;
    let conversation = scenario.conversation;
    let turn = TurnId::generate();
    let folder = scenario.folder.clone();
    let marker = folder.join("marcador-saida");
    scenario.store = Arc::new(
        Store::open_at(&folder.join("harness.db"), &folder.join("rag.db")).expect("reabre"),
    );

    let child = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "child_stays_sending_locks",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("POPH_HR12_CHILD", "saida")
        .env("POPH_HR12_FOLDER", &folder)
        .env("POPH_HR12_MARKER", &marker)
        .env("POPH_HR12_ORG", org.to_string())
        .env("POPH_HR12_CONVERSATION", conversation.to_string())
        .env("POPH_HR12_TURN", turn.to_string())
        .spawn()
        .expect("inicia o filho");

    wait_marker(&marker);
    kill_child(child);

    scenario.reopen();
    assert_eq!(
        scenario
            .store
            .outbox()
            .count_by_state(org, OutboxState::Sending)
            .expect("conta"),
        1,
        "the item stayed in sending after the crash"
    );

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let (flow, actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    let transport = TransportTest::new();
    let resumed = runtime
        .block_on(flow.retomar(transport.as_ref()))
        .expect("retomada");

    assert_eq!(resumed.resends, 1, "um item estava em sending");
    assert_eq!(transport.sends(), 1, "resent exactly once");
    assert_eq!(
        flow.metrics().resends_resumption.value(),
        1,
        "the resend metric counts the resumption"
    );
    let pending = scenario
        .store
        .outbox()
        .list_pending(org, 10)
        .expect("lista");
    assert!(pending.is_empty(), "nothing is left in the output queue");
    let items = scenario
        .store
        .outbox()
        .count_by_state(org, OutboxState::Sent)
        .expect("conta");
    assert_eq!(items, 1, "and the item ended as sent");

    let second_one = runtime
        .block_on(flow.retomar(transport.as_ref()))
        .expect("segunda retomada");
    assert_eq!(second_one.resends, 0);
    assert_eq!(transport.sends(), 1, "nada duplicado na segunda subida");
    drop(actors);
}

#[tokio::test]
async fn failure_repeated_goes_for_failed_with_reason_counter() {
    let scenario = Scenario::new("falha-repetida");
    let (flow, _actors, _record) = build_flow(
        &scenario,
        FlowOptions {
            max_attempts: 3,
            ..options_fast()
        },
        options_actors(8),
        Duration::ZERO,
    );
    let transport = TransportTest::with_failure(SendFailure::transient("net::ERR_CONNECTION"));
    let item = enqueue_text(&flow, &scenario, TurnId::generate(), 0);

    for _ in 0..4 {
        flow.send_pending(scenario.org, transport.as_ref())
            .await
            .expect("it sends");
    }

    let stored = scenario
        .store
        .outbox()
        .get(scenario.org, item.id)
        .expect("busca");
    assert_eq!(stored.state, OutboxState::Failed);
    assert_eq!(stored.attempts, 3, "three real attempts before giving up");
    assert_eq!(
        stored.last_error.as_deref(),
        Some("send attempts exhausted"),
        "the reason is readable in the database"
    );
    assert_eq!(transport.sends(), 3, "did not try after exhausting");
    assert_eq!(flow.metrics().outputs_transient.value(), 3);
    assert_eq!(flow.metrics().outputs_exhausted.value(), 1);
}

#[tokio::test]
async fn failure_definitive_not_retries() {
    let scenario = Scenario::new("falha-definitiva");
    let (flow, _actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    let transport = TransportTest::with_failure(SendFailure::definitive("invalid recipient"));
    let item = enqueue_text(&flow, &scenario, TurnId::generate(), 0);

    flow.send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends");
    flow.send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends again");

    let stored = scenario
        .store
        .outbox()
        .get(scenario.org, item.id)
        .expect("busca");
    assert_eq!(stored.state, OutboxState::Failed);
    assert_eq!(stored.last_error.as_deref(), Some("invalid recipient"));
    assert_eq!(stored.attempts, 1, "a definitive error does not repeat");
    assert_eq!(transport.sends(), 1);
    assert_eq!(flow.metrics().outputs_definitive.value(), 1);
}

#[tokio::test]
async fn output_idempotent_by_turn_sequence() {
    let scenario = Scenario::new("saida-idempotente");
    let (flow, _actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    let turn = TurnId::generate();
    let first = enqueue_text(&flow, &scenario, turn, 0);
    let (_new, second_one) = flow
        .enqueue_output(
            scenario.org,
            NewOutboxItem {
                conversation_id: scenario.conversation,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"other\"}".to_owned(),
            },
        )
        .expect("enfileira de novo");
    assert_eq!(
        first.id, second_one.id,
        "the same key does not duplicate the row"
    );
    assert_eq!(
        second_one.content_json, "{\"text\":\"resposta 0\"}",
        "the original content is preserved"
    );
}

#[test]
fn backoff_grows_for_cap() {
    let backoff = Backoff {
        base: Duration::from_millis(100),
        factor: 2,
        cap: Duration::from_secs(1),
    };
    let waits: Vec<u128> = (1..=8)
        .map(|attempt| backoff.wait(attempt).as_millis())
        .collect();
    assert_eq!(waits, vec![100, 200, 400, 800, 1000, 1000, 1000, 1000]);
    assert!(
        waits.windows(2).all(|pair| pair[0] <= pair[1]),
        "nunca diminui"
    );
    assert_eq!(
        backoff.wait(0),
        Duration::from_millis(100),
        "tentativa 0 = base"
    );
}

#[tokio::test]
async fn item_backoff_not_resent_before_hour() {
    let scenario = Scenario::new("backoff-virtual");
    let clock = Arc::new(Mutex::new(Instant::now()));
    let clock_for_flow = Arc::clone(&clock);
    let (flow, _actors, _record) = build_flow(
        &scenario,
        FlowOptions {
            backoff: Backoff {
                base: Duration::from_secs(2),
                factor: 2,
                cap: Duration::from_secs(30),
            },
            ..FlowOptions::default()
        },
        options_actors(8),
        Duration::ZERO,
    );
    flow.with_clock(Arc::new(move || {
        *clock_for_flow.lock().expect("without poison")
    }));

    let transport = TransportTest::with_failure(SendFailure::transient("429"));
    enqueue_text(&flow, &scenario, TurnId::generate(), 0);

    let first = flow
        .send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends");
    assert_eq!(first.failed, 1);
    assert_eq!(transport.sends(), 1);

    let deferred = flow
        .send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends");
    assert_eq!(deferred.deferred, 1, "still inside the backoff");
    assert_eq!(transport.sends(), 1, "did not call the channel again");

    *clock.lock().expect("without poison") += Duration::from_secs(2);
    let second = flow
        .send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends");
    assert_eq!(second.failed, 1);
    assert_eq!(transport.sends(), 2, "repeated after the wait");

    *clock.lock().expect("without poison") += Duration::from_secs(3);
    let still = flow
        .send_pending(scenario.org, transport.as_ref())
        .await
        .expect("it sends");
    assert_eq!(still.deferred, 1, "the wait doubled");
    assert_eq!(transport.sends(), 2);
}

#[tokio::test]
async fn boxes_not_cross_org() {
    let scenario = Scenario::new("isolamento");
    let other = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other org".to_owned(),
            slug: "other-org-hr12".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the other org")
        .id;
    let (flow, _actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);

    let incoming = flow
        .receive_message(
            scenario.org,
            ReceivedMessage {
                integration_id: scenario.integration,
                external_id: "wamid-org-a".to_owned(),
                conversation: scenario.conversation,
                text: "da org A".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("records in org A");
    let output = enqueue_text(&flow, &scenario, TurnId::generate(), 0);

    assert_eq!(
        scenario.store.inbox().count_pending(other).expect("conta"),
        0,
        "org B does not see the entry from org A"
    );
    assert!(
        scenario
            .store
            .inbox()
            .list_pending(other, 10)
            .expect("lista")
            .is_empty()
    );
    assert!(
        scenario.store.inbox().get(other, incoming.item.id).is_err(),
        "getting the item of org A with org B fails"
    );
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(other, 10)
            .expect("lista")
            .is_empty()
    );
    assert!(
        scenario.store.outbox().get(other, output.id).is_err(),
        "getting the output of org A with org B fails"
    );
    assert!(
        scenario
            .store
            .outbox()
            .count_by_state(other, OutboxState::Pending)
            .expect("conta")
            == 0
    );
    assert!(
        scenario
            .store
            .outbox()
            .start_send(other, output.id)
            .is_err(),
        "the output state of another org cannot be touched"
    );
    assert_eq!(
        scenario
            .store
            .outbox()
            .get(scenario.org, output.id)
            .expect("na org certa, existe")
            .state,
        OutboxState::Pending,
        "the attempt from the wrong org changed nothing"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queue_full_postpones_not_loses_event() {
    let scenario = Scenario::new("fila-cheia");
    let (flow, actors, registration) = build_flow(
        &scenario,
        options_fast(),
        options_actors(1),
        Duration::from_millis(120),
    );

    let mut items = HashMap::new();
    for index in 0..3 {
        let incoming = flow
            .receive_message(
                scenario.org,
                ReceivedMessage {
                    integration_id: scenario.integration,
                    external_id: format!("wamid-fila-{index}"),
                    conversation: scenario.conversation,
                    text: format!("mensagem {index}"),
                    attachments_json: "[]".to_owned(),
                },
            )
            .expect("records");
        items.insert(index, incoming.item.id);
    }

    let first = flow.dispatch(scenario.org).expect("despacha");
    assert_eq!(
        first.dispatch + first.deferred,
        3,
        "todos os eventos foram vistos no despacho"
    );
    assert!(first.dispatch >= 1, "at least one was dispatched");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("conta"),
        3,
        "nothing was marked as processed in the dispatch"
    );

    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        flow.dispatch(scenario.org).expect("despacha");
        if registration.quantity() == 3 {
            break;
        }
    }
    assert!(actors.wait_queues_empty(Duration::from_secs(10)).await);
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert_eq!(
        registration.quantity(),
        3,
        "all three messages were processed"
    );
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("conta"),
        0
    );
    if first.deferred > 0 {
        assert!(
            flow.metrics().entries_deferred.value() >= 1,
            "a deferred event counts in the metric"
        );
    }
    let _ = items;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn list_read_before_completion_not_repeats_item_processed() {
    let scenario = Scenario::new("lista-antiga");
    let (flow, actors, registration) =
        build_flow(&scenario, options_fast(), options_actors(4), Duration::ZERO);
    flow.receive_message(
        scenario.org,
        ReceivedMessage {
            integration_id: scenario.integration,
            external_id: "wamid-lista-antiga".to_owned(),
            conversation: scenario.conversation,
            text: "single message".to_owned(),
            attachments_json: "[]".to_owned(),
        },
    )
    .expect("records");

    let previous = scenario
        .store
        .inbox()
        .list_pending(scenario.org, 10)
        .expect("lista");
    assert_eq!(previous.len(), 1, "a lista antiga traz o item");

    let first = flow.dispatch(scenario.org).expect("despacha");
    assert_eq!(first.dispatch, 1);
    assert!(actors.wait_queues_empty(Duration::from_secs(10)).await);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(registration.quantity(), 1, "the turn ran once");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("conta"),
        0,
        "the item is already processed in the database"
    );

    let report = flow
        .dispatch_items(scenario.org, previous)
        .expect("despacha a lista antiga");
    assert_eq!(
        report.dispatch, 0,
        "an already processed item cannot be dispatched again"
    );
    assert!(actors.wait_queues_empty(Duration::from_secs(10)).await);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        registration.quantity(),
        1,
        "the turn cannot run twice for the same item"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_dispatches_concurrent_not_duplicate_event() {
    let scenario = Scenario::new("concorrencia-entrada");
    let (flow, actors, registration) = build_flow(
        &scenario,
        options_fast(),
        options_actors(64),
        Duration::ZERO,
    );
    for index in 0..6 {
        flow.receive_message(
            scenario.org,
            ReceivedMessage {
                integration_id: scenario.integration,
                external_id: format!("wamid-concorrente-{index}"),
                conversation: scenario.conversation,
                text: format!("concorrente {index}"),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("records");
    }

    let handle = tokio::runtime::Handle::current();
    let results: Vec<poph_agent::entry_output::DispatchReport> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for _ in 0..2 {
            let flow = flow.clone();
            let org = scenario.org;
            let handle = handle.clone();
            handles.push(scope.spawn(move || {
                let _context = handle.enter();
                flow.dispatch(org).expect("despacha")
            }));
        }
        handles
            .into_iter()
            .map(|handle| handle.join().expect("thread do despacho"))
            .collect()
    });

    let dispatch: u32 = results.iter().map(|report| report.dispatch).sum();
    assert_eq!(dispatch, 6, "each item was reserved exactly once");
    assert!(actors.wait_queues_empty(Duration::from_secs(10)).await);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(registration.quantity(), 6, "six processings, not one more");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_sends_concurrent_not_duplicate_output() {
    let scenario = Scenario::new("concorrencia-saida");
    let (flow, _actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);
    for _ in 0..4 {
        enqueue_text(&flow, &scenario, TurnId::generate(), 0);
    }
    let transport = TransportTest::with_wait(Duration::from_millis(40));

    let (first, second) = tokio::join!(
        flow.send_pending(scenario.org, transport.as_ref()),
        flow.send_pending(scenario.org, transport.as_ref()),
    );
    let first = first.expect("it sends");
    let second = second.expect("it sends");

    assert_eq!(
        transport.sends(),
        4,
        "each item went to the channel only once"
    );
    assert_eq!(
        first.sent + second.sent,
        4,
        "as duas passagens somam os quatro envios"
    );
    assert_eq!(
        flow.statistics(scenario.org)
            .expect("statistics")
            .output_pending,
        0
    );
}

fn wait_marker(marker: &Path) {
    let beginning = Instant::now();
    while beginning.elapsed() < Duration::from_secs(30) {
        if marker.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the child did not write the marker within {} s", 30);
}

fn kill_child(mut child: std::process::Child) {
    child.kill().expect("SIGKILL no filho");
    let output = child.wait().expect("waits for the child");
    assert!(
        !output.success(),
        "the child should have died by signal, not exited successfully"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement, not a check"]
async fn measure_ingestion() {
    const THREADS: usize = 8;
    const BY_THREAD: usize = 1500;

    let scenario = Scenario::new("medir-ingestao");
    let (flow, _actors, _record) =
        build_flow(&scenario, options_fast(), options_actors(8), Duration::ZERO);

    let beginning = Instant::now();
    let mut latencies: Vec<u64> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for thread in 0..THREADS {
            let flow = flow.clone();
            let org = scenario.org;
            let integration = scenario.integration;
            let conversation = scenario.conversation;
            handles.push(scope.spawn(move || {
                let mut micros = Vec::with_capacity(BY_THREAD);
                for index in 0..BY_THREAD {
                    let id = format!("wamid-medir-{thread}-{index}");
                    let comeco = Instant::now();
                    flow.receive_message(
                        org,
                        ReceivedMessage {
                            integration_id: integration,
                            external_id: id,
                            conversation,
                            text: "measurement message".to_owned(),
                            attachments_json: "[]".to_owned(),
                        },
                    )
                    .expect("ingere");
                    micros.push(u64::try_from(comeco.elapsed().as_micros()).unwrap_or(u64::MAX));
                }
                micros
            }));
        }
        let mut all = Vec::with_capacity(THREADS * BY_THREAD);
        for handle in handles {
            all.extend(handle.join().expect("measurement thread"));
        }
        all
    });
    let total = beginning.elapsed();
    latencies.sort_unstable();
    let p = |fracao: f64| {
        latencies[((latencies.len() as f64 * fracao) as usize).min(latencies.len() - 1)]
    };
    let quantity = latencies.len();
    println!(
        "atomic ingestion: {quantity} messages in {:.2} s = {:.0} msg/s; ACK p50 {} µs, p95 {} µs, p99 {} µs",
        total.as_secs_f64(),
        quantity as f64 / total.as_secs_f64(),
        p(0.50),
        p(0.95),
        p(0.99)
    );
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("conta"),
        (THREADS * BY_THREAD) as u64,
        "all messages stayed in the queue, none duplicated or lost"
    );
}

#[test]
fn dropping_flow_releases_engine_through_weak_processor_link() {
    let scenario = Scenario::new("weak-flow");
    let hot = ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
    let provider = Arc::new(FakeProvider::with_scripts(Vec::new()));
    let engine = Arc::new(TurnEngine::new(
        Arc::clone(&scenario.store),
        hot,
        limiter,
        provider,
        TurnOptions::default(),
        MetricsTurn::own(),
    ));
    let engine_weak = Arc::downgrade(&engine);
    let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
    let actors = Actors::new(
        processor.clone(),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    let flow = Flow::new(Arc::clone(&scenario.store), actors, FlowOptions::default());
    processor.attach_io(flow.clone());
    let flow_weak = flow.downgrade();
    drop(engine);
    drop(processor);
    drop(flow);
    assert!(flow_weak.upgrade().is_none(), "flow must not be retained");
    assert!(
        engine_weak.upgrade().is_none(),
        "engine must not be retained by a processor cycle"
    );
}

struct DrainProcessor {
    entered: Arc<tokio::sync::Notify>,
    entered_flag: Arc<AtomicBool>,
    release: Arc<tokio::sync::Notify>,
    release_flag: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
    calls: Arc<AtomicUsize>,
}

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Processor for DrainProcessor {
    fn process(&self, _task: Task) -> BoxFuture {
        let entered = Arc::clone(&self.entered);
        let entered_flag = Arc::clone(&self.entered_flag);
        let release = Arc::clone(&self.release);
        let release_flag = Arc::clone(&self.release_flag);
        let dropped = Arc::clone(&self.dropped);
        let calls = Arc::clone(&self.calls);
        Box::pin(async move {
            calls.fetch_add(1, Ordering::SeqCst);
            let _guard = DropFlag(dropped);
            entered_flag.store(true, Ordering::Release);
            entered.notify_waiters();
            loop {
                let notified = release.notified();
                if release_flag.load(Ordering::Acquire) {
                    break;
                }
                notified.await;
            }
            Ok(())
        })
    }
}

fn drain_processor() -> (Arc<DrainProcessor>, Actors) {
    let processor = Arc::new(DrainProcessor {
        entered: Arc::new(tokio::sync::Notify::new()),
        entered_flag: Arc::new(AtomicBool::new(false)),
        release: Arc::new(tokio::sync::Notify::new()),
        release_flag: Arc::new(AtomicBool::new(false)),
        dropped: Arc::new(AtomicBool::new(false)),
        calls: Arc::new(AtomicUsize::new(0)),
    });
    let actors = Actors::new(
        processor.clone(),
        ActorOptions::default(),
        MetricsMemory::own(),
    );
    (processor, actors)
}

fn task() -> Task {
    Task::new(
        OrgId::generate(),
        ConversationId::generate(),
        MessageId::generate(),
    )
}

#[tokio::test]
async fn shutdown_waits_for_the_running_task_to_finish() {
    let (processor, actors) = drain_processor();
    actors.send(task()).expect("sends task");
    loop {
        let notified = processor.entered.notified();
        if processor.entered_flag.load(Ordering::Acquire) {
            break;
        }
        notified.await;
    }
    let shutdown = tokio::spawn({
        let actors = actors.clone();
        async move { actors.shutdown(Duration::from_secs(5)).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        !shutdown.is_finished(),
        "shutdown must wait while the task is still running"
    );
    processor.release_flag.store(true, Ordering::Release);
    processor.release.notify_waiters();
    assert!(shutdown.await.expect("shutdown task"), "graceful drain");
    assert_eq!(processor.calls.load(Ordering::SeqCst), 1);
    assert!(
        processor.dropped.load(Ordering::SeqCst),
        "the task future finished before shutdown returned"
    );
    assert_eq!(actors.actors_live(), 0);
}

#[tokio::test]
async fn shutdown_timeout_aborts_and_joins_stuck_workers() {
    let (processor, actors) = drain_processor();
    actors.send(task()).expect("sends task");
    loop {
        let notified = processor.entered.notified();
        if processor.entered_flag.load(Ordering::Acquire) {
            break;
        }
        notified.await;
    }
    let started = Instant::now();
    let graceful = actors.shutdown(Duration::from_millis(60)).await;
    assert!(!graceful, "a stuck task must report a timed-out drain");
    assert!(
        processor.dropped.load(Ordering::SeqCst),
        "the stuck worker must be aborted and joined before shutdown returns"
    );
    assert_eq!(actors.actors_live(), 0);
    assert!(started.elapsed() >= Duration::from_millis(50));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "shutdown must not detach the stuck worker"
    );
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(
        processor.calls.load(Ordering::SeqCst),
        1,
        "no further task runs after shutdown returned"
    );
}
