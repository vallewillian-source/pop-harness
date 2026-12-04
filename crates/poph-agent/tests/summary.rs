use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::context::{COST_BY_MESSAGE, estimate_tokens};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::summary::{self, Summary, SummaryOptions};
use poph_agent::turn::{
    FuturePause, NoopObserver, Pause, TurnEngine, TurnInput, TurnOptions, TurnSummary,
};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Message, Part, Request,
    Script, Usage,
};
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, Page, Role, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, MessageId, OrgId};

struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

const ENCHIMENTO: &str = "palavra palavra palavra palavra palavra palavra palavra palavra palavra \
palavra palavra palavra palavra palavra palavra palavra palavra palavra palavra palavra palavra \
palavra palavra palavra palavra palavra palavra";

fn text(i: usize) -> String {
    format!("[#{i:02}] {ENCHIMENTO}")
}

fn is_summary_request(request: &Request) -> bool {
    matches!(request.messages.first(), Some(Message::System(text)) if text.starts_with("You keep the summary"))
}

fn history(request: &Request) -> Vec<String> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::User(parts) => parts.iter().find_map(|part| match part {
                Part::Text(text) => Some(text.clone()),
                Part::Image { .. } => None,
            }),
            Message::Assistant { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn block_volatile(request: &Request) -> Option<String> {
    request.messages.iter().find_map(|message| match message {
        Message::System(text) if text.starts_with("<contexto_do_turno>") => Some(text.clone()),
        _ => None,
    })
}

fn tokens(texts: &[String]) -> u64 {
    texts
        .iter()
        .map(|text| estimate_tokens(text) + COST_BY_MESSAGE)
        .sum()
}

struct ProviderSlow {
    latency: Duration,
    calls: AtomicU64,
}

impl LlmProvider for ProviderSlow {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            tokio::time::sleep(self.latency).await;
            self.calls.fetch_add(1, Ordering::SeqCst);
            let text = if is_summary_request(&request) {
                "Summary: client asked for a quote and a deadline.".to_owned()
            } else {
                format!("[#zz] {ENCHIMENTO}")
            };
            let events = vec![
                LlmEvent::Text(text),
                LlmEvent::Usage(Usage {
                    input: 100,
                    output: 20,
                }),
                LlmEvent::End(FinishReason::Completed),
            ];
            Ok(Box::pin(stream::iter(events.into_iter().map(Ok))) as LlmStream)
        })
    }
}

fn response(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::Usage(Usage {
            input: 1,
            output: 1,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn failure() -> Script {
    Script::Failure(LlmError::Configuration(
        "model unavailable in this test".to_owned(),
    ))
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-hr14-{label}-{}-{}",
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
                    grouping_window_ms: 2_000,
                    max_context_tokens: 1_000,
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
            clock,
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

    fn write(&self, conversation: ConversationId, role: Role, text: String) -> MessageId {
        let direction = match role {
            Role::User => Direction::Inbound,
            _ => Direction::Outbound,
        };
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction,
                    role,
                    text,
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

    fn say(&self, conversation: ConversationId, text: String) -> MessageId {
        self.write(conversation, Role::User, text)
    }

    fn history_initial(&self, conversation: ConversationId, beginning: usize, n: usize) {
        for i in beginning..beginning + n {
            let role = if i % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            };
            self.write(conversation, role, text(i));
        }
        self.advance(1_000);
    }

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn summary_conversation(&self, conversation: ConversationId) -> Summary {
        let registration = self
            .store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation");
        Summary::decode(registration.summary.as_deref())
    }

    fn engine(&self, provider: Arc<dyn LlmProvider>, summary: SummaryOptions) -> TurnEngine {
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_pause(Arc::new(NoWait))
        .with_summary(summary)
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

#[tokio::test]
async fn window_fits_budget_summary_used_turn_next() {
    let scenario = Scenario::new("janela");
    let conversation = scenario.conversation();
    scenario.history_initial(conversation, 0, 59);
    let trigger = scenario.say(conversation, text(59));

    let fake = Arc::new(FakeProvider::with_scripts(vec![
        response(&text(60)),
        response("Summary: client asked for a product quote."),
        response(&text(62)),
        response("Updated summary: client asked for a quote and a deadline."),
    ]));
    let engine = scenario.engine(fake.clone(), SummaryOptions::default());

    let first = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(first.state, TurnState::Completed);
    assert!(
        engine.wait_for_summaries(Duration::from_secs(10)).await,
        "the summary did not finish in time"
    );

    let requests = fake.received();
    assert_eq!(requests.len(), 2, "um pedido do turno e um do resumo");
    let hist1 = history(&requests[0]);
    assert!(
        hist1.len() < 60,
        "the window cannot be the whole conversation"
    );
    assert_eq!(hist1.last().map(String::as_str), Some(text(59).as_str()));
    assert!(tokens(&hist1) <= 1_000, "the window blew the budget");
    assert!(
        block_volatile(&requests[0]).is_none_or(|block| !block.contains("conversation summary"))
    );

    let n = hist1.len();
    let cutoff = 60 - n;
    let summary = scenario.summary_conversation(conversation);
    assert_eq!(summary.text, "Summary: client asked for a product quote.");
    let until = summary.until.expect("o resumo tem ponto de corte");
    let until_text = scenario
        .store
        .messages()
        .get(scenario.org, conversation, until)
        .expect("reads the last covered message")
        .text;
    assert!(
        until_text.starts_with(&format!("[#{cutoff:02}]")),
        "the summary must stop at the last message that left the window, got {}",
        &until_text[..8]
    );
    let summary_request = &requests[1];
    assert!(is_summary_request(summary_request));
    let body = match summary_request.messages.last() {
        Some(Message::User(parts)) => match parts.first() {
            Some(Part::Text(text)) => text.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    };
    assert!(body.contains(&format!("[#{cutoff:02}]")));
    assert!(
        !body.contains(&format!("[#{:02}]", cutoff + 1)),
        "do not summarise what is still in the window"
    );

    let trigger2 = scenario.say(conversation, text(61));
    let second = scenario.turn(&engine, conversation, trigger2).await;
    assert_eq!(second.state, TurnState::Completed);
    assert!(engine.wait_for_summaries(Duration::from_secs(10)).await);

    let requests = fake.received();
    let request_turn2 = &requests[2];
    let hist2 = history(request_turn2);
    let block = block_volatile(request_turn2).expect("the turn carries the volatile block");
    assert!(
        block.contains("Summary: client asked for a product quote."),
        "the summary did not reach the turn"
    );
    let cost_summary = estimate_tokens("Summary: client asked for a product quote.") + 30;
    assert!(
        tokens(&hist2) + cost_summary <= 1_000,
        "the second turn window blew the budget"
    );
    assert_eq!(hist2.last().map(String::as_str), Some(text(61).as_str()));
    assert!(
        hist2[0].starts_with(&format!("[#{:02}]", cutoff + 1)),
        "the message right after the summary should be in the prompt, got {}",
        &hist2[0][..hist2[0].len().min(8)]
    );
}

#[tokio::test]
async fn failure_summary_not_crashes_turn() {
    let scenario = Scenario::new("failure");
    let conversation = scenario.conversation();
    scenario.history_initial(conversation, 0, 40);
    let trigger = scenario.say(conversation, text(40));

    let fake = Arc::new(FakeProvider::with_scripts(vec![
        response(&text(41)),
        failure(),
        response(&text(43)),
        failure(),
    ]));
    let engine = scenario.engine(fake.clone(), SummaryOptions::default());

    let first = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(first.state, TurnState::Completed);
    assert!(
        !first.text.is_empty(),
        "the answer left even with the summary failing"
    );
    assert!(engine.wait_for_summaries(Duration::from_secs(10)).await);
    assert!(
        scenario.summary_conversation(conversation).empty(),
        "a failure does not record a summary"
    );

    let trigger2 = scenario.say(conversation, text(42));
    let second = scenario.turn(&engine, conversation, trigger2).await;
    assert_eq!(second.state, TurnState::Completed);
    assert_eq!(second.text, text(43));
    assert!(engine.wait_for_summaries(Duration::from_secs(10)).await);

    let records = scenario
        .store
        .audit()
        .list(scenario.org, Page::with_limit(50))
        .expect("reads the audit");
    let failures = records
        .iter()
        .filter(|registration| registration.action == "resumo_falhou")
        .count();
    assert!(
        failures >= 1,
        "a falha do resumo fica registrada na auditoria"
    );
}

#[tokio::test]
async fn conversation_new_not_inherits_summary() {
    let scenario = Scenario::new("nova");
    let previous = scenario.conversation();
    scenario.history_initial(previous, 0, 40);
    let trigger = scenario.say(previous, text(40));
    let fake = Arc::new(FakeProvider::with_scripts(vec![
        response(&text(41)),
        response("Summary: client of the old conversation asked for a quote."),
    ]));
    let engine = scenario.engine(fake.clone(), SummaryOptions::default());
    scenario.turn(&engine, previous, trigger).await;
    assert!(engine.wait_for_summaries(Duration::from_secs(10)).await);
    assert!(
        !scenario.summary_conversation(previous).empty(),
        "a conversa antiga tem resumo"
    );

    let new = scenario.conversation();
    let trigger_new = scenario.say(new, "oi, sou um cliente novo".to_owned());
    let fake2 = Arc::new(FakeProvider::with_scripts(vec![response(
        "Hello! How can I help?",
    )]));
    let engine2 = scenario.engine(fake2.clone(), SummaryOptions::default());
    let result = scenario.turn(&engine2, new, trigger_new).await;
    assert_eq!(result.state, TurnState::Completed);

    let request = &fake2.received()[0];
    let block = block_volatile(request).expect("the turn carries the volatile block");
    assert!(
        !block.contains("conversation summary"),
        "a new conversation has no summary"
    );
    assert!(!block.contains("client of the old conversation"));
    assert!(scenario.summary_conversation(new).empty());
}

#[tokio::test]
async fn summary_not_increases_time_turn() {
    const LATENCY: Duration = Duration::from_millis(100);
    const TURNS: usize = 5;

    let scenario = Scenario::new("medicao");
    let provider: Arc<dyn LlmProvider> = Arc::new(ProviderSlow {
        latency: LATENCY,
        calls: AtomicU64::new(0),
    });

    let mut without_summary = Vec::new();
    let mut with_summary = Vec::new();
    for round in 0..2 {
        for linked in [false, true] {
            let conversation = scenario.conversation();
            scenario.history_initial(conversation, 0, 40);
            let options = SummaryOptions {
                active: linked,
                ..SummaryOptions::default()
            };
            let engine = scenario.engine(Arc::clone(&provider), options);
            let mut times = Vec::new();
            for turn in 0..TURNS {
                let trigger = scenario.say(conversation, text(40 + turn + round * 10));
                let result = scenario.turn(&engine, conversation, trigger).await;
                assert_eq!(result.state, TurnState::Completed);
                times.push(result.timings.total_ms as f64);
                scenario.advance(5_000);
            }
            engine.wait_for_summaries(Duration::from_secs(10)).await;
            if linked {
                assert!(
                    !scenario.summary_conversation(conversation).empty(),
                    "with the summary enabled, the conversation has a summary"
                );
                with_summary.extend(times);
            } else {
                without_summary.extend(times);
            }
        }
    }

    let median_without = median(&mut without_summary);
    let median_with = median(&mut with_summary);
    eprintln!(
        "HR-14 measurement (simulated latency of {} ms per call): turn without a summary median {:.1} ms; \
         turn with a summary median {:.1} ms; {} turns on each side",
        LATENCY.as_millis(),
        median_without,
        median_with,
        without_summary.len()
    );
    assert!(
        median_with <= median_without + 50.0,
        "the summary cannot delay the turn: without {median_without:.1} ms, with {median_with:.1} ms"
    );
}

#[tokio::test]
async fn conversation_long_without_summary_reaches_window() {
    let scenario = Scenario::new("longa");
    let conversation = scenario.conversation();
    scenario.history_initial(conversation, 0, 300);
    let trigger = scenario.say(conversation, text(300));
    let provider: Arc<dyn LlmProvider> = Arc::new(ProviderSlow {
        latency: Duration::ZERO,
        calls: AtomicU64::new(0),
    });
    let engine = scenario.engine(Arc::clone(&provider), SummaryOptions::default());

    let result = scenario.turn(&engine, conversation, trigger).await;
    assert_eq!(result.state, TurnState::Completed);
    assert!(engine.wait_for_summaries(Duration::from_secs(20)).await);

    let all = scenario
        .store
        .messages()
        .last_set(scenario.org, conversation, 200)
        .expect("reads the last messages");
    let summary = scenario.summary_conversation(conversation);
    let until = summary.until.expect("o resumo tem ponto de corte");
    let after_until = all
        .iter()
        .position(|message| message.id == until)
        .expect("the covered message is among the last");
    let assembly = summary::build(&all, &summary, 1_000, 30);
    let first = assembly.messages[0].id;
    let after_first = all
        .iter()
        .position(|message| message.id == first)
        .expect("the first message of the prompt is among the last");
    assert!(
        after_first <= after_until + 1,
        "gap between the summary and the window: the prompt starts at {after_first}, the summary covers up to {after_until}"
    );
    let cutoff = all.len()
        - summary::build(&all, &Summary::default(), 1_000, 30)
            .messages
            .len();
    assert!(
        after_until + 5 >= cutoff && after_until < cutoff + 5,
        "the summary must get close to the window cutoff (cutoff {cutoff}, covered up to {after_until})"
    );
    assert!(!scenario.summary_conversation(conversation).empty());
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    }
}
