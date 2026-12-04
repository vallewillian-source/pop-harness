use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsG9, MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, Usage};
use poph_flows::{Limits, compile};
use poph_jev::{FakeJev, G9_NONE, IdGate, JevEngine, JevError};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewFlow, NewMessage, NewOrg,
    RevisionPublication, Role, Store,
};
use poph_types::{AgentId, ConversationId, FlowsConfig, JevGates, MessageId, OrgId};

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

const SCRIPT: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule a technical visit.",
        not_when = "The client is only asking about the price.",
        examples = ["I want to schedule a visit", "do you have a time for the technician?"],
    ),
)

step(
    id = "collect",
    name = "Collection",
    instruction = "Ask for the name and the address.",
    fields = [field("name", "Name", required = True)],
    actions = [action("seguir", "Follow", requires = ["name"], goes_to = end("pronto", result = "Scheduled"))],
)
"#;

struct FlowTest {
    id: poph_types::FlowId,
    slug: String,
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-fx23-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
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
                    grouping_window_ms: 0,
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente")
            .id;
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                "{}",
                "# Bia\n\nYou are the FixProLar attendant.",
                true,
            )
            .expect("writes the instructions");
        Self {
            folder,
            store,
            org,
            agent,
        }
    }

    fn flow(&self, agent: AgentId) -> FlowTest {
        let flow = self
            .store
            .flows()
            .create(
                self.org,
                NewFlow {
                    slug: "schedule_visit".to_owned(),
                    name: "Schedule a visit".to_owned(),
                    description: "Technical visit".to_owned(),
                    draft_source: SCRIPT.to_owned(),
                },
            )
            .expect("cria o fluxo");
        self.publish(flow.id);
        self.store
            .flows()
            .release(self.org, agent, flow.id)
            .expect("libera o fluxo");
        FlowTest {
            id: flow.id,
            slug: "schedule_visit".to_owned(),
        }
    }

    fn publish(&self, flow: poph_types::FlowId) {
        let compiled = compile(SCRIPT, &Limits::default());
        let ir = compiled.ir().expect("o script do teste compila");
        let current = self
            .store
            .flows()
            .get(self.org, flow)
            .expect("reads the flow");
        self.store
            .revisions()
            .publish_revision(
                self.org,
                flow,
                RevisionPublication {
                    expected: current.version,
                    source: SCRIPT.to_owned(),
                    definition_json: serde_json::to_string(ir).expect("IR em JSON"),
                    schema_version: Some(ir.schema_version),
                    resolutions_json: "{}".to_owned(),
                    actor_kind: "system".to_owned(),
                    actor_id: None,
                },
            )
            .expect("publishes the revision");
    }

    fn conversation(&self, agent: AgentId) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: Some("fictional-client".to_owned()),
                    target_department: None,
                },
            )
            .expect("abre a conversa")
            .id
    }

    fn say(&self, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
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
            .expect("grava a mensagem")
            .id
    }

    fn adjust_judge_agent(&self, agent: AgentId, jev_json: &str) {
        let current = self
            .store
            .agents()
            .get(self.org, agent)
            .expect("reads the agent");
        self.store
            .agents()
            .update(
                self.org,
                agent,
                current.version,
                AgentChange {
                    jev_json: Some(jev_json.to_owned()),
                    ..AgentChange::default()
                },
            )
            .expect("ajusta o jev_json do agente");
    }

    fn engine(
        &self,
        agent: AgentId,
        jev: Option<Arc<JevEngine>>,
        flows: Option<FlowsConfig>,
        g9: MetricsG9,
    ) -> (TurnEngine, Arc<FakeProvider>) {
        let _ = agent;
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let provider = Arc::new(FakeProvider::with_scripts(vec![
            script("Certo! Vou anotar."),
            script("Certo! Vou anotar."),
            script("Certo! Vou anotar."),
        ]));
        let mut engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider.clone(),
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(NoWait))
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        })
        .with_g9_metrics(g9);
        if let Some(adjustments) = flows {
            engine = engine.with_flows(&adjustments);
        }
        if let Some(jev) = jev {
            engine = engine.with_jev(jev);
        }
        (engine, provider)
    }

    async fn turn(
        &self,
        engine: &TurnEngine,
        conversation: ConversationId,
        trigger: MessageId,
    ) -> TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }

    fn case(&self, conversation: ConversationId) -> poph_store::Case {
        self.store
            .cases()
            .by_conversation(self.org, conversation)
            .expect("reads the case")
            .expect("a conversa tem Ficha")
    }

    fn active(&self, conversation: ConversationId) -> Option<poph_store::Execution> {
        self.store
            .executions()
            .active_of_case(self.org, self.case(conversation).id)
            .expect("reads the active execution")
    }

    fn events(&self, conversation: ConversationId) -> Vec<poph_store::RecordEvent> {
        self.store
            .cases()
            .events(self.org, self.case(conversation).id, None, 50)
            .expect("reads the events")
    }

    fn last_turn(&self, conversation: ConversationId) -> poph_store::Turn {
        self.store
            .turns()
            .list(self.org, conversation, poph_store::Page::with_limit(5))
            .expect("lista os turnos")
            .into_iter()
            .next()
            .expect("there is a recorded turn")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn script(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            output: 5,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn so_g9() -> JevGates {
    JevGates {
        g9: true,
        ..JevGates::default()
    }
}

fn engine_judge(jev: Arc<FakeJev>) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, so_g9(), "jev-latest"))
}

fn systems(request: &poph_core::llm::Request) -> Vec<String> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            poph_core::llm::Message::System(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn request(request: &poph_core::llm::Request, passage: &str) -> bool {
    request.messages.iter().any(|message| match message {
        poph_core::llm::Message::System(text) => text.contains(passage),
        _ => false,
    })
}

#[tokio::test]
async fn beginning_happens_before_call_model() {
    let scenario = Scenario::new("before");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );

    let trigger = scenario.say(conversation, "I wanted to schedule a technical visit");
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(summary.state, poph_store::TurnState::Completed);

    let active = scenario
        .active(conversation)
        .expect("the execution was opened");
    assert_eq!(active.flow_id, flow.id);
    assert_eq!(active.current_node, "collect");

    let requests = provider.received();
    assert_eq!(requests.len(), 1, "one call to the model");
    assert!(
        request(&requests[0], "Flow in progress: Schedule visit."),
        "the model prompt is born with the entry step block"
    );
    assert!(request(&requests[0], "Ask for the name and the address."));

    let events = scenario.events(conversation);
    let started = events
        .iter()
        .find(|event| event.kind == poph_types::RecordEventKind::FlowStarted)
        .expect("there is the fluxo_iniciado event");
    let detail: serde_json::Value =
        serde_json::from_str(&started.payload_json).expect("payload is JSON");
    assert_eq!(detail["flow"], "schedule_visit");
    assert_eq!(detail["actor"], "jev");
    assert_eq!(detail["jev"]["choice"], "schedule_visit");
}

#[tokio::test]
async fn prefix_stable_identical_with_without_flow() {
    let scenario = Scenario::new("prefixo");
    let flow = scenario.flow(scenario.agent);

    let with_flow = scenario.conversation(scenario.agent);
    let judge_with = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine_with, provider_with) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&judge_with))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(with_flow, "I want to schedule a visit");
    scenario.turn(&engine_with, with_flow, trigger).await;

    let without_flow = scenario.conversation(scenario.agent);
    let judge_without = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        G9_NONE,
    )])));
    let (engine_without, provider_without) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&judge_without))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(without_flow, "I only wanted to know the time");
    scenario.turn(&engine_without, without_flow, trigger).await;

    let prefix_with = systems(&provider_with.received()[0])[0].clone();
    let prefix_without = systems(&provider_without.received()[0])[0].clone();
    assert_eq!(
        prefix_with, prefix_without,
        "the stable prefix cannot change because of the flow"
    );
    assert!(!prefix_with.contains("Flow in progress"));
    assert!(
        request(
            &provider_with.received()[0],
            "Flow in progress: Schedule visit."
        ),
        "the flow block enters the volatile block, which is the second system"
    );
    assert_eq!(systems(&provider_with.received()[0]).len(), 2);
}

#[tokio::test]
async fn none_threshold_low_not_start_not_offer_catalog() {
    let scenario = Scenario::new("nenhum");
    let flow = scenario.flow(scenario.agent);

    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        G9_NONE,
    )])));
    let g9 = MetricsG9::own();
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        g9.clone(),
    );
    let trigger = scenario.say(conversation, "good morning, how are you?");
    scenario.turn(&engine, conversation, trigger).await;
    assert!(
        scenario.active(conversation).is_none(),
        "nothing starts with `nenhum`"
    );
    assert!(
        !request(&provider.received()[0], "<fluxos_de_atendimento>"),
        "the catalog does not go to the prompt with `nenhum`"
    );
    assert_eq!(g9.none.value(), 1);
    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["flow"]["result"], "none");

    let conversation = scenario.conversation(scenario.agent);
    let low = Arc::new(FakeJev::new(|_request| {
        let mut replies = std::collections::BTreeMap::new();
        replies.insert(
            "g9_iniciar_fluxo".to_owned(),
            poph_jev::JevResponse {
                choice: Some("schedule_visit".to_owned()),
                confidence: 0.3,
                ..poph_jev::JevResponse::default()
            },
        );
        Ok(poph_jev::BatchResponse {
            answers: replies,
            tokens: 1,
            ..poph_jev::BatchResponse::default()
        })
    }));
    let g9 = MetricsG9::own();
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&low))),
        Some(FlowsConfig::default()),
        g9.clone(),
    );
    let trigger = scenario.say(conversation, "I think I wanted something about a visit");
    scenario.turn(&engine, conversation, trigger).await;
    assert!(
        scenario.active(conversation).is_none(),
        "low confidence starts nothing, even choosing the right flow"
    );
    assert!(!request(&provider.received()[0], "<fluxos_de_atendimento>"));
    assert_eq!(g9.below_threshold.value(), 1);
    let _ = flow;
}

#[tokio::test]
async fn judge_out_delivers_reservation() {
    let scenario = Scenario::new("reserva");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::failing(JevError::Network(
        "no network in the test".to_owned(),
    )));
    let g9 = MetricsG9::own();
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        g9.clone(),
    );

    let trigger = scenario.say(conversation, "I want to schedule a visit");
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(summary.state, poph_store::TurnState::Completed);
    assert!(
        scenario.active(conversation).is_none(),
        "Jev offline starts nothing: the code is what starts it"
    );
    let requests = provider.received();
    assert!(
        request(&requests[0], "<fluxos_de_atendimento>"),
        "the reservation puts the catalog in the prompt"
    );
    assert!(
        request(&requests[0], &flow.slug),
        "the catalog brings the flow id"
    );
    assert!(request(
        &requests[0],
        "The client wants to schedule a technical visit."
    ));
    assert!(!request(&requests[0], "chame fluxo_iniciar"));

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["flow"]["result"], "fallback");
    assert_eq!(g9.fallback.value(), 1);
}

#[tokio::test]
async fn flow_inactive_not_enters_options_nor_starts() {
    let scenario = Scenario::new("inativo");
    let flow = scenario.flow(scenario.agent);
    let current = scenario
        .store
        .flows()
        .get(scenario.org, flow.id)
        .expect("reads the flow");
    scenario
        .store
        .flows()
        .update(
            scenario.org,
            flow.id,
            current.version,
            poph_store::FlowChange {
                status: Some(poph_store::Status::Inactive),
                ..poph_store::FlowChange::default()
            },
        )
        .expect("desativa o fluxo");

    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;
    assert!(
        scenario.active(conversation).is_none(),
        "an inactive flow does not start a new execution (PRD §6.2)"
    );
    let requests = provider.received();
    assert!(!request(&requests[0], "schedule_visit"));
    assert!(!request(&requests[0], "<fluxos_de_atendimento>"));
}

#[tokio::test]
async fn flow_not_released_not_enters_options_nor_starts() {
    let scenario = Scenario::new("nao-liberado");
    let other = scenario
        .store
        .agents()
        .create(
            scenario.org,
            NewAgent {
                name: "Other".to_owned(),
                slug: "other".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the other agent")
        .id;
    let flow = scenario.flow(other);

    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;
    assert!(
        scenario.active(conversation).is_none(),
        "without the permission, the flow is neither offered nor started"
    );
    let requests = provider.received();
    assert!(!request(&requests[0], "schedule_visit"));
}

#[tokio::test]
async fn flow_other_org_never_starts() {
    let scenario = Scenario::new("other-org");
    let other_org = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Org vizinha".to_owned(),
            slug: format!("vizinha-{}", AgentId::generate()),
            config_json: "{}".to_owned(),
        })
        .expect("cria a org vizinha")
        .id;
    let agent_neighbor = scenario
        .store
        .agents()
        .create(
            other_org,
            NewAgent {
                name: "Vizinho".to_owned(),
                slug: "vizinho".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("cria o agente vizinho")
        .id;
    let flow_neighbor = scenario
        .store
        .flows()
        .create(
            other_org,
            NewFlow {
                slug: "schedule_visit".to_owned(),
                name: "Schedule a visit (vizinha)".to_owned(),
                description: String::new(),
                draft_source: SCRIPT.to_owned(),
            },
        )
        .expect("cria o fluxo da vizinha");
    let current = scenario
        .store
        .flows()
        .get(other_org, flow_neighbor.id)
        .expect("reads the neighbouring flow");
    let compiled = compile(SCRIPT, &Limits::default());
    let ir = compiled.ir().expect("compila");
    scenario
        .store
        .revisions()
        .publish_revision(
            other_org,
            flow_neighbor.id,
            RevisionPublication {
                expected: current.version,
                source: SCRIPT.to_owned(),
                definition_json: serde_json::to_string(ir).expect("IR em JSON"),
                schema_version: Some(ir.schema_version),
                resolutions_json: "{}".to_owned(),
                actor_kind: "system".to_owned(),
                actor_id: None,
            },
        )
        .expect("publica na vizinha");
    scenario
        .store
        .flows()
        .release(other_org, agent_neighbor, flow_neighbor.id)
        .expect("releases it for the neighbour");

    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        "schedule_visit",
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;
    assert!(
        scenario.active(conversation).is_none(),
        "a flow from another org does not exist for this organisation"
    );
    let requests = provider.received();
    assert!(!request(&requests[0], "schedule_visit"));
    assert!(
        scenario
            .store
            .executions()
            .from_case(scenario.org, scenario.case(conversation).id, 10)
            .expect("reads the executions")
            .is_empty()
    );
}

#[tokio::test]
async fn execution_active_not_question_judge() {
    let scenario = Scenario::new("ativa");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);

    let case = scenario.case(conversation);
    let revision = scenario
        .store
        .revisions()
        .current(scenario.org, flow.id)
        .expect("reads the revision")
        .expect("there is a published revision");
    let compiled = compile(SCRIPT, &Limits::default());
    let ir = compiled.ir().expect("compila");
    let state = poph_flows::engine::start(ir).expect("estado inicial");
    let evaluator = poph_flows::RuleEvaluator::without_functions();
    let context = poph_flows::engine::Context::new(&evaluator);
    let effects =
        poph_flows::engine::entry_effects(ir, state.current_node.id(), &state.data, &context)
            .expect("efeitos de entrada")
            .iter()
            .map(poph_agent::flows_transition::effect_of_transition)
            .collect();
    scenario
        .store
        .executions()
        .start_execution(
            scenario.org,
            poph_store::ExecutionStart {
                case: case.id,
                flow: flow.id,
                revision: revision.id,
                actor: poph_types::EventActor::Attendant,
                actor_ref: Some("token-de-teste"),
                jev_decision: None,
                initial_state: poph_agent::flows_transition::state_for_database(&state),
                inbound_effects: effects,
                idempotency_key: Some("abertura-do-atendente"),
            },
        )
        .expect("the attendant opens the execution");

    let jev = Arc::new(FakeJev::with_choices(std::collections::BTreeMap::new()));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "my name is Ana Teste");
    scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(
        jev.calls(),
        0,
        "with an active execution there is no question to the Jev"
    );
    let requests = provider.received();
    assert!(request(&requests[0], "Flow in progress: Schedule visit."));
    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["flow"]["result"], "execution_active");
}

#[tokio::test]
async fn flows_disabled_ignore_all_case_follows() {
    let scenario = Scenario::new("desligado");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig {
            enabled: false,
            ..FlowsConfig::default()
        }),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;

    assert!(
        scenario.active(conversation).is_none(),
        "a disabled engine does not start"
    );
    assert_eq!(jev.calls(), 0, "a disabled engine does not ask the Jev");
    assert!(!request(&provider.received()[0], "<fluxos_de_atendimento>"));
    assert!(
        scenario
            .store
            .cases()
            .by_conversation(scenario.org, conversation)
            .expect("reads")
            .is_some(),
        "the case is still created with the engine disabled"
    );
}

#[tokio::test]
async fn panel_by_shows_decision() {
    let scenario = Scenario::new("painel");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let g9 = MetricsG9::own();
    let (engine, _provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        g9.clone(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    let registered = summary.jev.expect("o turno devolve o Jev");
    assert_eq!(registered.choice(IdGate::G9), Some(flow.slug.as_str()));
    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["decisoes"][0]["gate"], "g9");
    assert_eq!(stored["decisoes"][0]["escolha"], "schedule_visit");
    assert_eq!(stored["flow"]["result"], "started");
    assert_eq!(stored["flow"]["flow"], "schedule_visit");
    assert_eq!(stored["flow"]["step"], "collect");
    assert!(stored["flow"]["execution"].as_str().is_some());
    assert_eq!(g9.start.value(), 1);
}

#[tokio::test]
async fn gate_disabled_agent_delivers_reservation_without_ask() {
    let scenario = Scenario::new("gate-off");
    let flow = scenario.flow(scenario.agent);
    scenario.adjust_judge_agent(scenario.agent, r#"{"g9": false}"#);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(jev.calls(), 0, "a disabled gate is not asked");
    assert!(
        scenario.active(conversation).is_none(),
        "e nada inicia sozinho"
    );
    let requests = provider.received();
    assert!(
        request(&requests[0], "<fluxos_de_atendimento>"),
        "the reservation delivers the catalog to the model"
    );
    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["flow"]["result"], "reservation");
}

#[tokio::test]
async fn state_g9_takes_flows_released() {
    let scenario = Scenario::new("estado");
    let flow = scenario.flow(scenario.agent);
    let conversation = scenario.conversation(scenario.agent);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g9_iniciar_fluxo",
        &flow.slug,
    )])));
    let (engine, _provider) = scenario.engine(
        scenario.agent,
        Some(engine_judge(Arc::clone(&jev))),
        Some(FlowsConfig::default()),
        MetricsG9::own(),
    );
    let trigger = scenario.say(conversation, "I want to schedule a visit");
    scenario.turn(&engine, conversation, trigger).await;

    let request = &jev.requests()[0];
    assert!(request.questions.contains_key("g9_iniciar_fluxo"));
    let released = &request.state["fluxos"]["liberados"];
    assert_eq!(released[0]["id"], "schedule_visit");
    assert_eq!(released[0]["nome"], "Schedule a visit");
    assert_eq!(
        released[0]["quando"],
        "The client wants to schedule a technical visit."
    );
    assert_eq!(released[0]["exemplos"][0], "I want to schedule a visit");
}

fn choices(items: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    items
        .iter()
        .map(|(id, choice)| ((*id).to_owned(), (*choice).to_owned()))
        .collect()
}
