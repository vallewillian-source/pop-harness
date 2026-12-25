use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions, ReceivedMessage};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, Usage};
use poph_server::ServerState;
use poph_server::turn_input::{defer_inbound_quiet, dispatch_once};
use poph_store::{Direction, NewAgent, NewConversation, NewOrg, Role, Store, TurnState};
use poph_types::{
    AgentId, ConversationId, DomainError, HarnessConfig, IntegrationId, MessageId, OrgId,
};

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    clock: Arc<AtomicI64>,
    integration: IntegrationId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-quiet-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(1_795_130_160_000));
        let store = Self::open(&folder, Arc::clone(&clock));
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {label}"),
                    slug: format!("agent-{label}"),
                    model: "fake-model".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent");
        store
            .instructions()
            .save(
                org,
                agent.id,
                0,
                "{}",
                "# Agent\n\nYou are the attendant.",
                true,
            )
            .expect("writes the instructions");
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
            .expect("creates the conversation")
            .id;
        Self {
            folder,
            store,
            org,
            conversation,
            clock,
            integration: IntegrationId::generate(),
        }
    }

    fn open(folder: &Path, clock: Arc<AtomicI64>) -> Arc<Store> {
        Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the store")
                .with_clock(Arc::new(move || clock.load(Ordering::SeqCst))),
        )
    }

    fn reopen(&mut self) {
        self.store = Self::open(&self.folder, Arc::clone(&self.clock));
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn engine(&self, scripts: Vec<Script>) -> (TurnEngine, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(scripts));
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
            MetricsTurn::own(),
        );
        (engine, fake)
    }

    fn flow(&self, engine: Arc<TurnEngine>) -> Flow {
        let processor = Arc::new(TurnProcessor::new(engine));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::with_metrics(
            Arc::clone(&self.store),
            actors,
            FlowOptions::default(),
            MetricsFlow::own(),
        );
        processor.attach_io(flow.clone());
        flow
    }

    fn state(&self, flow: Flow, quiet_ms: u64) -> ServerState {
        ServerState::new(Arc::clone(&self.store), HarnessConfig::default())
            .expect("creates the server state")
            .with_turn(flow, Duration::from_millis(100))
            .with_inbound_quiet(Duration::from_millis(quiet_ms))
    }

    fn receive(&self, flow: &Flow, external_id: &str, text: &str) -> MessageId {
        let stored = flow
            .receive_message(
                self.org,
                ReceivedMessage {
                    integration_id: self.integration,
                    external_id: external_id.to_owned(),
                    conversation: self.conversation,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                },
            )
            .expect("records the incoming message");
        assert_eq!(stored.situation, poph_store::Received::New);
        stored.message.id
    }

    fn turns(&self) -> Vec<poph_store::Turn> {
        self.store
            .turns()
            .list(
                self.org,
                self.conversation,
                poph_store::Page::with_limit(200),
            )
            .expect("lists the turns")
    }

    fn messages(&self) -> Vec<poph_store::Message> {
        self.store
            .messages()
            .list(
                self.org,
                self.conversation,
                poph_store::Page::with_limit(200),
            )
            .expect("lists the messages")
    }

    fn outbox(&self) -> Vec<poph_store::OutboxItem> {
        self.store
            .outbox()
            .list_pending(self.org, 100)
            .expect("lists the output queue")
    }

    fn pending_inbox(&self) -> u64 {
        self.store
            .inbox()
            .count_pending(self.org)
            .expect("counts the pending inbox entries")
    }

    fn due_inbox(&self) -> usize {
        self.store
            .inbox()
            .list_pending(self.org, 100)
            .expect("lists the due inbox entries")
            .len()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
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

async fn wait_until<F: Fn() -> bool>(what: &str, condition: F) {
    for _ in 0..500 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{what} did not happen in time");
}

async fn wait_queue_empty(scenario: &Scenario) {
    wait_until("the inbox did not empty", || {
        scenario.pending_inbox() == 0
            && scenario
                .turns()
                .iter()
                .all(|turn| turn.state != TurnState::Running)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn burst_within_quiet_groups_into_one_turn() {
    let scenario = Scenario::new("burst");
    let (engine, fake) = scenario.engine(vec![response("one reply for both")]);
    let flow = scenario.flow(Arc::new(engine));
    let state = scenario.state(flow.clone(), 2000);

    let first = scenario.receive(&flow, "ext-burst-1", "Hello");
    scenario.advance(300);
    let second = scenario.receive(&flow, "ext-burst-2", "I wanted a quote");

    dispatch_once(&state);
    assert_eq!(
        scenario.pending_inbox(),
        2,
        "both entries stay in the inbox"
    );
    assert_eq!(
        scenario.due_inbox(),
        0,
        "both entries are deferred by the quiet window"
    );
    assert!(
        scenario.turns().is_empty(),
        "no turn starts during the burst"
    );
    let open_ids: Vec<poph_types::InboxId> = scenario
        .store
        .inbox()
        .list_opens(scenario.org, 10)
        .expect("lists the open entries")
        .iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(
        scenario
            .store
            .inbox()
            .attempts(scenario.org, &open_ids)
            .expect("reads the attempt counts"),
        vec![0, 0],
        "a quiet postponement does not consume a delivery attempt"
    );

    scenario.advance(2000);
    dispatch_once(&state);
    wait_queue_empty(&scenario).await;

    let turns = scenario.turns();
    let completed: Vec<&poph_store::Turn> = turns
        .iter()
        .filter(|turn| turn.state == TurnState::Completed)
        .collect();
    assert_eq!(completed.len(), 1, "one completed turn for the burst");
    wait_until(
        "the grouped entry was not marked as already answered",
        || {
            scenario
                .turns()
                .iter()
                .filter(|turn| turn.state == TurnState::Skipped)
                .count()
                == 1
        },
    )
    .await;
    let turns = scenario.turns();
    assert_eq!(
        turns
            .iter()
            .filter(|turn| turn.state == TurnState::Skipped)
            .count(),
        1,
        "the grouped entry ends as already answered"
    );
    assert_eq!(fake.received().len(), 1, "one call to the model");
    let outbox = scenario.outbox();
    assert_eq!(outbox.len(), 1, "one reply for both messages");
    assert!(outbox[0].content_json.contains("one reply for both"));
    let grouped: Vec<MessageId> = scenario
        .messages()
        .iter()
        .filter(|message| message.direction == Direction::Inbound && message.role == Role::User)
        .map(|message| message.id)
        .collect();
    assert_eq!(grouped, vec![first, second]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn entries_beyond_quiet_make_two_turns() {
    let scenario = Scenario::new("spaced");
    let (engine, fake) = scenario.engine(vec![response("first reply"), response("second reply")]);
    let flow = scenario.flow(Arc::new(engine));
    let state = scenario.state(flow.clone(), 2000);

    scenario.receive(&flow, "ext-spaced-1", "Hello");
    scenario.advance(2000);
    dispatch_once(&state);
    wait_until("the first turn did not complete", || {
        scenario.turns().len() == 1 && scenario.turns()[0].state == TurnState::Completed
    })
    .await;

    scenario.advance(1000);
    scenario.receive(&flow, "ext-spaced-2", "And the price?");
    scenario.advance(2000);
    dispatch_once(&state);
    wait_queue_empty(&scenario).await;

    assert_eq!(
        scenario.turns().len(),
        2,
        "one turn per message outside the window"
    );
    assert_eq!(scenario.outbox().len(), 2, "one reply per turn");
    assert_eq!(fake.received().len(), 2, "one call to the model per turn");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_zero_keeps_the_current_path() {
    let scenario = Scenario::new("off");
    let (engine, fake) = scenario.engine(vec![response("first reply"), response("second reply")]);
    let flow = scenario.flow(Arc::new(engine));
    let state = scenario.state(flow.clone(), 0);

    assert_eq!(
        defer_inbound_quiet(&scenario.store, scenario.org, Duration::ZERO).expect("defers nothing"),
        0
    );

    scenario.receive(&flow, "ext-off-1", "Hello");
    dispatch_once(&state);
    wait_until("the first turn did not complete", || {
        scenario.turns().len() == 1 && scenario.turns()[0].state == TurnState::Completed
    })
    .await;

    scenario.advance(300);
    scenario.receive(&flow, "ext-off-2", "I wanted a quote");
    dispatch_once(&state);
    wait_queue_empty(&scenario).await;

    assert_eq!(
        scenario.turns().len(),
        2,
        "with quiet off, a message that arrives after the first turn is its own turn"
    );
    assert_eq!(fake.received().len(), 2);
}

#[test]
fn inbound_quiet_out_of_range_is_a_config_error() {
    let mut config = HarnessConfig::default();
    assert_eq!(
        config.turn.inbound_quiet_ms, 0,
        "the default keeps the quiet window off"
    );
    config.turn.inbound_quiet_ms = 10_000;
    assert_eq!(config.validate(), Ok(()));
    config.turn.inbound_quiet_ms = 10_001;
    match config.validate() {
        Err(DomainError::Validation { field, reason }) => {
            assert_eq!(field, "turn.inbound_quiet_ms");
            assert!(reason.contains("10000"), "{reason}");
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deferred_entry_survives_restart() {
    let mut scenario = Scenario::new("restart");
    {
        let (engine, _fake) = scenario.engine(vec![response("unused before restart")]);
        let flow = scenario.flow(Arc::new(engine));
        let state = scenario.state(flow.clone(), 2000);
        scenario.receive(&flow, "ext-restart-1", "Hello");
        scenario.advance(300);
        scenario.receive(&flow, "ext-restart-2", "I wanted a quote");
        dispatch_once(&state);
        assert_eq!(
            scenario.due_inbox(),
            0,
            "the burst is deferred before the restart"
        );
        assert_eq!(scenario.pending_inbox(), 2);
    }

    scenario.reopen();
    assert_eq!(
        scenario.pending_inbox(),
        2,
        "the deferred entries survive the restart"
    );
    assert_eq!(scenario.due_inbox(), 0, "the deferral survives the restart");

    let (engine, fake) = scenario.engine(vec![response("one reply after restart")]);
    let flow = scenario.flow(Arc::new(engine));
    let state = scenario.state(flow.clone(), 2000);
    scenario.advance(2000);
    dispatch_once(&state);
    wait_queue_empty(&scenario).await;

    assert_eq!(
        scenario
            .turns()
            .iter()
            .filter(|turn| turn.state == TurnState::Completed)
            .count(),
        1,
        "the burst becomes one completed turn after the restart"
    );
    assert_eq!(scenario.outbox().len(), 1);
    assert_eq!(fake.received().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transferred_conversation_is_not_deferred() {
    let scenario = Scenario::new("transferred");
    let (engine, fake) = scenario.engine(vec![response("not used")]);
    let flow = scenario.flow(Arc::new(engine));
    scenario.receive(&flow, "ext-transferred-1", "Hello");
    scenario
        .store
        .conversations()
        .transfer(
            scenario.org,
            scenario.conversation,
            None,
            None,
            "{}".to_owned(),
        )
        .expect("transfers the conversation");

    let deferred = defer_inbound_quiet(&scenario.store, scenario.org, Duration::from_millis(2000))
        .expect("scans the quiet window");
    assert_eq!(
        deferred, 0,
        "a transferred conversation keeps the current behavior"
    );
    assert_eq!(scenario.due_inbox(), 1, "the entry stays due for dispatch");
    assert_eq!(fake.received().len(), 0);
}
