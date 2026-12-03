use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_agent::base_knowledge::{KnowledgeSearcher, SearchFuture, SearchParameters};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{FakeProvider, Script};
use poph_jev::{
    FakeJev, G1_CONTINUE, G1_TRANSFER, G4, GateEvaluator, IdGate, JevEngine, JevError, JevMessage,
    JevState,
};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewDepartment, NewMessage, NewOrg, Role,
    Store, TurnState,
};
use poph_types::{AgentId, ConversationId, JevGates, MessageId, OrgId};

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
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
            "poph-hr28-{label}-{}-{}",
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
        store
            .agents()
            .update(
                org,
                agent,
                1,
                AgentChange {
                    handoff_active: Some(true),
                    ..AgentChange::default()
                },
            )
            .expect("liga o handoff");
        Self {
            folder,
            store,
            org,
            agent,
        }
    }

    fn conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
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

    fn department(&self, nome: &str) {
        self.store
            .departments()
            .create(
                self.org,
                NewDepartment {
                    name: nome.to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria o departamento");
    }

    fn adjust_judge_agent(&self, jev_json: &str) {
        let current = self
            .store
            .agents()
            .get(self.org, self.agent)
            .expect("reads the agent");
        self.store
            .agents()
            .update(
                self.org,
                self.agent,
                current.version,
                AgentChange {
                    jev_json: Some(jev_json.to_owned()),
                    ..AgentChange::default()
                },
            )
            .expect("ajusta o jev_json do agente");
    }

    fn engine(&self, globals: JevGates, jev: Option<Arc<JevEngine>>) -> TurnEngine {
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let provider = Arc::new(FakeProvider::with_scripts(vec![script(
            "Hello! How can I help?",
        )]));
        let _ = globals;
        let mut engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(NoWait));
        if let Some(jev) = jev {
            engine = engine.with_jev(jev);
        }
        engine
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

    fn last_turn(&self, conversation: ConversationId) -> poph_store::Turn {
        self.store
            .turns()
            .list(self.org, conversation, poph_store::Page::with_limit(10))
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
        poph_core::llm::LlmEvent::Text(text.to_owned()),
        poph_core::llm::LlmEvent::Usage(poph_core::llm::Usage {
            input: 10,
            output: 5,
        }),
        poph_core::llm::LlmEvent::End(poph_core::llm::FinishReason::Completed),
    ])
}

fn so_g1() -> JevGates {
    JevGates {
        g1: true,
        ..JevGates::default()
    }
}

fn choices(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(id, choice)| ((*id).to_owned(), (*choice).to_owned()))
        .collect()
}

fn engine_judge(jev: Arc<FakeJev>, globals: JevGates) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, globals, "jev-latest"))
}

#[tokio::test]
async fn turn_records_decision_judge_record() {
    let scenario = Scenario::new("registro");
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g1_transferir",
        G1_CONTINUE,
    )])));
    let engine = scenario.engine(so_g1(), Some(engine_judge(Arc::clone(&jev), so_g1())));

    let trigger = scenario.say(conversation, "queria saber o prazo de entrega");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, "Hello! How can I help?");
    let jev = summary.jev.expect("o turno registra o Jev");
    assert_eq!(jev.choice(IdGate::G1), Some(G1_CONTINUE));
    assert_eq!(jev.call.questions, 1);
    assert_eq!(jev.call.decided_by_cache, 0);

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value =
        serde_json::from_str(&turn.jev_json).expect("jev_json is JSON");
    assert_eq!(stored["decisoes"][0]["gate"], "g1");
    assert_eq!(stored["decisoes"][0]["escolha"], G1_CONTINUE);
    assert_eq!(stored["chamada"]["perguntas"], 1);
}

#[tokio::test]
async fn state_turn_takes_conversation_policy() {
    let scenario = Scenario::new("estado");
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g1_transferir",
        G1_TRANSFER,
    )])));
    let engine = scenario.engine(so_g1(), Some(engine_judge(Arc::clone(&jev), so_g1())));

    let trigger = scenario.say(conversation, "I want to speak to an attendant now");
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(
        summary.jev.as_ref().and_then(|jev| jev.choice(IdGate::G1)),
        Some(G1_TRANSFER)
    );

    let request = &jev.requests()[0];
    assert_eq!(request.state["canal"], "cli");
    assert_eq!(
        request.state["conversa"]["mensagens"][0]["texto"],
        "I want to speak to an attendant now"
    );
    assert_eq!(request.state["politica"]["transferencia_habilitada"], true);
    assert!(request.questions.contains_key("g1_transferir"));
}

#[tokio::test]
async fn gates_disabled_not_generate_question() {
    let scenario = Scenario::new("desligado");
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::with_choices(BTreeMap::new()));
    let engine = scenario.engine(
        JevGates::default(),
        Some(engine_judge(Arc::clone(&jev), JevGates::default())),
    );

    let trigger = scenario.say(conversation, "bom dia");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(summary.jev.is_none());
    assert_eq!(jev.calls(), 0);
    assert_eq!(scenario.last_turn(conversation).jev_json, "{}");
}

#[tokio::test]
async fn adjustment_agent_disables_gate_turn() {
    let scenario = Scenario::new("ajuste");
    let conversation = scenario.conversation();
    scenario.adjust_judge_agent(r#"{"gates": {"g1": false}}"#);
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g1_transferir",
        G1_TRANSFER,
    )])));
    let engine = scenario.engine(so_g1(), Some(engine_judge(Arc::clone(&jev), so_g1())));

    let trigger = scenario.say(conversation, "I want to speak to an attendant");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(jev.calls(), 0, "o agente desligou o G1");
    assert!(summary.jev.is_none());
}

#[tokio::test]
async fn failure_judge_not_crashes_turn() {
    let scenario = Scenario::new("falha");
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::failing(JevError::Status {
        code: 503,
        reason: "Service Unavailable".to_owned(),
    }));
    let engine = scenario.engine(so_g1(), Some(engine_judge(Arc::clone(&jev), so_g1())));

    let trigger = scenario.say(conversation, "I want to speak to an attendant");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, "Hello! How can I help?");
    let jev = summary.jev.expect("o turno registra a tentativa");
    assert!(jev.failed());
    assert_eq!(jev.choice(IdGate::G1), Some(G1_CONTINUE), "fallback do G1");

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert!(
        stored["chamada"]["falha"]
            .as_str()
            .unwrap_or_default()
            .contains("503")
    );
    assert_eq!(stored["decisoes"][0]["origem"], "fallback");
}

#[tokio::test]
async fn g4_takes_departments_active_org() {
    let scenario = Scenario::new("g4");
    scenario.department("Comercial");
    scenario.department("Suporte");
    let conversation = scenario.conversation();
    let globals = JevGates {
        g4: true,
        ..JevGates::default()
    };
    let jev = Arc::new(FakeJev::with_choices(choices(&[(
        "g4_departamento",
        "Suporte",
    )])));
    let engine = scenario.engine(globals, Some(engine_judge(Arc::clone(&jev), globals)));

    let trigger = scenario.say(conversation, "meu pedido chegou quebrado");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(
        summary.jev.as_ref().and_then(|jev| jev.choice(IdGate::G4)),
        Some("Suporte")
    );
    let request = &jev.requests()[0];
    assert_eq!(request.questions.len(), 1, "only the G4 is enabled");
    let rules = &request.questions["g4_departamento"].rubric;
    assert!(rules.contains_key("Comercial"));
    assert!(rules.contains_key("Suporte"));
    assert_eq!(
        request.state["politica"]["departamentos"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
}

#[tokio::test]
async fn state_has_maximum_ten_messages() {
    let state = JevState::new("cli")
        .with_messages((0..15).map(|i| JevMessage::from_customer(format!("m{i}"))));
    assert_eq!(state.messages.len(), 10);
    assert_eq!(state.messages[0].text, "m5");
    assert_eq!(state.last_message().map(|m| m.text.as_str()), Some("m14"));

    let long = JevState::new("cli").with_messages([JevMessage::from_customer("a".repeat(2000))]);
    assert!(long.messages[0].text.chars().count() <= 801);
}

#[tokio::test]
async fn engine_without_judge_answers_equal() {
    let scenario = Scenario::new("without-jev");
    let conversation = scenario.conversation();
    let engine = scenario.engine(JevGates::default(), None);

    let trigger = scenario.say(conversation, "bom dia");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(summary.jev.is_none());
    assert_eq!(scenario.last_turn(conversation).jev_json, "{}");
}

#[tokio::test]
async fn g4_without_departments_not_question() {
    let state = JevState::new("cli").with_messages([JevMessage::from_customer("oi")]);
    let jev = Arc::new(FakeJev::with_choices(BTreeMap::new()));
    let engine = engine_judge(
        Arc::clone(&jev),
        JevGates {
            g4: true,
            ..JevGates::default()
        },
    );

    let resultado = engine
        .evaluate(state, Some(poph_jev::eval::gate_override(IdGate::G4)))
        .await;

    assert_eq!(jev.calls(), 0);
    assert!(resultado.decisions.is_empty());
    let _ = G4;
}

struct SearchSlow(Duration);

impl KnowledgeSearcher for SearchSlow {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _query: String,
        _parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        let wait = self.0;
        Box::pin(async move {
            tokio::time::sleep(wait).await;
            Ok(Vec::new())
        })
    }
}

#[tokio::test]
async fn judge_search_run_together() {
    let scenario = Scenario::new("paralelo");
    let conversation = scenario.conversation();
    let jev = Arc::new(
        FakeJev::with_choices(choices(&[("g1_transferir", G1_CONTINUE)]))
            .with_delay(Duration::from_millis(300)),
    );
    let engine = scenario
        .engine(so_g1(), Some(engine_judge(Arc::clone(&jev), so_g1())))
        .with_search(Arc::new(SearchSlow(Duration::from_millis(300))));

    let trigger = scenario.say(conversation, "queria saber o prazo de entrega");
    let beginning = Instant::now();
    let summary = scenario.turn(&engine, conversation, trigger).await;
    let elapsed = beginning.elapsed();

    assert_eq!(summary.state, TurnState::Completed);
    assert!(summary.jev.is_some());
    assert!(
        elapsed < Duration::from_millis(520),
        "the turn took {elapsed:?}: search and Jev did not run together"
    );
}
