use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, Usage};
use poph_jev::{
    BatchResponse, FakeJev, G1_TRANSFER, HandoffGuidance, IdGate, JevEngine, JevRequest,
    JevResponse,
};
use poph_store::{
    AgentChange, DepartmentChange, Direction, NewAgent, NewConversation, NewDepartment, NewMessage,
    NewOrg, Page, Role, Status, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, DepartmentId, JevGates, MessageId, OrgId};

const REPLY_MODEL: &str = "Hello! How can I help?";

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
    provider: Arc<FakeProvider>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr32-{label}-{}-{}",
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
        let current = store.agents().get(org, agent).expect("reads the agent");
        store
            .agents()
            .update(
                org,
                agent,
                current.version,
                AgentChange {
                    handoff_active: Some(true),
                    ..AgentChange::default()
                },
            )
            .expect("liga o handoff");
        let provider = Arc::new(FakeProvider::with_scripts(
            (0..8).map(|_| script(REPLY_MODEL)).collect(),
        ));
        Self {
            folder,
            store,
            org,
            agent,
            provider,
        }
    }

    fn department(&self, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                self.org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria o departamento")
            .id
    }

    fn department_in(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("cria o departamento")
            .id
    }

    fn other_org(&self) -> OrgId {
        self.store
            .orgs()
            .create(NewOrg {
                name: "Other org".to_owned(),
                slug: format!("other-{}", AgentId::generate()),
                config_json: "{}".to_owned(),
            })
            .expect("creates the other org")
            .id
    }

    fn desativar(&self, department: DepartmentId) {
        let current = self
            .store
            .departments()
            .get(self.org, department)
            .expect("reads the department");
        self.store
            .departments()
            .update(
                self.org,
                department,
                current.version,
                DepartmentChange {
                    status: Some(Status::Inactive),
                    ..DepartmentChange::default()
                },
            )
            .expect("desativa o departamento");
    }

    fn delete(&self, department: DepartmentId) {
        self.store
            .departments()
            .delete(self.org, department)
            .expect("apaga o departamento");
    }

    fn define_default(&self, department: DepartmentId) {
        let current = self
            .store
            .agents()
            .get(self.org, self.agent)
            .expect("agente");
        self.store
            .agents()
            .update(
                self.org,
                self.agent,
                current.version,
                AgentChange {
                    handoff_department: Some(department),
                    ..AgentChange::default()
                },
            )
            .expect("sets the transfer department");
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

    fn engine(&self, jev: Option<Arc<JevEngine>>) -> TurnEngine {
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let mut engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            Arc::clone(&self.provider) as Arc<dyn poph_core::llm::LlmProvider>,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(NoWait))
        .with_handoff(HandoffGuidance::default());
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
    ) -> poph_agent::turn::TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }

    fn conversation_recorded(&self, conversation: ConversationId) -> poph_store::Conversation {
        self.store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation")
    }

    fn last_turn(&self, conversation: ConversationId) -> poph_store::Turn {
        self.store
            .turns()
            .list(self.org, conversation, Page::with_limit(20))
            .expect("lista os turnos")
            .into_iter()
            .next_back()
            .expect("there is a recorded turn")
    }

    fn audit_transfer(&self) -> serde_json::Value {
        let registration = self
            .store
            .audit()
            .list(self.org, Page::with_limit(50))
            .expect("reads the audit")
            .into_iter()
            .find(|registration| registration.action == "transfer")
            .expect("the transfer is audited");
        serde_json::from_str(&registration.detail_json).expect("detail is JSON")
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

fn response(choice: &str, confidence: f64) -> JevResponse {
    let mut item = JevResponse {
        choice: Some(choice.to_owned()),
        confidence,
        ..JevResponse::default()
    };
    item.probabilities.insert(choice.to_owned(), confidence);
    item
}

fn jev(department: Option<(&'static str, f64)>, veio_o_g4: bool) -> Arc<FakeJev> {
    Arc::new(FakeJev::new(move |request: &JevRequest| {
        let mut replies = BTreeMap::new();
        if request.questions.contains_key(IdGate::G1.question_id()) {
            replies.insert(
                IdGate::G1.question_id().to_owned(),
                response(G1_TRANSFER, 0.96),
            );
        }
        if veio_o_g4
            && request.questions.contains_key(IdGate::G4.question_id())
            && let Some((name, confidence)) = department
        {
            replies.insert(
                IdGate::G4.question_id().to_owned(),
                response(name, confidence),
            );
        }
        Ok(BatchResponse {
            answers: replies,
            tokens: 11,
            ..BatchResponse::default()
        })
    }))
}

fn engine_judge(jev: Arc<FakeJev>, with_g4: bool) -> Arc<JevEngine> {
    let gates = JevGates {
        g1: true,
        g4: with_g4,
        ..JevGates::default()
    };
    Arc::new(JevEngine::new(jev, gates, "jev-latest"))
}

#[tokio::test]
async fn g4_sends_conversation_for_department_chosen() {
    let scenario = Scenario::new("escolha-valida");
    let default = scenario.department("Human service");
    let selected = scenario.department("Financeiro");
    scenario.define_default(default);
    let conversation = scenario.conversation();
    let jev = jev(Some(("Financeiro", 0.93)), true);
    let engine = scenario.engine(Some(engine_judge(jev, true)));

    let trigger = scenario.say(conversation, "you charged my card twice");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        scenario.provider.received().is_empty(),
        "transferred does not call the model"
    );
    let stored = scenario.conversation_recorded(conversation);
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(selected));

    let detail = scenario.audit_transfer();
    assert_eq!(detail["departamento_origem"], "g4");
    assert_eq!(detail["departamento_escolhido_pelo_jev"], "Financeiro");
    assert_eq!(detail["departamento"], selected.to_string());
    assert_eq!(detail["departamento_motivo"], serde_json::Value::Null);

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert_eq!(stored["transferencia"]["origem"], "g4");
    assert_eq!(
        stored["transferencia"]["departamento"],
        selected.to_string()
    );
    let g4 = stored["decisoes"]
        .as_array()
        .expect("decisions")
        .iter()
        .find(|decision| decision["gate"] == "g4")
        .expect("o G4 decidiu no turno");
    assert_eq!(g4["escolha"], "Financeiro");
}

#[tokio::test]
async fn choice_equal_default_continues_coming_g4() {
    let scenario = Scenario::new("escolha-igual");
    let default = scenario.department("Suporte");
    scenario.department("Comercial");
    scenario.define_default(default);
    let conversation = scenario.conversation();
    let engine = scenario.engine(Some(engine_judge(jev(Some(("Suporte", 0.9)), true), true)));
    let trigger = scenario.say(conversation, "o produto chegou quebrado");
    scenario.turn(&engine, conversation, trigger).await;

    let detail = scenario.audit_transfer();
    assert_eq!(detail["departamento_origem"], "g4");
    assert_eq!(detail["departamento"], default.to_string());
}

#[tokio::test]
async fn department_other_org_falls_default() {
    let scenario = Scenario::new("other-org");
    let default = scenario.department("Human service");
    scenario.department("Comercial");
    scenario.define_default(default);
    scenario.department_in(scenario.other_org(), "Legal");

    let conversation = scenario.conversation();
    let engine = scenario.engine(Some(engine_judge(jev(Some(("Legal", 0.97)), true), true)));
    let trigger = scenario.say(conversation, "quero falar do contrato");
    scenario.turn(&engine, conversation, trigger).await;

    let stored = scenario.conversation_recorded(conversation);
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(default));
    let detail = scenario.audit_transfer();
    assert_eq!(detail["departamento_origem"], "default");
    assert!(
        detail["departamento_motivo"]
            .as_str()
            .unwrap_or_default()
            .contains("is not an active department"),
        "motivo: {detail}"
    );
}

#[tokio::test]
async fn department_inactive_falls_default() {
    let scenario = Scenario::new("inativo");
    let default = scenario.department("Human service");
    let desativado = scenario.department("Fiscal");
    scenario.department("Comercial");
    scenario.define_default(default);
    scenario.desativar(desativado);

    let conversation = scenario.conversation();
    let engine = scenario.engine(Some(engine_judge(jev(Some(("Fiscal", 0.95)), true), true)));
    let trigger = scenario.say(conversation, "preciso da nota fiscal da compra");
    scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(
        scenario
            .conversation_recorded(conversation)
            .target_department,
        Some(default)
    );
}

#[tokio::test]
async fn department_deleted_falls_default() {
    let scenario = Scenario::new("apagado");
    let default = scenario.department("Human service");
    let deleted = scenario.department("Logistics");
    scenario.department("Comercial");
    scenario.define_default(default);
    scenario.delete(deleted);

    let conversation = scenario.conversation();
    let engine = scenario.engine(Some(engine_judge(
        jev(Some(("Logistics", 0.95)), true),
        true,
    )));
    let trigger = scenario.say(conversation, "my order did not arrive");
    scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(
        scenario
            .conversation_recorded(conversation)
            .target_department,
        Some(default)
    );
}

#[test]
fn database_not_leaves_two_departments_with_same_name() {
    let scenario = Scenario::new("nome-unico");
    scenario.department("Financeiro");
    let error = scenario
        .store
        .departments()
        .create(
            scenario.org,
            NewDepartment {
                name: "FINANCEIRO".to_owned(),
                description: String::new(),
            },
        )
        .expect_err("a repeated name (case-insensitive) should be refused");
    assert!(
        error.to_string().contains("already exists"),
        "erro inesperado: {error}"
    );
}

#[tokio::test]
async fn abstention_g4_falls_default_without_lock_turn() {
    type Case = (&'static str, Option<(&'static str, f64)>, bool);
    let cases: [Case; 3] = [
        ("outside-the-options", Some(("Marketing", 0.99)), true),
        ("without-response", None, false),
        ("confianca-baixa", Some(("Comercial", 0.41)), true),
    ];
    for (label, department, veio) in cases {
        let scenario = Scenario::new(label);
        let default = scenario.department("Human service");
        scenario.department("Comercial");
        scenario.define_default(default);
        let conversation = scenario.conversation();
        let engine = scenario.engine(Some(engine_judge(jev(department, veio), true)));
        let trigger = scenario.say(conversation, "I want to talk to someone about the order");
        let summary = scenario.turn(&engine, conversation, trigger).await;

        assert_eq!(summary.state, TurnState::Completed, "caso {label}");
        assert_eq!(
            scenario
                .conversation_recorded(conversation)
                .target_department,
            Some(default),
            "caso {label}"
        );
        let detail = scenario.audit_transfer();
        assert_eq!(detail["departamento_origem"], "default", "caso {label}");
        assert!(
            detail["departamento_motivo"].as_str().is_some(),
            "caso {label} precisa registrar o motivo da recusa"
        );
    }
}

#[tokio::test]
async fn judge_out_ar_not_locks_turn() {
    let scenario = Scenario::new("jev-fora");
    let default = scenario.department("Human service");
    scenario.department("Comercial");
    scenario.define_default(default);
    let conversation = scenario.conversation();

    let jev = Arc::new(
        FakeJev::with_choices(BTreeMap::from([(
            IdGate::G1.question_id().to_owned(),
            G1_TRANSFER.to_owned(),
        )]))
        .with_delay(Duration::from_millis(400)),
    );
    let evaluator = Arc::new(
        JevEngine::new(
            jev,
            JevGates {
                g1: true,
                g4: true,
                ..JevGates::default()
            },
            "jev-latest",
        )
        .with_options(poph_jev::JevOptions {
            batch_timeout: Duration::from_millis(50),
            ..poph_jev::JevOptions::default()
        }),
    );
    let engine = scenario.engine(Some(evaluator));
    let trigger = scenario.say(conversation, "I want to speak to an attendant");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(
        scenario.conversation_recorded(conversation).status,
        poph_store::ConversationStatus::Open
    );
    assert_eq!(summary.text, REPLY_MODEL);
}

#[tokio::test]
async fn g4_disabled_behaviour_today() {
    let scenario = Scenario::new("desligado");
    let default = scenario.department("Human service");
    scenario.department("Comercial");
    scenario.define_default(default);
    let conversation = scenario.conversation();
    let jev = jev(Some(("Comercial", 0.99)), true);
    let evaluator = engine_judge(Arc::clone(&jev), false);
    let engine = scenario.engine(Some(evaluator));

    let trigger = scenario.say(conversation, "I want to speak to an attendant");
    scenario.turn(&engine, conversation, trigger).await;

    let stored = scenario.conversation_recorded(conversation);
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(default));

    let requests = jev.requests();
    assert!(
        requests
            .iter()
            .all(|request| !request.questions.contains_key(IdGate::G4.question_id())),
        "a disabled G4 cannot ask the department"
    );
    let detail = scenario.audit_transfer();
    assert_eq!(detail["departamento"], default.to_string());
    assert_eq!(detail["departamento_origem"], "default");
    assert_eq!(
        detail["departamento_escolhido_pelo_jev"],
        serde_json::Value::Null
    );

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    let gates: Vec<&str> = stored["decisoes"]
        .as_array()
        .expect("decisions")
        .iter()
        .filter_map(|decision| decision["gate"].as_str())
        .collect();
    assert_eq!(
        gates,
        vec!["g1"],
        "only the G1 decides with the G4 disabled"
    );
    assert_eq!(stored["transferencia"]["origem"], "default");
    assert_eq!(stored["transferencia"]["departamento"], default.to_string());
    assert_eq!(
        stored["transferencia"]["reason"],
        serde_json::Value::Null,
        "a disabled G4 does not invent a fallback reason"
    );
}

#[tokio::test]
async fn without_default_configured_transfers_without_department() {
    let scenario = Scenario::new("without-default");
    scenario.department("Comercial");
    let conversation = scenario.conversation();
    for (label, with_g4) in [("desligado", false), ("ligado-recusado", true)] {
        let jev = jev(Some(("Marketing", 0.97)), true);
        let engine = scenario.engine(Some(engine_judge(jev, with_g4)));
        let trigger = scenario.say(conversation, "I want to talk to a person");
        scenario.turn(&engine, conversation, trigger).await;
        let stored = scenario.conversation_recorded(conversation);
        assert_eq!(
            stored.status,
            poph_store::ConversationStatus::Transferred,
            "caso {label}"
        );
        assert_eq!(stored.target_department, None, "caso {label}");
        scenario
            .store
            .conversations()
            .reopen_audited(
                scenario.org,
                conversation,
                stored.version,
                "teste".to_owned(),
            )
            .expect("reabre");
    }
}

#[tokio::test]
async fn choice_department_not_changes_text_client() {
    let scenario = Scenario::new("texto");
    let default = scenario.department("Human service");
    scenario.department("Financeiro");
    scenario.define_default(default);
    let conversation = scenario.conversation();
    let engine = scenario.engine(Some(engine_judge(
        jev(Some(("Financeiro", 0.95)), true),
        true,
    )));
    let trigger = scenario.say(
        conversation,
        "I want to speak to an attendant about the charge",
    );
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(summary.text, HandoffGuidance::default().automatic_message);
}
