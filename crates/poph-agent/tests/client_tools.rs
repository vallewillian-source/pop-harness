use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::client_tools::{
    Action, ClientError, Outcome, UiResult, apply_ui_result, begin_turn, parse_act, parse_read,
};
use poph_agent::turn::{
    FuturePause, Pause, TurnEngine, TurnEvent, TurnInput, TurnObserver, TurnOptions,
};
use poph_core::llm::{
    Cancellation, FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, ToolCall,
};
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, Role, Store, TurnState,
};
use poph_types::{AgentId, ConversationId, MessageId, OrgId, TurnId};
use serde_json::json;

#[derive(Default, Clone)]
struct NoWait;

impl Pause for NoWait {
    fn wait(&self, _duration: Duration) -> FuturePause {
        Box::pin(async {})
    }
}

#[derive(Clone)]
enum Reply {
    Ok(&'static str),
    Silent,
    Duplicate,
    Cancel,
}

struct Collector {
    events: Vec<TurnEvent>,
    turn: Option<TurnId>,
    reply: Reply,
    cancellation: Option<Cancellation>,
    ui_requests: Vec<(String, Vec<Action>)>,
    ui_results: Vec<(String, Outcome)>,
    duplicate: Option<Result<UiResult, ClientError>>,
}

impl Collector {
    fn new(reply: Reply) -> Self {
        Self {
            events: Vec::new(),
            turn: None,
            reply,
            cancellation: None,
            ui_requests: Vec::new(),
            ui_results: Vec::new(),
            duplicate: None,
        }
    }

    fn with_cancellation(mut self, cancellation: Cancellation) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    fn text(&self) -> String {
        let mut text = String::new();
        for event in &self.events {
            if let TurnEvent::Text(piece) = event {
                text.push_str(piece);
            }
        }
        text
    }

    fn end(&self) -> Option<(String, Option<String>)> {
        self.events.iter().find_map(|event| match event {
            TurnEvent::End { state, reason } => Some((state.clone(), reason.clone())),
            _ => None,
        })
    }
}

impl TurnObserver for Collector {
    fn event(&mut self, event: TurnEvent) {
        if let TurnEvent::Started { turn, .. } = event {
            self.turn = Some(turn);
        }
        if let TurnEvent::UiRequest { call_id, actions } = &event {
            self.ui_requests.push((call_id.clone(), actions.clone()));
            let turn = self.turn.expect("the request follows the turn start");
            match &self.reply {
                Reply::Ok(diff) => {
                    apply_ui_result(turn, call_id, Outcome::Ok, Some((*diff).to_owned()))
                        .expect("the pending call accepts the result");
                }
                Reply::Silent => {}
                Reply::Duplicate => {
                    let first = apply_ui_result(
                        turn,
                        call_id,
                        Outcome::Ok,
                        Some("~ f name text \"Bia\"".to_owned()),
                    )
                    .expect("the first result wins");
                    self.duplicate = Some(apply_ui_result(
                        turn,
                        call_id,
                        Outcome::Stale,
                        Some("~ f name text \"Other\"".to_owned()),
                    ));
                    assert_eq!(first.outcome, Outcome::Ok);
                }
                Reply::Cancel => {
                    if let Some(cancellation) = &self.cancellation {
                        cancellation.cancel();
                    }
                }
            }
        }
        self.events.push(event);
    }

    fn ui_result(&mut self, call_id: &str, outcome: &Outcome) {
        self.ui_results.push((call_id.to_owned(), *outcome));
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
}

impl Scenario {
    fn new(label: &str, channel: &str) -> Self {
        Self::with_agent(label, channel, NewAgent::default())
    }

    fn with_agent(label: &str, channel: &str, agent: NewAgent) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-pb2-client-tools-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Arc::new(
            Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
                .expect("opens the database"),
        );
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
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}"),
                    grouping_window_ms: 0,
                    ..agent
                },
            )
            .expect("creates the agent");
        let agent_id = agent.id;
        store
            .instructions()
            .save(
                org,
                agent_id,
                0,
                "{}",
                "# Bia\n\nYou are the assistant.",
                true,
            )
            .expect("writes the instructions");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id;
        Self {
            folder,
            store,
            org,
            conversation,
        }
    }

    fn engine(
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
        )
        .with_pause(Arc::new(NoWait));
        (engine, fake)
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
            .expect("writes the customer message")
            .id
    }

    fn input(&self, text: &str) -> TurnInput {
        TurnInput::new(self.org, self.conversation, self.say(text))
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
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn call(id: &str, name: &str, arguments: serde_json::Value) -> LlmEvent {
    LlmEvent::Tool(ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        arguments,
    })
}

fn tool_round(calls: Vec<LlmEvent>) -> Script {
    let mut events = calls;
    events.push(LlmEvent::End(FinishReason::ToolCalls));
    Script::Events(events)
}

fn transition_contents(provider: &FakeProvider, request: usize) -> Vec<String> {
    provider.received()[request]
        .messages
        .iter()
        .filter_map(|message| match message {
            poph_core::llm::Message::TransitionOutcome { content, .. } => Some(content.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn client_tools_ui_act_emits_request_and_resumes_with_ok() {
    let scenario = Scenario::new("ok", "assistant");
    let scripts = vec![
        tool_round(vec![call(
            "call-1",
            "ui_act",
            json!({"actions": [
                {"type": "fill", "id": "name", "value": "Bia"},
                {"type": "click", "id": "save"}
            ]}),
        )]),
        response("the form is filled"),
    ];
    let (engine, provider) = scenario.engine(scripts, TurnOptions::default());
    let mut collector = Collector::new(Reply::Ok(
        "~ f name text \"Bia\" (3c)\n~ c save commit \"Save\" risk=R1 (dirty)",
    ));

    let summary = engine
        .run(scenario.input("fill the name"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(summary.text, "the form is filled");
    assert_eq!(collector.ui_requests.len(), 1);
    assert_eq!(
        collector.ui_requests[0].1,
        vec![
            Action::Fill {
                id: "name".to_owned(),
                value: "Bia".to_owned()
            },
            Action::Click {
                id: "save".to_owned()
            }
        ]
    );
    assert_eq!(
        collector.ui_results,
        vec![(collector.ui_requests[0].0.clone(), Outcome::Ok)]
    );
    let contents = transition_contents(&provider, 1);
    assert_eq!(contents.len(), 1);
    assert!(
        contents[0].contains("\"outcome\":\"ok\""),
        "{}",
        contents[0]
    );
    assert!(contents[0].contains("~ f name"), "{}", contents[0]);
    let offered = &provider.received()[0].tools;
    assert!(offered.iter().any(|tool| tool.name == "ui_act"));
    assert!(offered.iter().any(|tool| tool.name == "ui_read"));
    assert_eq!(collector.text(), "the form is filled");
}

#[tokio::test]
async fn client_tools_call_times_out_and_the_turn_continues() {
    let scenario = Scenario::new("timeout", "assistant");
    let scripts = vec![
        tool_round(vec![call("call-1", "ui_read", json!({"screen": true}))]),
        response("I could not see the screen, so I will ask"),
    ];
    let options = TurnOptions {
        client_call_timeout: Duration::from_millis(20),
        ..TurnOptions::default()
    };
    let (engine, provider) = scenario.engine(scripts, options);
    let mut collector = Collector::new(Reply::Silent);

    let summary = engine
        .run(scenario.input("what is on the screen?"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(
        collector.ui_requests[0].1,
        vec![Action::Read {
            id: None,
            screen: Some(true)
        }]
    );
    assert_eq!(
        collector.ui_results,
        vec![(collector.ui_requests[0].0.clone(), Outcome::Timeout)]
    );
    let contents = transition_contents(&provider, 1);
    assert!(
        contents[0].contains("\"outcome\":\"timeout\""),
        "{}",
        contents[0]
    );
    assert_eq!(summary.text, "I could not see the screen, so I will ask");
}

#[tokio::test]
async fn client_tools_duplicate_call_id_keeps_the_first_outcome() {
    let scenario = Scenario::new("duplicate", "assistant");
    let scripts = vec![
        tool_round(vec![call(
            "call-1",
            "ui_act",
            json!({"actions": [{"type": "focus", "id": "name"}]}),
        )]),
        response("done"),
    ];
    let (engine, provider) = scenario.engine(scripts, TurnOptions::default());
    let mut collector = Collector::new(Reply::Duplicate);

    let summary = engine
        .run(scenario.input("focus the name"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(collector.ui_requests.len(), 1);
    let duplicate = collector.duplicate.expect("the second result was applied");
    let first = duplicate.expect("a duplicate is accepted");
    assert_eq!(first.outcome, Outcome::Ok);
    assert_eq!(
        first.snapshot_diff.as_deref(),
        Some("~ f name text \"Bia\"")
    );
    let contents = transition_contents(&provider, 1);
    assert!(
        contents[0].contains("\"outcome\":\"ok\""),
        "{}",
        contents[0]
    );
    assert!(!contents[0].contains("Other"), "{}", contents[0]);
}

#[test]
fn client_tools_unknown_call_id_is_reported() {
    let turn = TurnId::generate();
    let guard = begin_turn(turn);
    let error = apply_ui_result(turn, "missing", Outcome::Ok, None)
        .expect_err("an unknown call is refused");
    assert_eq!(error, ClientError::UnknownCall);
    drop(guard);
    let ended = apply_ui_result(turn, "missing", Outcome::Ok, None)
        .expect_err("a turn that ended does not accept results");
    assert_eq!(ended, ClientError::TurnEnded);
}

#[tokio::test]
async fn client_tools_cancellation_drops_the_pending_call_and_fails_the_turn() {
    let scenario = Scenario::new("cancel", "assistant");
    let scripts = vec![tool_round(vec![call(
        "call-1",
        "ui_act",
        json!({"actions": [{"type": "click", "id": "save"}]}),
    )])];
    let (engine, _provider) = scenario.engine(scripts, TurnOptions::default());
    let shared = Cancellation::new();
    let mut collector = Collector::new(Reply::Cancel).with_cancellation(shared.clone());
    let mut input = scenario.input("save it");
    input.cancellation = shared.clone();

    let summary = engine
        .run(input, &mut collector)
        .await
        .expect("the turn finishes with a failure summary");

    assert_eq!(summary.state, TurnState::Failed);
    assert_eq!(summary.error.as_deref(), Some("cancelled"));
    assert_eq!(summary.end_reason.as_deref(), Some("cancelled"));
    assert_eq!(
        collector.end(),
        Some(("failed".to_owned(), Some("cancelled".to_owned())))
    );
    assert_eq!(
        collector.ui_results,
        vec![(collector.ui_requests[0].0.clone(), Outcome::Cancelled)]
    );
    assert!(summary.text.is_empty());
}

#[tokio::test]
async fn client_tools_thirteenth_call_is_refused_without_a_request() {
    let mut agent = NewAgent {
        max_tool_rounds: 2,
        max_tools_per_message: 20,
        ..NewAgent::default()
    };
    agent.name = "Bia limit".to_owned();
    agent.slug = "bia-limit".to_owned();
    let scenario = Scenario::with_agent("limit", "assistant", agent);
    let calls: Vec<LlmEvent> = (1..=13)
        .map(|index| {
            call(
                &format!("call-{index}"),
                "ui_act",
                json!({"actions": [{"type": "focus", "id": "name"}]}),
            )
        })
        .collect();
    let scripts = vec![tool_round(calls), response("stopped at the limit")];
    let (engine, provider) = scenario.engine(scripts, TurnOptions::default());
    let mut collector = Collector::new(Reply::Ok("~ f name text \"Bia\""));

    let summary = engine
        .run(scenario.input("focus many times"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert_eq!(collector.ui_requests.len(), 12);
    let contents = transition_contents(&provider, 1);
    assert_eq!(contents.len(), 13);
    for content in &contents[..12] {
        assert!(content.contains("\"outcome\":\"ok\""), "{content}");
    }
    assert!(
        contents[12].contains("call_limit_exceeded"),
        "{}",
        contents[12]
    );
    assert_eq!(summary.text, "stopped at the limit");
}

#[tokio::test]
async fn client_tools_invalid_action_fails_the_tool_without_emitting() {
    let scenario = Scenario::new("invalid", "assistant");
    let scripts = vec![
        tool_round(vec![call(
            "call-1",
            "ui_act",
            json!({"actions": [{"type": "click"}]}),
        )]),
        response("I need the affordance id"),
    ];
    let (engine, provider) = scenario.engine(scripts, TurnOptions::default());
    let mut collector = Collector::new(Reply::Ok("unused"));

    let summary = engine
        .run(scenario.input("click it"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    assert!(collector.ui_requests.is_empty());
    let contents = transition_contents(&provider, 1);
    assert_eq!(contents.len(), 1);
    assert!(contents[0].contains("error:"), "{}", contents[0]);
    assert!(
        contents[0].contains("id") || contents[0].contains("missing field"),
        "{}",
        contents[0]
    );
}

#[test]
fn client_tools_action_validation_rejects_free_dom_shapes() {
    assert!(parse_act(&json!({"actions": []})).is_err());
    assert!(parse_act(&json!({"actions": [{"type": "click", "id": " "}]})).is_err());
    assert!(parse_act(&json!({"actions": [{"type": "unknown", "id": "x"}]})).is_err());
    assert!(parse_act(&json!({"actions": [{"type": "navigate", "route": ""}]})).is_err());
    assert!(parse_act(&json!({"actions": [{"type": "scroll", "direction": "left"}]})).is_err());
    assert!(
        parse_act(&json!({"actions": [{"type": "toggle", "id": "x", "value": "maybe"}]})).is_err()
    );
    assert!(parse_act(&json!({"actions": [{"type": "read", "id": "x"}]})).is_err());
    assert!(parse_read(&json!({})).is_err());
    assert!(parse_read(&json!({"screen": false})).is_err());
    assert!(parse_read(&json!({"id": "name", "screen": true})).is_err());
    assert_eq!(
        parse_read(&json!({"id": "name"})).expect("a read id"),
        vec![Action::Read {
            id: Some("name".to_owned()),
            screen: None
        }]
    );
    assert_eq!(
        parse_read(&json!({"screen": true})).expect("a screen read"),
        vec![Action::Read {
            id: None,
            screen: Some(true)
        }]
    );
    assert_eq!(
        parse_act(&json!({"actions": [{"type": "wait_for", "screen": "agents.instructions"}]}))
            .expect("a wait"),
        vec![Action::WaitFor {
            screen: "agents.instructions".to_owned()
        }]
    );
}

#[tokio::test]
async fn client_tools_customer_channel_turn_does_not_offer_them() {
    let scenario = Scenario::new("customer", "cli");
    let scripts = vec![response("a customer answer")];
    let (engine, provider) = scenario.engine(scripts, TurnOptions::default());
    let mut collector = Collector::new(Reply::Ok("unused"));

    let summary = engine
        .run(scenario.input("hello"), &mut collector)
        .await
        .expect("the turn runs");

    assert_eq!(summary.state, TurnState::Completed, "{:?}", summary.error);
    let offered = &provider.received()[0].tools;
    assert!(
        !offered
            .iter()
            .any(|tool| tool.name == "ui_act" || tool.name == "ui_read"),
        "{:?}",
        offered.iter().map(|tool| &tool.name).collect::<Vec<_>>()
    );
    assert!(collector.ui_requests.is_empty());
}
