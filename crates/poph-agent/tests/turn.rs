use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions, OutputTransport, ReceivedMessage, SendFuture};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsFlow, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    NoopObserver, ToolRegistry, TurnEngine, TurnEvent, TurnInput, TurnObserver, TurnOptions,
    TurnProcessor,
};
use poph_core::llm::{
    Cancellation, FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, Script, ToolCall,
    Usage,
};
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, OutboxItem, OutboxState, Page, Role,
    Store, TurnState,
};
use poph_types::{AgentId, ConversationId, IntegrationId, MessageId, OrgId, ToolConfig};

#[derive(Default)]
struct Collector {
    events: Vec<TurnEvent>,
}

impl Collector {
    fn text(&self) -> String {
        let mut text = String::new();
        for event in &self.events {
            if let TurnEvent::Text(piece) = event {
                text.push_str(piece);
            }
        }
        text
    }
}

impl TurnObserver for Collector {
    fn event(&mut self, event: TurnEvent) {
        self.events.push(event);
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    agent: AgentId,
    clock: Arc<AtomicI64>,
    integration: IntegrationId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr13-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("cria a pasta do teste");
        let clock = Arc::new(AtomicI64::new(1_795_130_160_000));
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("abre o banco")
            .with_clock({
                let clock = Arc::clone(&clock);
                Arc::new(move || clock.load(Ordering::SeqCst))
            });
        let store = Arc::new(store);
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("cria a org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}"),
                    model: "gemini-3.8-flash-tiered".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente");
        store
            .instructions()
            .save(
                org,
                agent.id,
                0,
                "{}",
                "# Bia\n\nYou are the FixProLar attendant.",
                true,
            )
            .expect("writes the instructions");
        let conversation = Self::open_conversation(&store, org, agent.id, "cli");
        Self {
            folder,
            store,
            org,
            conversation,
            agent: agent.id,
            clock,
            integration: IntegrationId::generate(),
        }
    }

    fn open_conversation(
        store: &Store,
        org: OrgId,
        agent: AgentId,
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
            .expect("abre a conversa")
            .id
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn say(&self, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: self.conversation,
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
            .expect("stores the customer message")
            .id
    }

    fn engine(&self, scripts: Vec<Script>) -> (TurnEngine, Arc<FakeProvider>) {
        self.engine_with(scripts, TurnOptions::default())
    }

    fn engine_with(
        &self,
        scripts: Vec<Script>,
        options: TurnOptions,
    ) -> (TurnEngine, Arc<FakeProvider>) {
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
            options,
            MetricsTurn::own(),
        );
        (engine, fake)
    }

    fn flow(&self, engine: Arc<TurnEngine>) -> Flow {
        self.flow_with(engine, FlowOptions::default())
    }

    fn flow_with(&self, engine: Arc<TurnEngine>, options: FlowOptions) -> Flow {
        let processor = Arc::new(TurnProcessor::new(engine));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::with_metrics(Arc::clone(&self.store), actors, options, MetricsFlow::own());
        processor.attach_io(flow.clone());
        flow
    }

    fn messages(&self) -> Vec<poph_store::Message> {
        self.store
            .messages()
            .list(self.org, self.conversation, Page::with_limit(200))
            .expect("lista as mensagens")
    }

    fn turns(&self) -> Vec<poph_store::Turn> {
        self.store
            .turns()
            .list(self.org, self.conversation, Page::with_limit(200))
            .expect("lista os turnos")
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

#[tokio::test]
async fn five_messages_record_stream_messages_turn() {
    let scenario = Scenario::new("cinco");
    let scripts: Vec<Script> = (1..=5)
        .map(|n| response(&format!("resposta {n}")))
        .collect();
    let (engine, fake) = scenario.engine(scripts);

    let mut texts = Vec::new();
    for n in 1..=5 {
        let trigger = scenario.say(&format!("pergunta {n}"));
        let mut collector = Collector::default();
        let summary = engine
            .run(
                TurnInput::new(scenario.org, scenario.conversation, trigger),
                &mut collector,
            )
            .await
            .expect("turn runs");
        assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
        assert_eq!(summary.text, format!("resposta {n}"));
        assert_eq!(
            collector.text(),
            summary.text,
            "the stream is the final answer"
        );
        assert!(
            collector
                .events
                .iter()
                .any(|event| matches!(event, TurnEvent::Started { .. })),
            "the turn announces the beginning"
        );
        texts.push(summary);
    }

    assert_eq!(fake.received().len(), 5, "one call to the model per turn");

    let messages = scenario.messages();
    assert_eq!(messages.len(), 10);
    for (index, message) in messages.iter().enumerate() {
        if index % 2 == 0 {
            assert_eq!(message.role, Role::User);
            assert_eq!(message.direction, Direction::Inbound);
        } else {
            assert_eq!(message.role, Role::Assistant);
            assert_eq!(message.direction, Direction::Outbound);
        }
    }

    let turns = scenario.turns();
    assert_eq!(turns.len(), 5);
    for turn in &turns {
        assert_eq!(turn.state, TurnState::Completed);
        assert_eq!(turn.input_tokens, 120);
        assert_eq!(turn.output_tokens, 30);
        let times: serde_json::Value =
            serde_json::from_str(&turn.times_json).expect("tempos em JSON");
        for key in [
            "queue_ms",
            "assembly_ms",
            "first_text_ms",
            "total_ms",
            "tool_rounds",
        ] {
            assert!(times.get(key).is_some(), "falta `{key}`: {times}");
        }
        assert_eq!(times["model"], "gemini-3.8-flash-tiered");
        assert_eq!(times["end_reason"], "completed");
    }

    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 5);
    assert_eq!(
        output[0].content_json,
        serde_json::json!({"text": "resposta 1"}).to_string()
    );
}

#[tokio::test]
async fn prefix_identical_three_turns() {
    let scenario = Scenario::new("prefixo");
    let (engine, fake) = scenario.engine(vec![response("um"), response("dois"), response("three")]);

    for n in 1..=3 {
        let trigger = scenario.say(&format!("mensagem {n}"));
        scenario.advance(60_000);
        engine
            .run(
                TurnInput::new(scenario.org, scenario.conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("turn runs");
    }

    let requests = fake.received();
    assert_eq!(requests.len(), 3);
    let prefix = |request: &poph_core::llm::Request| match &request.messages[0] {
        poph_core::llm::Message::System(text) => text.clone(),
        other => panic!("the first message should be the prefix: {other:?}"),
    };
    let first = prefix(&requests[0]);
    assert!(first.contains("FixProLar"), "{first}");
    for request in &requests[1..] {
        assert_eq!(prefix(request), first, "prefix changed between turns");
    }

    let volatile = |request: &poph_core::llm::Request| match &request.messages[1] {
        poph_core::llm::Message::System(text) => text.clone(),
        other => panic!("the second message should be the volatile block: {other:?}"),
    };
    assert!(volatile(&requests[0]).contains("time:"));
    assert_ne!(volatile(&requests[0]), volatile(&requests[1]));
}

#[tokio::test]
async fn two_orgs_not_mix() {
    let alpha = Scenario::new("org-alfa");
    let beta = Scenario::new("org-beta");
    let (engine_alpha, fake_alpha) = alpha.engine(vec![response("sou a alfa")]);
    let (engine_beta, fake_beta) = beta.engine(vec![response("sou a beta")]);

    let trigger_alpha = alpha.say("who are you?");
    let trigger_beta = beta.say("and you?");
    let (mut obs_alpha, mut obs_beta) = (NoopObserver, NoopObserver);
    let (summary_alpha, summary_beta) = tokio::join!(
        engine_alpha.run(
            TurnInput::new(alpha.org, alpha.conversation, trigger_alpha),
            &mut obs_alpha
        ),
        engine_beta.run(
            TurnInput::new(beta.org, beta.conversation, trigger_beta),
            &mut obs_beta
        ),
    );
    let summary_alpha = summary_alpha.expect("turno da alfa");
    let summary_beta = summary_beta.expect("turno da beta");

    assert_eq!(summary_alpha.text, "sou a alfa");
    assert_eq!(summary_beta.text, "sou a beta");

    for request in fake_alpha.received() {
        assert_eq!(request.org, alpha.org);
    }
    for request in fake_beta.received() {
        assert_eq!(request.org, beta.org);
    }

    assert_eq!(alpha.turns().len(), 1);
    assert_eq!(beta.turns().len(), 1);
    let messages_beta = beta.messages();
    assert_eq!(messages_beta.len(), 2);
    assert_eq!(messages_beta[1].text, "sou a beta");
    assert_eq!(messages_beta[1].conversation_id, beta.conversation);
}

struct NoteWriter {
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    text: &'static str,
    written: Arc<Mutex<Option<MessageId>>>,
    clock: Arc<AtomicI64>,
    shift: i64,
}

impl poph_agent::turn::InternalTool for NoteWriter {
    fn name(&self) -> &'static str {
        "anotar"
    }

    fn description(&self) -> &'static str {
        "records a message in the conversation"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(
        &self,
        _context: poph_agent::turn::ToolContext,
        _arguments: serde_json::Value,
    ) -> poph_agent::turn::ToolFuture {
        self.clock.fetch_add(self.shift, Ordering::SeqCst);
        let message = self
            .store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: self.conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: self.text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
            )
            .expect("records the message that arrives during the turn");
        *self
            .written
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(message.id);
        Box::pin(async { Ok("recorded".to_owned()) })
    }
}

struct NoteRegistry(Arc<NoteWriter>);

impl ToolRegistry for NoteRegistry {
    fn tool(&self, name: &str) -> Option<Arc<dyn poph_agent::turn::InternalTool>> {
        (name == "anotar").then(|| Arc::clone(&self.0) as Arc<dyn poph_agent::turn::InternalTool>)
    }
}

#[tokio::test]
async fn grouping_answers_two_messages_stored_before_the_turn() {
    let scenario = Scenario::new("agrupa");
    let (engine, fake) = scenario.engine(vec![response("juntas")]);

    let first = scenario.say("oi");
    let second = scenario.say("I wanted a quote");

    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(
        summary.messages,
        vec![first, second],
        "both messages stored before the turn enter the same reply"
    );
    assert_eq!(fake.received().len(), 1, "one turn, one call to the model");
    assert_eq!(scenario.turns().len(), 1, "one turn");
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 1, "one reply answers both messages");
}

fn note_tool_engine(
    scenario: &Scenario,
    text: &'static str,
    shift: i64,
    written: Arc<Mutex<Option<MessageId>>>,
    replies: Vec<Script>,
) -> (TurnEngine, Arc<FakeProvider>) {
    let instructions = scenario
        .store
        .instructions()
        .get(scenario.org, scenario.agent)
        .expect("reads the instructions");
    let structured = poph_types::StructuredInstructions {
        tools: vec![ToolConfig {
            name: "anotar".to_owned(),
            enabled: true,
            when_to_use: String::new(),
        }],
        ..poph_types::StructuredInstructions::default()
    };
    scenario
        .store
        .instructions()
        .save(
            scenario.org,
            scenario.agent,
            instructions.version,
            &structured.to_json(),
            &instructions.markdown,
            false,
        )
        .expect("writes the tool");

    let writer = Arc::new(NoteWriter {
        store: Arc::clone(&scenario.store),
        org: scenario.org,
        conversation: scenario.conversation,
        text,
        written,
        clock: Arc::clone(&scenario.clock),
        shift,
    });
    let mut scripts = vec![Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "c1".to_owned(),
            name: "anotar".to_owned(),
            arguments: serde_json::json!({}),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ])];
    scripts.extend(replies);
    let (engine, fake) = scenario.engine(scripts);
    (engine.with_tools(Arc::new(NoteRegistry(writer))), fake)
}

#[tokio::test]
async fn message_stored_while_the_turn_runs_is_answered_by_the_next_turn() {
    let scenario = Scenario::new("durante");
    let written: Arc<Mutex<Option<MessageId>>> = Arc::default();
    let (engine, fake) = note_tool_engine(
        &scenario,
        "and the deadline?",
        1_000,
        Arc::clone(&written),
        vec![response("primeira"), response("segunda")],
    );

    let first = scenario.say("oi");
    scenario.advance(1_000);
    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");
    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(
        summary.messages,
        vec![first],
        "the turn answers only what had arrived when it opened"
    );

    let late: MessageId = written
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .expect("the message arrived while the turn was running");

    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, late),
            &mut NoopObserver,
        )
        .await
        .expect("the next turn runs");
    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(
        summary.messages,
        vec![late],
        "the next turn answers the message that arrived while the first one was running"
    );
    assert_eq!(
        fake.received().len(),
        3,
        "two calls in the first turn (one tool round) and one in the second"
    );
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 2, "nothing is left unanswered");
}

#[tokio::test]
async fn message_stored_before_the_turn_recorded_its_group_is_answered_by_the_next_turn() {
    let scenario = Scenario::new("before-the-record");
    let written: Arc<Mutex<Option<MessageId>>> = Arc::default();
    let (engine, fake) = note_tool_engine(
        &scenario,
        "and the deadline?",
        -1,
        Arc::clone(&written),
        vec![response("primeira"), response("segunda")],
    );

    let first = scenario.say("oi");
    scenario.advance(5_000);
    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");
    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.messages, vec![first]);

    let late: MessageId = written
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .expect("the message was stored while the turn ran");
    let turn = scenario.turns().remove(0);
    let stored = scenario.messages();
    let arrived = stored
        .iter()
        .find(|message| message.id == late)
        .expect("the late message is stored");
    assert!(
        arrived.created_at < turn.started_at,
        "the clock says the message arrived before the turn started"
    );

    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, late),
            &mut NoopObserver,
        )
        .await
        .expect("the next turn runs");
    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(
        summary.messages,
        vec![late],
        "the turn that did not answer the message does not hide it"
    );
    assert_eq!(fake.received().len(), 3);
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 2, "nothing is left unanswered");
}

#[tokio::test]
async fn group_message_sharing_the_turn_millisecond_is_not_answered_again() {
    let scenario = Scenario::new("same-millisecond");
    let (engine, fake) = scenario.engine(vec![response("juntas")]);

    let first = scenario.say("oi");
    let second = scenario.say("I wanted a quote");
    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");
    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.messages, vec![first, second]);

    let turn = scenario.turns().remove(0);
    let stored = scenario.messages();
    assert_eq!(stored[0].created_at, turn.started_at);
    assert_eq!(stored[1].created_at, turn.started_at);

    let again = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, second),
            &mut NoopObserver,
        )
        .await
        .expect("the redelivered turn runs");
    assert_eq!(again.state, TurnState::Skipped);
    assert!(
        again.error.unwrap_or_default().contains("already answered"),
        "the grouped message was answered by the reply of the turn"
    );
    assert_eq!(fake.received().len(), 1, "the model is not called again");
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 1, "one reply, no duplicate");
}

#[tokio::test]
async fn redelivered_trigger_after_the_reply_is_skipped() {
    let scenario = Scenario::new("reentrega");
    let (engine, fake) = scenario.engine(vec![response("oi")]);

    let trigger = scenario.say("oi");
    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, trigger),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");
    assert_eq!(summary.state, TurnState::Completed);
    let turn = scenario.turns().remove(0);
    let stored = scenario.messages();
    assert_eq!(stored[0].created_at, turn.started_at);

    let again = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, trigger),
            &mut NoopObserver,
        )
        .await
        .expect("the redelivered turn runs");
    assert_eq!(again.state, TurnState::Skipped);
    assert!(
        again.error.unwrap_or_default().contains("already answered"),
        "the trigger is still answered by the reply"
    );
    assert_eq!(fake.received().len(), 1, "the model is not called again");
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert_eq!(output.len(), 1, "one reply, no duplicate");
}

struct ToolTest {
    name: &'static str,
}

impl poph_agent::turn::InternalTool for ToolTest {
    fn name(&self) -> &'static str {
        self.name
    }

    fn description(&self) -> &'static str {
        "ferramenta de teste"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(
        &self,
        _context: poph_agent::turn::ToolContext,
        _arguments: serde_json::Value,
    ) -> poph_agent::turn::ToolFuture {
        Box::pin(async { Ok("resultado da ferramenta".to_owned()) })
    }
}

struct TwoRecords;

impl ToolRegistry for TwoRecords {
    fn tool(&self, name: &str) -> Option<Arc<dyn poph_agent::turn::InternalTool>> {
        match name {
            "consultar_base" => Some(Arc::new(ToolTest {
                name: "consultar_base",
            })),
            "buscar_produto" => Some(Arc::new(ToolTest {
                name: "buscar_produto",
            })),
            _ => None,
        }
    }
}

#[tokio::test]
async fn tool_not_enabled_not_offered_loop_for_limit() {
    let scenario = Scenario::new("ferramentas");
    scenario
        .store
        .agents()
        .update(
            scenario.org,
            scenario.agent,
            1,
            poph_store::AgentChange {
                max_tool_rounds: Some(1),
                max_tools_per_message: Some(1),
                ..poph_store::AgentChange::default()
            },
        )
        .expect("ajusta o agente");
    let instructions = scenario
        .store
        .instructions()
        .get(scenario.org, scenario.agent)
        .expect("reads the instructions");
    let structured = poph_types::StructuredInstructions {
        tools: vec![
            ToolConfig {
                name: "consultar_base".to_owned(),
                enabled: true,
                when_to_use: String::new(),
            },
            ToolConfig {
                name: "buscar_produto".to_owned(),
                enabled: false,
                when_to_use: String::new(),
            },
        ],
        tone: poph_types::Tone {
            language: "en".to_owned(),
            ..poph_types::Tone::default()
        },
        ..poph_types::StructuredInstructions::default()
    };
    scenario
        .store
        .instructions()
        .save(
            scenario.org,
            scenario.agent,
            instructions.version,
            &structured.to_json(),
            &instructions.markdown,
            false,
        )
        .expect("grava as ferramentas");

    let two_calls = Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "c1".to_owned(),
            name: "buscar_produto".to_owned(),
            arguments: serde_json::json!({}),
        }),
        LlmEvent::Tool(ToolCall {
            id: "c2".to_owned(),
            name: "consultar_base".to_owned(),
            arguments: serde_json::json!({}),
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ]);
    let (engine, fake) = scenario.engine(vec![two_calls, response("pronto")]);
    let engine = engine.with_tools(Arc::new(TwoRecords));

    let trigger = scenario.say("how much does the disinfestation cost?");
    let summary = engine
        .run(
            TurnInput::new(scenario.org, scenario.conversation, trigger),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");
    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, "pronto");

    let requests = fake.received();
    assert_eq!(
        requests.len(),
        2,
        "one tool round (the limit) and the closing in text"
    );

    let names: Vec<String> = requests[0]
        .tools
        .iter()
        .map(|tool| tool.name.clone())
        .collect();
    assert_eq!(names, vec!["consultar_base".to_owned()]);

    let results: Vec<String> = requests[1]
        .messages
        .iter()
        .filter_map(|message| match message {
            poph_core::llm::Message::TransitionOutcome { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect();
    assert!(results[0].contains("is not enabled"), "{:?}", results);

    assert!(
        results[1].contains("limit of 1 tool calls"),
        "{:?}",
        results
    );

    assert!(requests[1].tools.is_empty());
}

#[tokio::test]
async fn cancellation_ends_turn_concludes_entry() {
    let scenario = Scenario::new("cancelamento");
    let (engine, _fake) = scenario.engine(vec![Script::Pending {
        events: vec![LlmEvent::Text("parcial ".to_owned())],
        after: Duration::from_secs(30),
        error: LlmError::TimedOut { seconds: 30 },
    }]);
    let shared = Cancellation::new();
    let flow = scenario.flow(Arc::new(engine.with_cancellation(shared.clone())));

    flow.receive_message(
        scenario.org,
        ReceivedMessage {
            integration_id: scenario.integration,
            external_id: "ext-cancel-1".to_owned(),
            conversation: scenario.conversation,
            text: "tell me everything, in detail".to_owned(),
            attachments_json: "[]".to_owned(),
        },
    )
    .expect("records the entry");
    flow.dispatch(scenario.org).expect("despacha");

    tokio::time::sleep(Duration::from_millis(150)).await;
    shared.cancel();
    wait_queue_empty(&flow, &scenario).await;

    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Failed);
    assert!(
        turns[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("cancelled"),
        "{:?}",
        turns[0].error
    );
    assert!(turns[0].finished_at.is_some(), "o turno foi fechado");

    let pending = scenario
        .store
        .inbox()
        .count_pending(scenario.org)
        .expect("conta a entrada");
    assert_eq!(pending, 0, "the entry was finished even on cancellation");

    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lists the output");
    assert!(output.is_empty(), "nada de resposta parcial na outbox");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1, "only the client message");
    assert_eq!(messages[0].role, Role::User);
}

#[tokio::test]
async fn error_provider_records_turn_not_leaves_item_stuck() {
    let scenario = Scenario::new("erro-provedor");
    let (engine, _fake) = scenario.engine(vec![Script::Failure(LlmError::Unavailable {
        attempts: 3,
        last_error: "503".to_owned(),
    })]);
    let flow = scenario.flow(Arc::new(engine));

    let incoming = flow
        .receive_message(
            scenario.org,
            ReceivedMessage {
                integration_id: IntegrationId::generate(),
                external_id: "ext-erro-1".to_owned(),
                conversation: scenario.conversation,
                text: "oi".to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("records the entry");
    assert_eq!(incoming.situation, poph_store::Received::New);
    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, incoming.item.id, 1).await;

    let transport = TransportTest::default();
    flow.send_pending(scenario.org, &transport)
        .await
        .expect("envia");

    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Failed);
    assert!(
        turns[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("503"),
        "{:?}",
        turns[0].error
    );
    let pending = scenario
        .store
        .inbox()
        .count_pending(scenario.org)
        .expect("conta a entrada");
    assert_eq!(pending, 1, "the entry stays for a new attempt");
    let attempts = scenario
        .store
        .inbox()
        .attempts(scenario.org, &[incoming.item.id])
        .expect("tentativas");
    assert_eq!(attempts, vec![1]);
    let sending = scenario
        .store
        .outbox()
        .count_by_state(scenario.org, OutboxState::Sending)
        .expect("counts the output");
    assert_eq!(sending, 0);
    assert!(transport.sent().is_empty(), "there is no answer to send");
    let messages = scenario.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].role, Role::User);
}

#[tokio::test]
async fn without_slot_leaves_entry_pending_for_new_attempt() {
    let scenario = Scenario::new("without-slot");
    let (engine, fake) = scenario.engine(vec![response("should not be called")]);
    let _ = &engine;
    let provider: Arc<dyn LlmProvider> = fake.clone();
    let limiter = Arc::new(Limiter::new(
        LimitOptions {
            turns_global: 1,
            turns_by_org: 1,
            turns_by_agent: 0,
            calls_by_provider: 8,
            cap_by_provider: Default::default(),
            rate_per_org_per_minute: 0,
        },
        MetricsMemory::own(),
    ));
    let slot = limiter
        .acquire_turn(scenario.org, scenario.agent, Duration::from_millis(10))
        .await
        .expect("takes the only slot");
    let config = ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    let engine = TurnEngine::new(
        Arc::clone(&scenario.store),
        config,
        Arc::clone(&limiter),
        provider,
        TurnOptions {
            slot_wait: Duration::from_millis(20),
            ..TurnOptions::default()
        },
        MetricsTurn::own(),
    );
    let flow = scenario.flow(Arc::new(engine));

    flow.receive_message(
        scenario.org,
        ReceivedMessage {
            integration_id: scenario.integration,
            external_id: "ext-vaga-1".to_owned(),
            conversation: scenario.conversation,
            text: "oi".to_owned(),
            attachments_json: "[]".to_owned(),
        },
    )
    .expect("records the entry");
    flow.dispatch(scenario.org).expect("despacha");
    wait_turn_closed(&scenario).await;

    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Failed);
    assert!(
        turns[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("no slot"),
        "{:?}",
        turns[0].error
    );
    let pending = scenario
        .store
        .inbox()
        .count_pending(scenario.org)
        .expect("conta a entrada");
    assert_eq!(
        pending, 1,
        "the entry stays deferred and pending when the lack of a slot is transient"
    );
    drop(slot);
}

fn limiter_slot() -> Arc<Limiter> {
    Arc::new(Limiter::new(
        LimitOptions {
            turns_global: 1,
            turns_by_org: 1,
            turns_by_agent: 0,
            calls_by_provider: 1,
            cap_by_provider: Default::default(),
            rate_per_org_per_minute: 0,
        },
        MetricsMemory::own(),
    ))
}

fn engine_with_limiter(
    scenario: &Scenario,
    scripts: Vec<Script>,
    limiter: Arc<Limiter>,
) -> (TurnEngine, Arc<FakeProvider>) {
    let fake = Arc::new(FakeProvider::with_scripts(scripts));
    let provider: Arc<dyn LlmProvider> = fake.clone();
    let config = ConfigHot::new(
        Arc::clone(&scenario.store),
        HotConfigOptions::default(),
        MetricsMemory::own(),
    );
    let engine = TurnEngine::new(
        Arc::clone(&scenario.store),
        config,
        limiter,
        provider,
        TurnOptions {
            slot_wait: Duration::from_millis(20),
            ..TurnOptions::default()
        },
        MetricsTurn::own(),
    );
    (engine, fake)
}

const PROVIDER_AGENT: &str = "antigravity2api";

#[tokio::test]
async fn missing_slot_turn_enters_ladder_exhausts_three_attempts() {
    let scenario = Scenario::new("vaga-turno-esgota");
    let limiter = limiter_slot();
    let _busy = limiter
        .acquire_turn(scenario.org, scenario.agent, Duration::from_millis(10))
        .await
        .expect("occupies the instance slot");
    let (engine, fake) = engine_with_limiter(
        &scenario,
        vec![response("should not be called")],
        Arc::clone(&limiter),
    );
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-vaga-turno-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty()
    );
    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha 2");
    wait_attempts(&scenario, item, 2).await;
    scenario.advance(4_000);
    flow.dispatch(scenario.org).expect("despacha 3");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(scenario.turns().len(), 3);
    assert!(
        scenario
            .turns()
            .iter()
            .all(|t| t.state == TurnState::Failed)
    );
    assert_eq!(fake.received().len(), 0);
    let finished = scenario
        .store
        .inbox()
        .get(scenario.org, item)
        .expect("item");
    assert!(finished.processed_at.is_some(), "finished after the limit");
    assert!(
        finished
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("no slot"),
        "{:?}",
        finished.last_error
    );
    assert_eq!(scenario.messages().len(), 1, "only the client message");

    scenario.advance(3_600_000);
    flow.dispatch(scenario.org).expect("dispatches again");
    leave_pass(60).await;
    assert_eq!(scenario.turns().len(), 3, "no repetition after the limit");
    assert_eq!(fake.received().len(), 0);

    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_deferred.value(), 2);
    assert_eq!(metrics.failures_model_definitive.value(), 1);
    assert_eq!(metrics.failures_model_refused.value(), 0);
}

#[tokio::test]
async fn missing_slot_turn_first_attempt_reply_second() {
    let scenario = Scenario::new("vaga-turno-repete");
    let limiter = limiter_slot();
    let busy = limiter
        .acquire_turn(scenario.org, scenario.agent, Duration::from_millis(10))
        .await
        .expect("occupies the instance slot");
    let (engine, fake) = engine_with_limiter(
        &scenario,
        vec![response("good morning, how can I help")],
        Arc::clone(&limiter),
    );
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-vaga-turno-2", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    drop(busy);
    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha 2");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 1);
    let replies = scenario
        .messages()
        .into_iter()
        .filter(|m| m.role == Role::Assistant)
        .count();
    assert_eq!(replies, 1);
    assert_eq!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .len(),
        1
    );
    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_deferred.value(), 1);
    assert_eq!(metrics.failures_model_definitive.value(), 0);
}

#[tokio::test]
async fn missing_slot_provider_enters_ladder_not_calls_model() {
    let scenario = Scenario::new("vaga-provedor");
    let limiter = limiter_slot();
    let mut busy = Some(
        limiter
            .acquire_provider(PROVIDER_AGENT, Duration::from_millis(10))
            .await
            .expect("ocupa a vaga do provedor"),
    );
    let (engine, fake) = engine_with_limiter(
        &scenario,
        vec![response("good morning, how can I help")],
        Arc::clone(&limiter),
    );
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-vaga-prov-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    assert_eq!(fake.received().len(), 0);
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty()
    );
    drop(busy.take());
    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha 2");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 1, "a single call to the provider");
    assert_eq!(scenario.turns().len(), 2);
    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_deferred.value(), 1);
    assert_eq!(metrics.failures_model_definitive.value(), 0);
}

#[tokio::test]
async fn provider_refusal_key_not_spends_ladder() {
    let scenario = Scenario::new("recusa-401");
    let (engine, fake) = scenario.engine(vec![Script::Failure(LlmError::Rejected {
        status: 401,
        message: "chave recusada".to_owned(),
    })]);
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-401-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 1);
    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Failed);
    let finished = scenario
        .store
        .inbox()
        .get(scenario.org, item)
        .expect("item");
    assert!(
        finished.processed_at.is_some(),
        "finished on the first attempt"
    );
    assert!(
        finished
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("401"),
        "{:?}",
        finished.last_error
    );
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty()
    );

    scenario.advance(3_600_000);
    flow.dispatch(scenario.org).expect("dispatches again");
    leave_pass(60).await;
    assert_eq!(fake.received().len(), 1);

    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_refused.value(), 1);
    assert_eq!(metrics.failures_model_definitive.value(), 1);
    assert_eq!(metrics.failures_model_deferred.value(), 0);
}

#[derive(Default)]
struct TransportTest {
    sent: Mutex<Vec<OutboxItem>>,
}

impl TransportTest {
    fn sent(&self) -> Vec<OutboxItem> {
        self.sent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

impl OutputTransport for TransportTest {
    fn send(&self, item: OutboxItem) -> SendFuture {
        self.sent
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(item);
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn flow_complete_inbox_until_outbox_delivers_reply() {
    let scenario = Scenario::new("fluxo-completo");
    let (engine, fake) = scenario.engine(vec![response("claro, posso ajudar")]);
    let flow = scenario.flow(Arc::new(engine));

    let delivers = || ReceivedMessage {
        integration_id: scenario.integration,
        external_id: "ext-1".to_owned(),
        conversation: scenario.conversation,
        text: "bom dia".to_owned(),
        attachments_json: "[]".to_owned(),
    };
    assert_eq!(
        flow.receive_message(scenario.org, delivers())
            .expect("grava")
            .situation,
        poph_store::Received::New
    );
    let second_one = flow
        .receive_message(scenario.org, delivers())
        .expect("reentrega da mesma mensagem");
    assert_eq!(
        second_one.situation,
        poph_store::Received::Duplicate,
        "the second delivery is a duplicate, not an error"
    );

    flow.dispatch(scenario.org).expect("despacha");
    wait_queue_empty(&flow, &scenario).await;

    let transport = TransportTest::default();
    let report = flow
        .send_pending(scenario.org, &transport)
        .await
        .expect("envia");
    assert_eq!(report.sent, 1);
    let sent = transport.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].content_json,
        serde_json::json!({"text": "claro, posso ajudar"}).to_string()
    );
    assert_eq!(
        sent[0].conversation_id, scenario.conversation,
        "the output item is from the turn conversation"
    );

    assert_eq!(
        fake.received().len(),
        1,
        "the duplicate does not open a turn"
    );
    let turns = scenario.turns();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].state, TurnState::Completed);
    let messages = scenario.messages();
    assert_eq!(messages.len(), 2, "one client speech and one agent speech");
}

async fn wait_turn_closed(scenario: &Scenario) {
    for _ in 0..300 {
        if scenario
            .turns()
            .iter()
            .any(|turn| turn.state != TurnState::Running)
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the turn did not close in time");
}

async fn wait_queue_empty(flow: &Flow, scenario: &Scenario) {
    for _ in 0..300 {
        let pending = flow
            .statistics(scenario.org)
            .expect("reads the statistics")
            .entry_pending;
        let turn_running = scenario
            .turns()
            .iter()
            .any(|turn| turn.state == TurnState::Running);
        if pending == 0 && !turn_running {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the queue did not empty in time");
}

fn failure_provider() -> Script {
    Script::Failure(LlmError::Unavailable {
        attempts: 3,
        last_error: "503 unavailable".to_owned(),
    })
}

fn deliver(flow: &Flow, scenario: &Scenario, external_id: &str, text: &str) -> poph_types::InboxId {
    flow.receive_message(
        scenario.org,
        ReceivedMessage {
            integration_id: scenario.integration,
            external_id: external_id.to_owned(),
            conversation: scenario.conversation,
            text: text.to_owned(),
            attachments_json: "[]".to_owned(),
        },
    )
    .expect("records the entry")
    .item
    .id
}

async fn wait_attempts(scenario: &Scenario, id: poph_types::InboxId, minimum: u32) {
    for _ in 0..500 {
        let current = scenario
            .store
            .inbox()
            .attempts(scenario.org, &[id])
            .expect("tentativas")[0];
        if current >= minimum {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("attempt {minimum} of the item was not recorded in time");
}

async fn leave_pass(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[tokio::test]
async fn failure_model_repeats_with_wait_growing_answers_third() {
    let scenario = Scenario::new("falha-repete");
    let (engine, fake) = scenario.engine(vec![
        failure_provider(),
        failure_provider(),
        response("good morning, how can I help"),
    ]);
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-repete-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    assert_eq!(fake.received().len(), 1);
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes"),
        1,
        "adiado continua pendente"
    );
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty(),
        "nothing went to the output because of the failure"
    );

    flow.dispatch(scenario.org)
        .expect("dispatches before the time");
    leave_pass(60).await;
    assert_eq!(scenario.turns().len(), 1, "nothing runs before the instant");
    assert_eq!(fake.received().len(), 1);

    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha vencido");
    wait_attempts(&scenario, item, 2).await;
    assert_eq!(fake.received().len(), 2);

    scenario.advance(3_000);
    flow.dispatch(scenario.org)
        .expect("dispatches before the second wait");
    leave_pass(60).await;
    assert_eq!(fake.received().len(), 2, "growing wait: not due yet");
    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha vencido 2");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 3);
    let states: Vec<TurnState> = scenario.turns().iter().map(|t| t.state).collect();
    assert_eq!(
        states.iter().filter(|e| **e == TurnState::Failed).count(),
        2
    );
    assert_eq!(
        states
            .iter()
            .filter(|e| **e == TurnState::Completed)
            .count(),
        1
    );

    let messages = scenario.messages();
    let replies: Vec<_> = messages
        .iter()
        .filter(|m| m.role == Role::Assistant)
        .collect();
    assert_eq!(replies.len(), 1, "one agent answer");
    let output = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("output");
    assert_eq!(output.len(), 1, "one message in the outbox");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes"),
        0
    );

    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_deferred.value(), 2);
    assert_eq!(metrics.failures_model_definitive.value(), 0);
}

#[tokio::test]
async fn failure_model_always_exhausts_three_attempts_concludes_without_reply() {
    let scenario = Scenario::new("falha-esgota");
    let (engine, fake) = scenario.engine(vec![
        failure_provider(),
        failure_provider(),
        failure_provider(),
    ]);
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-esgota-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha 2");
    wait_attempts(&scenario, item, 2).await;
    scenario.advance(4_000);
    flow.dispatch(scenario.org).expect("despacha 3");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 3);
    let turns = scenario.turns();
    assert_eq!(turns.len(), 3);
    assert!(turns.iter().all(|t| t.state == TurnState::Failed));

    let finished = scenario
        .store
        .inbox()
        .get(scenario.org, item)
        .expect("item");
    assert!(finished.processed_at.is_some(), "the entry was finished");
    assert!(
        finished
            .last_error
            .as_deref()
            .unwrap_or_default()
            .contains("503"),
        "{:?}",
        finished.last_error
    );
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty()
    );
    assert_eq!(scenario.messages().len(), 1, "only the client message");

    scenario.advance(3_600_000);
    flow.dispatch(scenario.org).expect("dispatches again");
    leave_pass(60).await;
    assert_eq!(scenario.turns().len(), 3);
    assert_eq!(fake.received().len(), 3);

    let metrics = engine.metrics();
    assert_eq!(metrics.failures_model_deferred.value(), 2);
    assert_eq!(metrics.failures_model_definitive.value(), 1);
}

#[tokio::test]
async fn with_limit_attempt_first_failure_definitive() {
    let scenario = Scenario::new("fail-one");
    let (engine, fake) = scenario.engine(vec![failure_provider()]);
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(1, Duration::from_millis(1_000)),
    );
    deliver(&flow, &scenario, "ext-one-1", "oi");
    flow.dispatch(scenario.org).expect("despacha");
    wait_queue_empty(&flow, &scenario).await;
    assert_eq!(fake.received().len(), 1);
    assert_eq!(engine.metrics().failures_model_definitive.value(), 1);
    assert_eq!(engine.metrics().failures_model_deferred.value(), 0);
}

#[tokio::test]
async fn time_maximum_turn_counts_as_failure_model_enters_ladder() {
    let scenario = Scenario::new("tempo-maximo");
    let pendurado = Script::Pending {
        events: Vec::new(),
        after: Duration::from_secs(10),
        error: LlmError::TimedOut { seconds: 10 },
    };
    let options_turn = TurnOptions {
        turn_timeout: Duration::from_millis(50),
        ..TurnOptions::default()
    };
    let (engine, fake) = scenario.engine_with(
        vec![pendurado, response("consegui responder")],
        options_turn,
    );
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-tempo-1", "oi");

    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    let turn = scenario.turns().into_iter().next().expect("um turno");
    assert_eq!(turn.state, TurnState::Failed);
    assert!(
        turn.error
            .as_deref()
            .unwrap_or_default()
            .contains("maximum time"),
        "{:?}",
        turn.error
    );
    assert_eq!(engine.metrics().failures_model_deferred.value(), 1);

    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("despacha 2");
    wait_queue_empty(&flow, &scenario).await;
    assert_eq!(fake.received().len(), 2);
    assert_eq!(
        scenario
            .messages()
            .iter()
            .filter(|m| m.role == Role::Assistant)
            .count(),
        1
    );
}

#[tokio::test]
async fn repeat_after_reply_recorded_not_calls_model() {
    let scenario = Scenario::new("ja-respondida");
    let (engine, fake) = scenario.engine(vec![failure_provider(), response("should not be used")]);
    let engine = Arc::new(engine);
    let flow = scenario.flow_with(
        Arc::clone(&engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(1_000)),
    );
    let item = deliver(&flow, &scenario, "ext-ja-1", "oi");
    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, item, 1).await;
    assert_eq!(fake.received().len(), 1);

    scenario
        .store
        .messages()
        .write(
            scenario.org,
            NewMessage {
                conversation_id: scenario.conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: "answer that already left".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect("grava a resposta anterior");

    scenario.advance(1_000);
    flow.dispatch(scenario.org).expect("dispatches again");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 1, "the model was not called again");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes"),
        0
    );
    assert!(
        scenario
            .store
            .outbox()
            .list_pending(scenario.org, 10)
            .expect("output")
            .is_empty(),
        "nenhuma resposta nova"
    );
}

#[tokio::test]
async fn item_deferred_return_together_with_message_new_not_before_instant() {
    let scenario = Scenario::new("deferred-with-new");
    let (engine, fake) = scenario.engine(vec![failure_provider(), response("respondi as duas")]);
    let flow = scenario.flow_with(
        Arc::new(engine),
        FlowOptions::default().with_failure_model(3, Duration::from_millis(5_000)),
    );
    let first = deliver(&flow, &scenario, "ext-antecipa-1", "primeira");
    flow.dispatch(scenario.org).expect("despacha");
    wait_attempts(&scenario, first, 1).await;
    assert_eq!(scenario.turns().len(), 1);

    flow.dispatch(scenario.org)
        .expect("dispatches without being due");
    leave_pass(60).await;
    assert_eq!(
        scenario.turns().len(),
        1,
        "the deferred one does not run early"
    );
    assert_eq!(fake.received().len(), 1);

    deliver(&flow, &scenario, "ext-antecipa-2", "segunda");
    flow.dispatch(scenario.org).expect("despacha a nova");
    wait_queue_empty(&flow, &scenario).await;

    assert_eq!(fake.received().len(), 2);
    let replies = scenario
        .messages()
        .iter()
        .filter(|m| m.role == Role::Assistant)
        .count();
    assert_eq!(replies, 1, "one answer for both messages");
    assert_eq!(
        scenario
            .store
            .inbox()
            .count_pending(scenario.org)
            .expect("pendentes"),
        0
    );
}
