use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    CONFIRMATION_WINDOW, FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions,
    TurnSummary, window_with_g2,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, Message, Script, Usage};
use poph_jev::{
    FakeJev, G1_CONTINUE, G2_PROCESS, G2_WAIT, IdGate, JevEngine, JevOptions, JevState,
};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewMessage, NewOrg, Role, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, JevGates, MessageId, OrgId};

#[derive(Debug, Clone)]
struct Continuation {
    instant_ms: u64,
    text: String,
}

struct PauseVirtual {
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    now_ms: Mutex<u64>,
    waits: Mutex<Vec<Duration>>,
    continuations: Mutex<Vec<Continuation>>,
}

impl PauseVirtual {
    fn new(store: Arc<Store>, org: OrgId, conversation: ConversationId) -> Self {
        Self {
            store,
            org,
            conversation,
            now_ms: Mutex::new(0),
            waits: Mutex::new(Vec::new()),
            continuations: Mutex::new(Vec::new()),
        }
    }

    fn schedule(&self, delay_ms: u64, text: &str) {
        self.continuations
            .lock()
            .expect("agenda")
            .push(Continuation {
                instant_ms: delay_ms,
                text: text.to_owned(),
            });
    }

    fn waits(&self) -> Vec<Duration> {
        self.waits.lock().expect("esperas").clone()
    }

    fn wait_total(&self) -> Duration {
        self.waits().iter().copied().sum()
    }

    fn advance(&self, duration: Duration) {
        let mut now = self.now_ms.lock().expect("clock");
        *now = now.saturating_add(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX));
        let now = *now;
        let mut continuations = self.continuations.lock().expect("continuations");
        let mut pending = Vec::new();
        for continuation in continuations.drain(..) {
            if continuation.instant_ms <= now {
                self.store
                    .messages()
                    .write(
                        self.org,
                        NewMessage {
                            conversation_id: self.conversation,
                            direction: Direction::Inbound,
                            role: Role::User,
                            text: continuation.text,
                            attachments_json: "[]".to_owned(),
                            external_id: None,
                            turn_id: None,
                            origin: poph_store::Origin::Agent,
                            author_name: None,
                        },
                    )
                    .expect("records the client continuation");
            } else {
                pending.push(continuation);
            }
        }
        *continuations = pending;
    }
}

impl Pause for PauseVirtual {
    fn wait(&self, duration: Duration) -> FuturePause {
        self.waits.lock().expect("esperas").push(duration);
        self.advance(duration);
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
            "poph-hr30-{label}-{}-{}",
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
                    channel: "whatsapp".to_owned(),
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

    fn engine(
        &self,
        jev: Option<Arc<JevEngine>>,
        pause: Arc<PauseVirtual>,
        provider: Arc<FakeProvider>,
    ) -> TurnEngine {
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
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(pause);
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
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn provider() -> Arc<FakeProvider> {
    Arc::new(FakeProvider::with_scripts(vec![Script::Events(vec![
        LlmEvent::Text("Sure, how can I help?".to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            output: 5,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])]))
}

fn so_g2() -> JevGates {
    JevGates {
        g2: true,
        ..JevGates::default()
    }
}

fn engine_judge(jev: Arc<FakeJev>, gates: JevGates) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates, "jev-latest"))
}

fn engine_judge_with(jev: Arc<FakeJev>, gates: JevGates, options: JevOptions) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates, "jev-latest").with_options(options))
}

fn choice(question: &str, choice: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(question.to_owned(), choice.to_owned())])
}

const WINDOW: Duration = Duration::from_secs(2);
const TOLERANCIA: Duration = Duration::from_millis(150);

fn close_to(measured: Duration, expected: Duration) -> bool {
    measured <= expected && measured + TOLERANCIA >= expected
}

#[tokio::test]
async fn wait_more_stretches_window_groups_message_next() {
    let scenario = Scenario::new("esperar");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    pause.schedule(3000, "120 Flower Street — apt 3");

    let jev = Arc::new(FakeJev::with_choices(choice("g2_esperar", G2_WAIT)));
    let provider = provider();
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        Arc::clone(&provider),
    );

    let trigger = scenario.say(conversation, "I will give you my address");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), Duration::from_secs(4)),
        "the wait should have been a stretched window (4 s), it was {:?}",
        pause.wait_total()
    );
    assert_eq!(
        summary.messages.len(),
        2,
        "a mensagem seguinte entra na mesma janela"
    );
    assert_eq!(provider.received().len(), 1, "one call to the model");
    let request = &provider.received()[0];
    let client = request
        .messages
        .iter()
        .filter(|message| matches!(message, Message::User(_)))
        .count();
    assert_eq!(
        client, 2,
        "the prompt carries both client messages in the same turn"
    );
    assert_eq!(
        summary.jev.as_ref().and_then(|jev| jev.choice(IdGate::G2)),
        Some(G2_WAIT)
    );
}

#[tokio::test]
async fn message_new_during_wait_redoes_batch() {
    let scenario = Scenario::new("refaz");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    pause.schedule(3000, "the product I want is the blue one");

    let jev = Arc::new(FakeJev::with_choices(choice("g2_esperar", G2_WAIT)));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "queria saber do");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(summary.messages.len(), 2);
    assert_eq!(
        jev.calls(),
        2,
        "the batch is redone when the client speaks during the wait"
    );
    let last = jev.requests().pop().expect("there is a request");
    assert_eq!(
        last.state["conversa"]["mensagens"][1]["texto"],
        "the product I want is the blue one"
    );
}

#[tokio::test]
async fn process_now_shortens_wait() {
    let scenario = Scenario::new("processar");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(FakeJev::with_choices(choice("g2_esperar", G2_PROCESS)));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "do you serve on Sunday?");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        pause.wait_total() < WINDOW,
        "processing now must wait less than the fixed window, it waited {:?}",
        pause.wait_total()
    );
    assert!(
        pause.wait_total() <= CONFIRMATION_WINDOW
            && pause.wait_total() + TOLERANCIA >= CONFIRMATION_WINDOW,
        "the wait should have been the short confirmation, it was {:?}",
        pause.wait_total()
    );
    assert_eq!(jev.calls(), 1, "with no new message, a single batch");
    assert_eq!(summary.messages.len(), 1);
}

#[tokio::test]
async fn gate_disabled_keeps_window_fixed() {
    let scenario = Scenario::new("desligado");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let gates = JevGates {
        g1: true,
        ..JevGates::default()
    };
    let jev = Arc::new(FakeJev::with_choices(choice("g1_transferir", G1_CONTINUE)));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), gates)),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "bom dia");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(pause.waits().len(), 1);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "{:?}",
        pause.wait_total()
    );
    assert_eq!(jev.calls(), 1, "the G1 is still consulted");
    assert!(summary.jev.is_some());
}

#[tokio::test]
async fn without_judge_window_today() {
    let scenario = Scenario::new("without-jev");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let engine = scenario.engine(None, Arc::clone(&pause), provider());

    let trigger = scenario.say(conversation, "bom dia");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "{:?}",
        pause.wait_total()
    );
    assert!(summary.jev.is_none());
}

#[tokio::test]
async fn failure_judge_keeps_window_fixed() {
    let scenario = Scenario::new("failure");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(FakeJev::failing(poph_jev::JevError::Status {
        code: 503,
        reason: "Service Unavailable".to_owned(),
    }));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "me deixa ver aqui");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "{:?}",
        pause.wait_total()
    );
    let registration = summary.jev.expect("o turno registra a tentativa");
    assert!(registration.failed());
    assert_eq!(
        registration.choice(IdGate::G2),
        Some(G2_PROCESS),
        "fallback do G2"
    );
}

#[tokio::test]
async fn choice_out_options_keeps_window_fixed() {
    let scenario = Scenario::new("ambigua");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(FakeJev::with_choices(choice("g2_esperar", "talvez")));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "oi");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "{:?}",
        pause.wait_total()
    );
}

#[tokio::test]
async fn confidence_low_keeps_window_fixed() {
    let scenario = Scenario::new("confianca");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(FakeJev::new(|request: &poph_jev::JevRequest| {
        let mut replies = BTreeMap::new();
        for id in request.questions.keys() {
            let mut response = poph_jev::JevResponse {
                choice: Some(G2_WAIT.to_owned()),
                confidence: 0.4,
                ..poph_jev::JevResponse::default()
            };
            response.probabilities.insert(G2_WAIT.to_owned(), 0.4);
            replies.insert(id.clone(), response);
        }
        Ok(poph_jev::BatchResponse {
            answers: replies,
            ..poph_jev::BatchResponse::default()
        })
    }));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "me deixa ver");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "confidence 0.4 is fallback: fixed window, it was {:?}",
        pause.wait_total()
    );
}

#[tokio::test]
async fn deadline_judge_keeps_window_fixed() {
    let scenario = Scenario::new("prazo");
    let conversation = scenario.conversation();
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(
        FakeJev::with_choices(choice("g2_esperar", G2_WAIT)).with_delay(Duration::from_millis(250)),
    );
    let options = JevOptions {
        batch_timeout: Duration::from_millis(50),
        ..JevOptions::default()
    };
    let engine = scenario.engine(
        Some(engine_judge_with(Arc::clone(&jev), so_g2(), options)),
        Arc::clone(&pause),
        provider(),
    );

    let trigger = scenario.say(conversation, "hold on");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert!(
        close_to(pause.wait_total(), WINDOW),
        "{:?}",
        pause.wait_total()
    );
    let registration = summary.jev.expect("registra a tentativa");
    assert!(registration.failed());
}

#[tokio::test]
async fn conversation_transferred_not_answers_nor_query_judge() {
    let scenario = Scenario::new("transferida");
    let conversation = scenario.conversation();
    scenario
        .store
        .conversations()
        .transfer(
            scenario.org,
            conversation,
            None,
            Some("teste".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfere a conversa");

    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    let jev = Arc::new(FakeJev::with_choices(choice("g2_esperar", G2_WAIT)));
    let provider = provider();
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        Arc::clone(&provider),
    );

    let trigger = scenario.say(conversation, "hi, I am still here");
    let summary = scenario.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Skipped);
    assert!(summary.text.is_empty());
    assert_eq!(jev.calls(), 0, "does not even consult the Jev");
    assert!(
        provider.received().is_empty(),
        "does not even call the model"
    );
    assert!(
        pause.waits().is_empty(),
        "does not even wait for the window"
    );
    let messages = scenario
        .store
        .messages()
        .last_set(scenario.org, conversation, 10)
        .expect("reads the messages");
    assert!(messages.iter().any(|message| message.id == trigger));
}

#[test]
fn window_with_g2_respects_cap_fallback() {
    let base = Duration::from_secs(2);
    let cap = Duration::from_secs(8);
    let confirmation = CONFIRMATION_WINDOW;

    assert_eq!(
        window_with_g2(base, cap, confirmation, Some(G2_WAIT)),
        Duration::from_secs(4)
    );
    assert_eq!(
        window_with_g2(Duration::from_secs(6), cap, confirmation, Some(G2_WAIT)),
        cap,
        "esticar nunca passa do teto do PRD §6.3"
    );
    assert_eq!(
        window_with_g2(base, cap, confirmation, Some(G2_PROCESS)),
        confirmation
    );
    assert_eq!(window_with_g2(base, cap, confirmation, None), base);
    assert_eq!(
        window_with_g2(base, cap, confirmation, Some("opcao_desconhecida")),
        base
    );
}

#[derive(Debug, serde::Deserialize)]
struct CaseSet {
    #[serde(rename = "estado")]
    state: JevState,
    #[serde(rename = "esperado")]
    expected: String,
    #[serde(default)]
    #[serde(rename = "continuacao")]
    continuation: Option<ContinuationSet>,
}

#[derive(Debug, serde::Deserialize)]
struct ContinuationSet {
    #[serde(rename = "texto")]
    text: String,
    #[serde(rename = "atraso_ms")]
    delay_ms: u64,
}

fn read_set() -> Vec<CaseSet> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/jev/g2.jsonl");
    let text = std::fs::read_to_string(&path).expect("reads tests/jev/g2.jsonl");
    text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| serde_json::from_str(line).expect("caso do conjunto em JSON"))
        .collect()
}

fn text_case(case: &CaseSet) -> String {
    case.state
        .messages
        .iter()
        .rev()
        .find(|message| message.role == poph_jev::JevRole::Customer)
        .map(|message| message.text.clone())
        .unwrap_or_default()
}

async fn run_case(
    scenario: &Scenario,
    conversation: ConversationId,
    case: &CaseSet,
    decision: Option<&str>,
) -> (Arc<PauseVirtual>, TurnSummary) {
    let pause = Arc::new(PauseVirtual::new(
        Arc::clone(&scenario.store),
        scenario.org,
        conversation,
    ));
    if let Some(continuation) = &case.continuation {
        pause.schedule(continuation.delay_ms, &continuation.text);
    }
    let choices = match decision {
        Some(decided) => choice("g2_esperar", decided),
        None => BTreeMap::new(),
    };
    let jev = Arc::new(FakeJev::with_choices(choices));
    let engine = scenario.engine(
        Some(engine_judge(Arc::clone(&jev), so_g2())),
        Arc::clone(&pause),
        provider(),
    );
    let trigger = scenario.say(conversation, &text_case(case));
    let summary = scenario.turn(&engine, conversation, trigger).await;
    (pause, summary)
}

#[tokio::test]
async fn latency_smaller_complete_without_split_more_sentences() {
    let cases = read_set();
    assert!(
        cases.len() >= 60,
        "the G2 set needs at least 60 cases (it has {})",
        cases.len()
    );
    let scenario = Scenario::new("latencia");

    let completas: Vec<&CaseSet> = cases
        .iter()
        .filter(|case| case.expected == G2_PROCESS)
        .collect();
    assert!(
        completas.len() >= 30,
        "casos completos: {}",
        completas.len()
    );
    let mut sum_with = Duration::ZERO;
    let mut sum_without = Duration::ZERO;
    for case in &completas {
        let conversation = scenario.conversation();
        let (pause, summary) = run_case(&scenario, conversation, case, Some(G2_PROCESS)).await;
        assert_eq!(summary.state, TurnState::Completed);
        sum_with += pause.wait_total();

        let conversation = scenario.conversation();
        let (pause, summary) = run_case(&scenario, conversation, case, None).await;
        assert_eq!(summary.state, TurnState::Completed);
        sum_without += pause.wait_total();
    }
    let average_with = sum_with / u32::try_from(completas.len()).expect("casos");
    let average_without = sum_without / u32::try_from(completas.len()).expect("casos");
    println!(
        "complete messages ({}): average wait with G2 {:.0} ms × without G2 {:.0} ms",
        completas.len(),
        average_with.as_secs_f64() * 1000.0,
        average_without.as_secs_f64() * 1000.0
    );
    assert!(
        average_with < WINDOW,
        "with the G2 the wait should be shorter than the fixed window ({:?}), it was {:?}",
        WINDOW,
        average_with
    );
    assert!(average_with < average_without);

    let with_continuation: Vec<&CaseSet> = cases
        .iter()
        .filter(|case| case.continuation.is_some())
        .collect();
    assert!(
        with_continuation.len() >= 10,
        "cases with continuation: {}",
        with_continuation.len()
    );
    let mut starts_with = 0;
    let mut starts_without = 0;
    for case in &with_continuation {
        let conversation = scenario.conversation();
        let (_, summary) = run_case(&scenario, conversation, case, Some(&case.expected)).await;
        if summary.messages.len() < 2 {
            starts_with += 1;
        }

        let conversation = scenario.conversation();
        let (_, summary) = run_case(&scenario, conversation, case, None).await;
        if summary.messages.len() < 2 {
            starts_without += 1;
        }
    }
    let total = with_continuation.len() as f64;
    println!(
        "split sentences: with G2 {}/{} ({:.0}%) × without G2 {}/{} ({:.0}%)",
        starts_with,
        with_continuation.len(),
        100.0 * f64::from(starts_with) / total,
        starts_without,
        with_continuation.len(),
        100.0 * f64::from(starts_without) / total,
    );
    assert!(
        starts_with <= starts_without,
        "the G2 cannot split more sentences: {starts_with} × {starts_without}"
    );
}
