use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmError, LlmEvent, Script, Usage};
use poph_jev::{BatchResponse, FakeJev, JevEngine, JevError, JevResponse as ReplyJudge};
use poph_store::{
    AgentChange, Direction, NewAgent, NewConversation, NewMessage, Page, Role, Store, TurnState,
};
use poph_types::{ConversationId, JevGates, MessageId, OrgId, StructuredInstructions};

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
    conversa: ConversationId,
    metrics: MetricsTurn,
}

impl Scenario {
    fn new(label: &str) -> Self {
        Self::with_judge_json(label, "")
    }

    fn with_judge_json(label: &str, jev_json: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr34-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("pasta do teste");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("abre o banco"),
        );
        let org = store
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}-{}-{}", std::process::id(), fastrand()),
                config_json: "{}".to_owned(),
            })
            .expect("cria a org")
            .id;
        let agente = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}-{}", fastrand()),
                    grouping_window_ms: 0,
                    ..NewAgent::default()
                },
            )
            .expect("cria o agente");
        let structured = StructuredInstructions::default();
        store
            .instructions()
            .save(
                org,
                agente.id,
                0,
                &structured.to_json(),
                "# Bia\n\nYou are the store attendant.",
                true,
            )
            .expect("writes the instructions");
        if !jev_json.is_empty() {
            store
                .agents()
                .update(
                    org,
                    agente.id,
                    agente.version,
                    AgentChange {
                        jev_json: Some(jev_json.to_owned()),
                        ..AgentChange::default()
                    },
                )
                .expect("grava o jev_json do agente");
        }
        let conversa = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agente.id,
                    integration_id: None,
                    canal: "cli".to_owned(),
                    peer_externo: None,
                    target_department: None,
                },
            )
            .expect("abre a conversa")
            .id;
        Self {
            folder,
            store,
            org,
            conversa,
            metrics: MetricsTurn::own(),
        }
    }

    fn say(&self, texto: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: self.conversa,
                    direction: Direction::Inbound,
                    role: Role::User,
                    texto: texto.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agente,
                    author_name: None,
                },
            )
            .expect("grava a mensagem")
            .id
    }

    fn engine(
        &self,
        scripts: Vec<Script>,
        jev: Option<Arc<JevEngine>>,
    ) -> (TurnEngine, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(scripts));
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
            fake.clone(),
            TurnOptions::default(),
            self.metrics.clone(),
        )
        .with_pause(Arc::new(NoWait))
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        });
        if let Some(jev) = jev {
            engine = engine.with_jev(jev);
        }
        (engine, fake)
    }

    async fn turno(&self, engine: &TurnEngine, gatilho: MessageId) -> TurnSummary {
        engine
            .run(
                TurnInput::new(self.org, self.conversa, gatilho),
                &mut NoopObserver,
            )
            .await
            .expect("o turno roda")
    }

    fn outputs(&self) -> Vec<String> {
        self.store
            .messages()
            .list(self.org, self.conversa, Page::with_limit(200))
            .expect("lista as mensagens")
            .into_iter()
            .filter(|mensagem| mensagem.direction == Direction::Outbound)
            .map(|mensagem| mensagem.texto)
            .collect()
    }

    fn queue(&self) -> Vec<String> {
        self.store
            .outbox()
            .list_pending(self.org, 50)
            .expect("lists the output queue")
            .into_iter()
            .map(|item| item.content_json)
            .collect()
    }

    fn turn_stored(&self, turno: &TurnSummary) -> String {
        self.store
            .turns()
            .get(self.org, turno.turno)
            .expect("reads the turn")
            .jev_json
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn fastrand() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_nanos() as u64)
        .unwrap_or(0)
}

fn script_text(texto: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Texto(texto.to_owned()),
        LlmEvent::Usage(Usage {
            input: 100,
            saida: 10,
        }),
        LlmEvent::Fim(FinishReason::Completed),
    ])
}

fn so_g6() -> JevGates {
    JevGates {
        g6: true,
        ..JevGates::default()
    }
}

type ReplyScripted = (&'static str, f64);

fn judge_by_text(table: &[(&str, ReplyScripted)]) -> Arc<FakeJev> {
    let table: Vec<(String, String, f64)> = table
        .iter()
        .map(|(texto, (choice, confidence))| {
            ((*texto).to_owned(), (*choice).to_owned(), *confidence)
        })
        .collect();
    Arc::new(FakeJev::new(move |request| {
        let candidate = request.estado["resposta_candidata"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let mut replies = BTreeMap::new();
        if let Some((_, choice, confidence)) =
            table.iter().find(|(texto, _, _)| *texto == candidate)
        {
            replies.insert(
                "g6_revisao".to_owned(),
                ReplyJudge {
                    choice: Some(choice.clone()),
                    confidence: *confidence,
                    ..ReplyJudge::default()
                },
            );
        }
        Ok(BatchResponse {
            answers: replies,
            tokens: 20,
            ..BatchResponse::default()
        })
    }))
}

fn judge_out() -> Arc<FakeJev> {
    Arc::new(FakeJev::new(|_request: &poph_jev::JevRequest| {
        Err(JevError::Status {
            code: 503,
            motivo: "Service Unavailable".to_owned(),
        })
    }))
}

fn judge_failure_second(first: ReplyScripted) -> Arc<FakeJev> {
    let calls = Arc::new(AtomicU64::new(0));
    Arc::new(FakeJev::new(move |_request: &poph_jev::JevRequest| {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        if call > 0 {
            return Err(JevError::Status {
                code: 503,
                motivo: "Service Unavailable".to_owned(),
            });
        }
        let mut replies = BTreeMap::new();
        replies.insert(
            "g6_revisao".to_owned(),
            ReplyJudge {
                choice: Some(first.0.to_owned()),
                confidence: first.1,
                ..ReplyJudge::default()
            },
        );
        Ok(BatchResponse {
            answers: replies,
            tokens: 20,
            ..BatchResponse::default()
        })
    }))
}

fn engine_judge(jev: Arc<FakeJev>, gates: JevGates) -> Arc<JevEngine> {
    Arc::new(JevEngine::new(jev, gates, "jev-latest"))
}

const QUESTION: &str = "how much does it cost to treat cockroaches in the apartment?";
const DRAFT: &str = "It comes to R$ 150.00 and tomorrow we send the attendant there.";
const REESCRITA: &str = "Cockroach disinfestation costs R$ 180.00 per visit.";
const SAFE: &str = "I will confirm the price with the team and reply shortly.";

#[tokio::test]
async fn g6_approved_keeps_reply_does_call_model() {
    let scenario = Scenario::new("aprovada");
    let jev = judge_by_text(&[(DRAFT, ("aprovada", 0.95))]);
    let (engine, provider) =
        scenario.engine(vec![script_text(DRAFT)], Some(engine_judge(jev, so_g6())));

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.estado, TurnState::Completed);
    assert_eq!(summary.texto, DRAFT);
    assert_eq!(provider.received().len(), 1, "one call to the model");
    assert_eq!(scenario.outputs(), vec![DRAFT]);
    assert_eq!(scenario.queue().len(), 1, "one item in the output queue");
    assert_eq!(scenario.metrics.revisions_g6.value(), 1);
    assert_eq!(scenario.metrics.reprovadas_g6.value(), 0);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 0);
    let registration = scenario.turn_stored(&summary);
    assert!(registration.contains("\"revisao\""), "{registration}");
    assert!(registration.contains("\"aprovada\""), "{registration}");
}

#[tokio::test]
async fn g6_rejected_regenerates_once_sends_text_new() {
    let scenario = Scenario::new("regenera");
    let jev = judge_by_text(&[
        (DRAFT, ("revisar_preco", 0.91)),
        (REESCRITA, ("aprovada", 0.93)),
    ]);
    let (engine, provider) = scenario.engine(
        vec![script_text(DRAFT), script_text(REESCRITA)],
        Some(engine_judge(jev, so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.estado, TurnState::Completed);
    assert_eq!(summary.texto, REESCRITA, "sai o texto regenerado");
    let requests = provider.received();
    assert_eq!(requests.len(), 2, "exactly one regeneration");
    let last = requests.last().expect("the regeneration request");
    assert!(
        matches!(last.messages.last(), Some(poph_core::llm::Message::User(_))),
        "the regeneration request ends with the user guidance"
    );
    assert!(
        last.tools.is_empty(),
        "regeneration does not reopen the tool"
    );
    assert_eq!(scenario.outputs(), vec![REESCRITA], "a single output");
    assert_eq!(scenario.queue().len(), 1, "a single item in the queue");
    assert_eq!(scenario.metrics.revisions_g6.value(), 2);
    assert_eq!(scenario.metrics.reprovadas_g6.value(), 1);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 0);
    assert_eq!(summary.input_tokens, 200);
    let registration = scenario.turn_stored(&summary);
    assert!(
        registration.contains("\"regenerou\":true"),
        "{registration}"
    );
    assert!(
        registration.contains("\"segunda_escolha\":\"aprovada\""),
        "{registration}"
    );
}

#[tokio::test]
async fn g6_two_rejections_use_reply_safe() {
    let scenario =
        Scenario::with_judge_json("segura", &format!(r#"{{"resposta_segura": "{SAFE}"}}"#));
    let jev = judge_by_text(&[
        (DRAFT, ("revisar_preco", 0.91)),
        (REESCRITA, ("revisar_transferencia", 0.88)),
    ]);
    let (engine, provider) = scenario.engine(
        vec![script_text(DRAFT), script_text(REESCRITA)],
        Some(engine_judge(jev, so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.estado, TurnState::Completed);
    assert_eq!(
        summary.texto, SAFE,
        "the safe answer is the one that leaves"
    );
    assert_eq!(provider.received().len(), 2, "no third attempt");
    assert_eq!(scenario.outputs(), vec![SAFE]);
    assert_eq!(scenario.queue().len(), 1);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 1);
    let registration = scenario.turn_stored(&summary);
    assert!(
        registration.contains("\"resposta_segura\":true"),
        "{registration}"
    );
}

#[tokio::test]
async fn g6_without_reply_safe_second_rejection_sends_text_regenerated() {
    let scenario = Scenario::new("without-safe");
    let jev = judge_by_text(&[
        (DRAFT, ("revisar_preco", 0.91)),
        (REESCRITA, ("revisar_longa", 0.85)),
    ]);
    let (engine, _provider) = scenario.engine(
        vec![script_text(DRAFT), script_text(REESCRITA)],
        Some(engine_judge(jev, so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(
        summary.texto, REESCRITA,
        "with no safe answer, the regenerated one leaves"
    );
    assert_eq!(scenario.outputs(), vec![REESCRITA]);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 0);
}

#[tokio::test]
async fn g6_second_revision_without_reply_uses_safe() {
    let scenario = Scenario::with_judge_json(
        "segunda-fora",
        &format!(r#"{{"resposta_segura": "{SAFE}"}}"#),
    );
    let jev = judge_failure_second(("revisar_preco", 0.92));
    let (engine, provider) = scenario.engine(
        vec![script_text(DRAFT), script_text(REESCRITA)],
        Some(engine_judge(jev, so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.texto, SAFE);
    assert_eq!(provider.received().len(), 2);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 1);
}

#[tokio::test]
async fn g6_judge_out_not_reviews_keeps_reply() {
    let scenario = Scenario::new("fora");
    let (engine, provider) = scenario.engine(
        vec![script_text(DRAFT)],
        Some(engine_judge(judge_out(), so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.estado, TurnState::Completed);
    assert_eq!(summary.texto, DRAFT, "Jev fora = comportamento de hoje");
    assert_eq!(provider.received().len(), 1, "no regeneration");
    assert_eq!(scenario.metrics.reprovadas_g6.value(), 0);
}

#[tokio::test]
async fn g6_abstention_confidence_low_keeps_reply() {
    for (label, table) in [
        ("without-response", Vec::new()),
        ("baixa-confianca", vec![(DRAFT, ("revisar_preco", 0.45))]),
        ("fora-do-contrato", vec![(DRAFT, ("rewrite_all", 0.99))]),
    ] {
        let scenario = Scenario::new(label);
        let jev = judge_by_text(&table);
        let (engine, provider) =
            scenario.engine(vec![script_text(DRAFT)], Some(engine_judge(jev, so_g6())));
        let gatilho = scenario.say(QUESTION);
        let summary = scenario.turno(&engine, gatilho).await;
        assert_eq!(summary.texto, DRAFT, "{label}");
        assert_eq!(provider.received().len(), 1, "{label}: no regeneration");
        assert_eq!(scenario.metrics.reprovadas_g6.value(), 0, "{label}");
    }
}

#[tokio::test]
async fn g6_disabled_not_question_keeps_reply() {
    let scenario = Scenario::new("desligado");
    let jev = judge_by_text(&[(DRAFT, ("revisar_preco", 0.99))]);
    let (engine, provider) = scenario.engine(
        vec![script_text(DRAFT)],
        Some(engine_judge(Arc::clone(&jev), JevGates::default_value())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.texto, DRAFT);
    assert_eq!(provider.received().len(), 1);
    assert!(jev.requests().is_empty(), "a disabled G6 asks nothing");
    assert_eq!(scenario.metrics.revisions_g6.value(), 0);
    assert!(
        !JevGates::default_value().g6,
        "the G6 does not enter the installation default"
    );
}

#[tokio::test]
async fn g6_failure_model_regeneration_keeps_reply_original() {
    let scenario = Scenario::new("falha-modelo");
    let jev = judge_by_text(&[(DRAFT, ("revisar_preco", 0.93))]);
    let (engine, provider) = scenario.engine(
        vec![
            script_text(DRAFT),
            Script::Failure(LlmError::ConnectionInterrupted(
                "connection dropped".to_owned(),
            )),
        ],
        Some(engine_judge(jev, so_g6())),
    );

    let gatilho = scenario.say(QUESTION);
    let summary = scenario.turno(&engine, gatilho).await;

    assert_eq!(summary.estado, TurnState::Completed);
    assert_eq!(
        summary.texto, DRAFT,
        "a rewrite failure does not drop the turn"
    );
    assert_eq!(provider.received().len(), 2);
    assert_eq!(scenario.outputs(), vec![DRAFT]);
    assert_eq!(scenario.metrics.responses_safe_g6.value(), 0);
}

#[tokio::test]
#[ignore = "measurement: prints the G6 cost in both conditions"]
async fn measurement_g6() {
    let aprovadas = 15usize;
    let regenerated = 6usize;
    let safe_ones = 3usize;
    let total = aprovadas + regenerated + safe_ones;

    let mut messages: Vec<String> = Vec::new();
    let mut scripts: Vec<Script> = Vec::new();
    let mut table: Vec<(String, String, f64)> = Vec::new();
    for index in 0..total {
        let question = format!("message {index}: I want a disinfestation quote");
        messages.push(question);
        let draft =
            format!("draft {index}: it comes to R$ 150.00 and I will pass you to an attendant.");
        let reescrita =
            format!("draft {index}: cockroach disinfestation costs R$ 180.00 per visit.");
        scripts.push(script_text(&draft));
        if index < aprovadas {
            table.push((draft, "aprovada".to_owned(), 0.93));
            continue;
        }
        table.push((draft, "revisar_preco".to_owned(), 0.93));
        scripts.push(script_text(&reescrita));
        if index < aprovadas + regenerated {
            table.push((reescrita, "aprovada".to_owned(), 0.91));
        } else {
            table.push((reescrita, "revisar_transferencia".to_owned(), 0.90));
        }
    }

    let mut results = Vec::new();
    for (label, linked) in [("without G6", false), ("with G6", true)] {
        let scenario = if linked {
            Scenario::with_judge_json(
                "measurement-with",
                &format!(r#"{{"resposta_segura": "{SAFE}"}}"#),
            )
        } else {
            Scenario::new("measurement-without")
        };
        let table_json: Vec<(String, String, f64)> = table.clone();
        let jev = Arc::new(FakeJev::new(move |request| {
            let candidate = request.estado["resposta_candidata"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let mut replies = BTreeMap::new();
            if let Some((_, choice, confidence)) =
                table_json.iter().find(|(texto, _, _)| *texto == candidate)
            {
                replies.insert(
                    "g6_revisao".to_owned(),
                    ReplyJudge {
                        choice: Some(choice.clone()),
                        confidence: *confidence,
                        ..ReplyJudge::default()
                    },
                );
            }
            Ok(BatchResponse {
                answers: replies,
                tokens: 20,
                ..BatchResponse::default()
            })
        }));
        let gates = if linked { so_g6() } else { JevGates::default() };
        let engine_judge = Arc::new(JevEngine::new(
            Arc::clone(&jev) as Arc<dyn poph_jev::JevTransport>,
            gates,
            "jev-latest",
        ));
        let (engine, provider) = scenario.engine(scripts.clone(), Some(engine_judge));
        for mensagem in &messages {
            let gatilho = scenario.say(mensagem);
            let summary = scenario.turno(&engine, gatilho).await;
            assert_eq!(summary.estado, TurnState::Completed);
        }
        results.push((
            label,
            provider.received().len(),
            jev.requests().len(),
            scenario.metrics.reprovadas_g6.value(),
            scenario.metrics.responses_safe_g6.value(),
        ));
    }

    println!("\nG6 · cost per turn ({total} turns, same script in both conditions)");
    println!(
        "condition | calls to the model | calls to the revision (Jev) | regenerations | safe answers"
    );
    for (label, modelo, revision, regeneracoes, safe_ones) in &results {
        println!("{label} | {modelo} | {revision} | {regeneracoes} | {safe_ones}");
    }
    let without = &results[0];
    let with = &results[1];
    println!(
        "increase with the gate enabled: {} calls to the model (+{:.0}%) · {:.2} revisions per turn",
        with.1 - without.1,
        (with.1 as f64 / without.1 as f64 - 1.0) * 100.0,
        with.2 as f64 / total as f64
    );
}
