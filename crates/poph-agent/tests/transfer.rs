use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnEvent, TurnInput, TurnObserver, TurnOptions,
    TurnSummary,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Script, Usage};
use poph_jev::{
    ANIMAL_RISK, BatchResponse, FakeJev, G1_CONTINUE, G1_TRANSFER, HandoffGuidance, INGESTION_RISK,
    IdGate, JevEngine, JevRequest, JevResponse, NO_RISK, OTHER_RISK, RISK_QUESTION_ID,
};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewMessage, NewOrg, Page, Role, Store,
    TurnState,
};
use poph_types::{AgentId, ConversationId, JevGates, MessageId, OrgId};

const APROVADO_INGESTAO: &str = "⚠️ If someone swallowed or had contact with the product, seek \
medical help now or call SAMU (192) or the poison control line (0800 722 6001). Bring the product \
packaging. Do not induce vomiting and do not give anything to drink or eat without medical \
guidance.";
const APROVADO_ANIMAL: &str = "⚠️ Do not touch or try to catch the animal. Keep children and other \
people away from it and, if you can, close the door of the room. If someone was bitten, go to an \
emergency room now or call SAMU (192).";
const APPROVED_OTHER: &str = "⚠️ If someone is at health risk right now, call SAMU (192) or go to \
an emergency room without waiting for our answer.";
const APPROVED_AUTOMATIC: &str = "Your conversation has been transferred to a human attendant on \
our team, who will answer it here. 🙋";

const REPLY_MODEL: &str = "Hello! How can I help?";

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

#[derive(Default)]
struct Gravador {
    events: Vec<TurnEvent>,
}

impl TurnObserver for Gravador {
    fn event(&mut self, event: TurnEvent) {
        self.events.push(event);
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
    fn new(label: &str, handoff_active: bool) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr29-{label}-{}-{}",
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
        if handoff_active {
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
        }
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

    fn situations_handoff(&self, situations: &[&str]) {
        let current = self
            .store
            .agents()
            .get(self.org, self.agent)
            .expect("reads the agent");
        let json = serde_json::json!({ "situacoes_de_handoff": situations }).to_string();
        self.store
            .agents()
            .update(
                self.org,
                self.agent,
                current.version,
                AgentChange {
                    jev_json: Some(json),
                    ..AgentChange::default()
                },
            )
            .expect("ajusta o jev_json do agente");
    }

    fn engine(&self, jev: Option<Arc<JevEngine>>, guidance: HandoffGuidance) -> TurnEngine {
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
        .with_handoff(guidance);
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
        self.turn_observed(engine, conversation, trigger, &mut NoopObserver)
            .await
    }

    async fn turn_observed(
        &self,
        engine: &TurnEngine,
        conversation: ConversationId,
        trigger: MessageId,
        observer: &mut dyn TurnObserver,
    ) -> TurnSummary {
        engine
            .run(TurnInput::new(self.org, conversation, trigger), observer)
            .await
            .expect("o turno roda")
    }

    fn conversation_recorded(&self, conversation: ConversationId) -> Vec<(Role, String)> {
        self.store
            .messages()
            .last_set(self.org, conversation, 50)
            .expect("reads the messages")
            .into_iter()
            .map(|message| (message.role, message.text))
            .collect()
    }

    fn replies_agent(&self, conversation: ConversationId) -> Vec<String> {
        self.conversation_recorded(conversation)
            .into_iter()
            .filter(|(role, _)| *role == Role::Assistant)
            .map(|(_, text)| text)
            .collect()
    }

    fn status(&self, conversation: ConversationId) -> poph_store::ConversationStatus {
        self.store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation")
            .status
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

    fn audit(&self) -> Vec<poph_store::AuditEntry> {
        self.store
            .audit()
            .list(self.org, Page::with_limit(50))
            .expect("reads the audit")
    }

    fn reopen(&self, conversation: ConversationId) {
        let current = self
            .store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation");
        self.store
            .conversations()
            .reopen_audited(self.org, conversation, current.version, "teste".to_owned())
            .expect("reabre a conversa");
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

fn so_g1() -> JevGates {
    JevGates {
        g1: true,
        ..JevGates::default()
    }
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

fn jev(decision: &'static str, confidence: f64, risk: Option<(&'static str, f64)>) -> Arc<FakeJev> {
    Arc::new(FakeJev::new(move |request: &JevRequest| {
        let mut replies = BTreeMap::new();
        if request.questions.contains_key("g1_transferir") {
            replies.insert("g1_transferir".to_owned(), response(decision, confidence));
        }
        if request.questions.contains_key(RISK_QUESTION_ID)
            && let Some((kind, confidence)) = risk
        {
            replies.insert(RISK_QUESTION_ID.to_owned(), response(kind, confidence));
        }
        Ok(BatchResponse {
            answers: replies,
            tokens: 9,
            ..BatchResponse::default()
        })
    }))
}

fn engine_judge(jev: Arc<FakeJev>) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, so_g1(), "jev-latest"))
}

#[tokio::test]
async fn transfers_with_guidance_not_calls_model() {
    let scenario = Scenario::new("orientacao", true);
    scenario.situations_handoff(&["risk with a product"]);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.95, Some((INGESTION_RISK, 0.9)));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev))),
        HandoffGuidance::default(),
    );

    let trigger = scenario.say(conversation, "my son swallowed the bait poison, what now?");
    let mut observer = Gravador::default();
    let summary = scenario
        .turn_observed(&engine, conversation, trigger, &mut observer)
        .await;

    assert!(
        scenario.provider.received().is_empty(),
        "a transferred conversation cannot call the LLM"
    );
    assert_eq!(summary.state, TurnState::Completed);
    let expected = format!("{APROVADO_INGESTAO}\n\n{APPROVED_AUTOMATIC}");
    assert_eq!(summary.text, expected);
    assert_eq!(
        summary.end_reason.as_deref(),
        Some("transferred to a human")
    );

    assert_eq!(scenario.replies_agent(conversation), vec![expected.clone()]);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Transferred
    );
    let pending = scenario
        .store
        .outbox()
        .list_pending(scenario.org, 10)
        .expect("lista a outbox");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, "text");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&pending[0].content_json)
            .expect("content is JSON")["text"],
        expected
    );

    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value =
        serde_json::from_str(&turn.jev_json).expect("jev_json is JSON");
    assert_eq!(stored["decisoes"][0]["gate"], "g1");
    assert_eq!(stored["decisoes"][0]["escolha"], G1_TRANSFER);
    assert_eq!(stored["risco"]["tipo"], INGESTION_RISK);
    assert_eq!(turn.state, TurnState::Completed);

    let records = scenario.audit();
    let transfer = records
        .iter()
        .find(|registration| registration.action == "transfer")
        .expect("the transfer is audited");
    assert_eq!(transfer.actor_kind, "system");
    assert_eq!(transfer.entity, "conversation");
    assert_eq!(
        transfer.entity_id.as_deref(),
        Some(conversation.to_string().as_str())
    );
    let detail: serde_json::Value =
        serde_json::from_str(&transfer.detail_json).expect("detail is JSON");
    assert_eq!(detail["gate"], "g1");
    assert_eq!(detail["risco"], INGESTION_RISK);

    assert!(
        observer.events.iter().any(|event| matches!(
            event,
            TurnEvent::Handoff {
                guidance: true,
                risk_kind: Some(kind),
                ..
            } if kind == INGESTION_RISK
        )),
        "the transfer event is missing: {:?}",
        observer.events
    );
    let requests = jev.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[1].questions.keys().collect::<Vec<_>>(),
        vec![RISK_QUESTION_ID]
    );
    assert_eq!(requests[1].state["canal"], "cli");
}

#[tokio::test]
async fn others_two_kinds_risk_use_texts_approved() {
    for (kind, aprovado) in [(ANIMAL_RISK, APROVADO_ANIMAL), (OTHER_RISK, APPROVED_OTHER)] {
        let scenario = Scenario::new(&format!("tipo-{kind}"), true);
        let conversation = scenario.conversation();
        let jev = jev(G1_TRANSFER, 0.95, Some((kind, 0.8)));
        let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());
        let trigger = scenario.say(conversation, "there is a scorpion in my son crib");
        let summary = scenario.turn(&engine, conversation, trigger).await;
        assert_eq!(
            summary.text,
            format!("{aprovado}\n\n{APPROVED_AUTOMATIC}"),
            "wrong text for {kind}"
        );
    }
}

#[tokio::test]
async fn transferred_not_answers_until_reopen() {
    let scenario = Scenario::new("reabrir", true);
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::new(|request: &JevRequest| {
        let last = request.state["conversa"]["mensagens"]
            .as_array()
            .and_then(|messages| messages.last())
            .and_then(|message| message["texto"].as_str())
            .unwrap_or("")
            .to_owned();
        let mut replies = BTreeMap::new();
        if request.questions.contains_key("g1_transferir") {
            let choice = if last.contains("snake") {
                G1_TRANSFER
            } else {
                G1_CONTINUE
            };
            replies.insert("g1_transferir".to_owned(), response(choice, 0.95));
        }
        if request.questions.contains_key(RISK_QUESTION_ID) {
            replies.insert(RISK_QUESTION_ID.to_owned(), response(ANIMAL_RISK, 0.9));
        }
        Ok(BatchResponse {
            answers: replies,
            tokens: 9,
            ..BatchResponse::default()
        })
    }));
    let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());

    let trigger = scenario.say(
        conversation,
        "I want to talk to a person, there is a snake here",
    );
    let first = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(first.state, TurnState::Completed);
    assert_eq!(scenario.provider.received().len(), 0);

    let second_trigger = scenario.say(conversation, "anyone there?");
    let second = scenario.turn(&engine, conversation, second_trigger).await;
    assert_eq!(second.state, TurnState::Skipped);
    assert!(
        second.error.unwrap_or_default().contains("transferred"),
        "the ignored turn reason says the conversation is transferred"
    );
    assert_eq!(scenario.provider.received().len(), 0);
    let texts: Vec<String> = scenario
        .conversation_recorded(conversation)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(texts.contains(&"anyone there?".to_owned()));

    scenario.reopen(conversation);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Open
    );
    let third_trigger = scenario.say(conversation, "e o prazo de entrega?");
    let third_one = scenario.turn(&engine, conversation, third_trigger).await;
    assert_eq!(third_one.state, TurnState::Completed);
    assert_eq!(third_one.text, REPLY_MODEL);
    assert_eq!(scenario.provider.received().len(), 1);
}

#[tokio::test]
async fn error_question_risk_transfers_with_message_automatic() {
    let scenario = Scenario::new("risco-erro", true);
    let conversation = scenario.conversation();
    let jev = Arc::new(FakeJev::new(|request: &JevRequest| {
        if request.questions.contains_key(RISK_QUESTION_ID) {
            return Err(poph_jev::JevError::Status {
                code: 503,
                reason: "Service Unavailable".to_owned(),
            });
        }
        let mut replies = BTreeMap::new();
        replies.insert("g1_transferir".to_owned(), response(G1_TRANSFER, 0.99));
        Ok(BatchResponse {
            answers: replies,
            tokens: 9,
            ..BatchResponse::default()
        })
    }));
    let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());

    let trigger = scenario.say(conversation, "quero um atendente");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, APPROVED_AUTOMATIC);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Transferred
    );
    assert_eq!(
        scenario.replies_agent(conversation),
        vec![APPROVED_AUTOMATIC.to_owned()]
    );
    assert!(scenario.provider.received().is_empty());
    let turn = scenario.last_turn(conversation);
    let stored: serde_json::Value = serde_json::from_str(&turn.jev_json).expect("JSON");
    assert!(stored["risco"]["failure"].as_str().is_some());
}

#[tokio::test]
async fn deadline_question_risk_suppresses_guidance() {
    let scenario = Scenario::new("risco-prazo", true);
    let conversation = scenario.conversation();
    let jev = Arc::new(
        FakeJev::with_choices(BTreeMap::from([
            ("g1_transferir".to_owned(), G1_TRANSFER.to_owned()),
            (RISK_QUESTION_ID.to_owned(), INGESTION_RISK.to_owned()),
        ]))
        .with_delay(Duration::from_millis(200)),
    );
    let guidance = HandoffGuidance::default().with_timeout(Duration::from_millis(20));
    let engine = scenario.engine(Some(engine_judge(jev)), guidance);

    let trigger = scenario.say(conversation, "meu filho tomou o veneno");
    let beginning = Instant::now();
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert!(beginning.elapsed() < Duration::from_secs(5));

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, APPROVED_AUTOMATIC);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Transferred
    );
}

#[tokio::test]
async fn without_risk_reliable_sends_message_automatic() {
    for (label, risk) in [
        ("nenhum", (NO_RISK, 0.99)),
        ("confianca-baixa", (INGESTION_RISK, 0.2)),
    ] {
        let scenario = Scenario::new(&format!("risco-{label}"), true);
        let conversation = scenario.conversation();
        let jev = jev(G1_TRANSFER, 0.95, Some(risk));
        let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());
        let trigger = scenario.say(conversation, "I want to speak to the attendant, please");
        let summary = scenario.turn(&engine, conversation, trigger).await;
        assert_eq!(summary.text, APPROVED_AUTOMATIC, "caso {label}");
        assert_eq!(
            scenario.status(conversation),
            poph_store::ConversationStatus::Transferred
        );
    }
}

#[tokio::test]
async fn guidance_disabled_not_does_second_question() {
    let scenario = Scenario::new("orientacao-desligada", true);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.95, Some((INGESTION_RISK, 0.9)));
    let guidance = HandoffGuidance {
        active: false,
        ..HandoffGuidance::default()
    };
    let engine = scenario.engine(Some(engine_judge(Arc::clone(&jev))), guidance);

    let trigger = scenario.say(conversation, "I want to talk to someone");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.text, APPROVED_AUTOMATIC);
    assert_eq!(jev.requests().len(), 1, "only the turn batch was called");
    assert_eq!(jev.calls(), 1);
}

#[tokio::test]
async fn text_empty_configuration_not_guides() {
    let scenario = Scenario::new("texto-vazio", true);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.95, Some((INGESTION_RISK, 0.9)));
    let guidance = HandoffGuidance::default().with_text(INGESTION_RISK, "");
    let engine = scenario.engine(Some(engine_judge(jev)), guidance);

    let trigger = scenario.say(conversation, "meu filho engoliu o veneno");
    let summary = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(summary.text, APPROVED_AUTOMATIC);
}

#[tokio::test]
async fn g1_disabled_not_transfers() {
    let scenario = Scenario::new("g1-desligado", true);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.99, Some((INGESTION_RISK, 0.99)));
    let evaluator = Arc::new(JevEngine::new(jev, JevGates::default(), "jev-latest"));
    let engine = scenario.engine(Some(evaluator), HandoffGuidance::default());

    let trigger = scenario.say(conversation, "I want to speak to a human attendant");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, REPLY_MODEL);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Open
    );
    assert_eq!(scenario.provider.received().len(), 1);
    assert!(summary.jev.is_none() || summary.jev.as_ref().unwrap().decisions.is_empty());
}

#[tokio::test]
async fn agent_without_handoff_not_transfers() {
    let scenario = Scenario::new("without-handoff", false);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.99, Some((INGESTION_RISK, 0.99)));
    let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());

    let trigger = scenario.say(conversation, "I want to speak to a human attendant");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.text, REPLY_MODEL);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Open
    );
}

#[tokio::test]
async fn g1_continue_answers_normally() {
    let scenario = Scenario::new("continuar", true);
    let conversation = scenario.conversation();
    let jev = jev(G1_CONTINUE, 0.99, None);
    let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());

    let trigger = scenario.say(conversation, "what is the delivery deadline?");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.text, REPLY_MODEL);
    assert_eq!(
        scenario.status(conversation),
        poph_store::ConversationStatus::Open
    );
    assert_eq!(
        summary
            .jev
            .as_ref()
            .and_then(|item| item.choice(IdGate::G1)),
        Some(G1_CONTINUE)
    );
    assert_eq!(scenario.provider.received().len(), 1);
    assert!(
        !scenario
            .audit()
            .iter()
            .any(|registration| registration.action == "transfer")
    );
}

#[tokio::test]
async fn transfer_keeps_department_agent() {
    let scenario = Scenario::new("departamento", true);
    let default = scenario
        .store
        .departments()
        .create(
            scenario.org,
            poph_store::NewDepartment {
                name: "Human service".to_owned(),
                description: String::new(),
            },
        )
        .expect("cria o departamento")
        .id;
    let current = scenario
        .store
        .agents()
        .get(scenario.org, scenario.agent)
        .expect("reads the agent");
    scenario
        .store
        .agents()
        .update(
            scenario.org,
            scenario.agent,
            current.version,
            AgentChange {
                handoff_department: Some(default),
                ..AgentChange::default()
            },
        )
        .expect("define o departamento humano");

    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.95, Some((ANIMAL_RISK, 0.9)));
    let engine = scenario.engine(Some(engine_judge(jev)), HandoffGuidance::default());
    let trigger = scenario.say(conversation, "there is a spider in the bedroom");
    scenario.turn(&engine, conversation, trigger).await;

    let stored = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.target_department, Some(default));
}

#[tokio::test]
async fn second_question_not_uses_cache_batch() {
    let scenario = Scenario::new("cache", true);
    let conversation = scenario.conversation();
    let jev = jev(G1_TRANSFER, 0.95, Some((INGESTION_RISK, 0.9)));
    let evaluator = engine_judge(Arc::clone(&jev));
    let engine = scenario.engine(Some(evaluator), HandoffGuidance::default());

    let trigger = scenario.say(conversation, "engoliu o produto");
    scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(jev.requests().len(), 2);
    assert_eq!(
        jev.requests()[1].questions.keys().collect::<Vec<_>>(),
        vec![RISK_QUESTION_ID]
    );
    assert_eq!(
        jev.requests()[0].state["conversa"],
        jev.requests()[1].state["conversa"]
    );
}
