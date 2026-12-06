use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    InternalTool, NoopObserver, SiteRun, ToolContext, ToolFuture, ToolRegistry, TurnEngine,
    TurnInput, TurnOptions,
};
use poph_core::llm::{
    Cancellation, FakeProvider, FinishReason, LlmEvent, LlmProvider, Message, Script, ToolCall,
    Usage,
};
use poph_store::{
    Direction, NewAgent, NewConversation, NewMessage, NewOrg, Role, SiteSubmission, SiteTurnKey,
    Store,
};
use poph_types::config::SiteChatConfig;
use poph_types::{AgentId, ConversationId, MessageId, OrgId, StructuredInstructions, ToolConfig};

const TRANSFER_RESULT: &str = "transfer_id=TR-X, transfer_department=suporte";

const KNOWLEDGE_RESULT: &str = "lead_time=5 business days";

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        Self::with_tokens(label, 64_000)
    }

    fn with_tokens(label: &str, max_context_tokens: u32) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-tool-history-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the folder");
        let clock = Arc::new(AtomicI64::new(1_795_130_160_000));
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the bank")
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
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Bia {label}"),
                    slug: format!("bia-{label}"),
                    max_context_tokens,
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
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

    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn enable(&self, names: &[&str]) {
        let structured = StructuredInstructions {
            tools: names
                .iter()
                .map(|name| ToolConfig {
                    name: (*name).to_owned(),
                    enabled: true,
                    when_to_use: String::new(),
                })
                .collect(),
            ..StructuredInstructions::default()
        };
        self.store
            .instructions()
            .save(
                self.org,
                self.agent,
                1,
                &structured.to_json(),
                "# Bia\n\nYou are the FixProLar attendant.",
                true,
            )
            .expect("writes the tools");
    }

    fn conversation(&self, channel: &str) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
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
            .expect("records the message")
            .id
    }

    fn engine(
        &self,
        scripts: Vec<Script>,
        tools: Arc<dyn ToolRegistry>,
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
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_tools(tools);
        (engine, fake)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

struct Transfer;

impl InternalTool for Transfer {
    fn name(&self) -> &'static str {
        "transfer_to_department"
    }

    fn description(&self) -> &'static str {
        "transfers the conversation to a department"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(&self, _context: ToolContext, _arguments: serde_json::Value) -> ToolFuture {
        Box::pin(async { Ok(TRANSFER_RESULT.to_owned()) })
    }
}

struct Knowledge;

impl InternalTool for Knowledge {
    fn name(&self) -> &'static str {
        "consultar_base"
    }

    fn description(&self) -> &'static str {
        "consults the knowledge base"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(&self, _context: ToolContext, _arguments: serde_json::Value) -> ToolFuture {
        Box::pin(async { Ok(KNOWLEDGE_RESULT.to_owned()) })
    }
}

struct Slots;

impl InternalTool for Slots {
    fn name(&self) -> &'static str {
        "list_slots"
    }

    fn description(&self) -> &'static str {
        "lists the available slots"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(&self, _context: ToolContext, _arguments: serde_json::Value) -> ToolFuture {
        Box::pin(async { Ok("available_slots=09:00".to_owned()) })
    }
}

struct Tools;

impl ToolRegistry for Tools {
    fn tool(&self, name: &str) -> Option<Arc<dyn InternalTool>> {
        match name {
            "transfer_to_department" => Some(Arc::new(Transfer)),
            "consultar_base" => Some(Arc::new(Knowledge)),
            "list_slots" => Some(Arc::new(Slots)),
            _ => None,
        }
    }
}

struct Long(&'static str);

impl InternalTool for Long {
    fn name(&self) -> &'static str {
        self.0
    }

    fn description(&self) -> &'static str {
        "returns a long result"
    }

    fn parameters(&self) -> serde_json::Value {
        serde_json::json!({"type": "object", "properties": {}})
    }

    fn run(&self, _context: ToolContext, _arguments: serde_json::Value) -> ToolFuture {
        Box::pin(async { Ok("k".repeat(900)) })
    }
}

struct LongTools;

impl ToolRegistry for LongTools {
    fn tool(&self, name: &str) -> Option<Arc<dyn InternalTool>> {
        const NAMES: [&str; 6] = ["tool_1", "tool_2", "tool_3", "tool_4", "tool_5", "tool_6"];
        NAMES
            .iter()
            .find(|known| **known == name)
            .map(|known| Arc::new(Long(known)) as Arc<dyn InternalTool>)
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

fn call(id: &str, name: &str) -> Script {
    call_with(id, name, serde_json::json!({}))
}

fn call_with(id: &str, name: &str, arguments: serde_json::Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments,
        }),
        LlmEvent::End(FinishReason::ToolCalls),
    ])
}

fn call_turn(request: &poph_core::llm::Request) -> Vec<(&str, &str, &str)> {
    let mut calls = Vec::new();
    for message in &request.messages {
        if let Message::Assistant { calls: made, text } = message {
            for call in made {
                calls.push((call.id.as_str(), call.name.as_str(), text.as_str()));
            }
        }
    }
    calls
}

fn results(request: &poph_core::llm::Request) -> Vec<(&str, &str)> {
    request
        .messages
        .iter()
        .filter_map(|message| match message {
            Message::TransitionOutcome { id, content } => Some((id.as_str(), content.as_str())),
            _ => None,
        })
        .collect()
}

fn position_of_text(request: &poph_core::llm::Request, text: &str) -> usize {
    request
        .messages
        .iter()
        .position(|message| {
            matches!(
                message,
                Message::Assistant { text: found, calls } if calls.is_empty() && found == text
            )
        })
        .unwrap_or_else(|| panic!("the text `{text}` should be in the request"))
}

fn position_of_call(request: &poph_core::llm::Request, name: &str) -> usize {
    request
        .messages
        .iter()
        .position(|message| {
            matches!(
                message,
                Message::Assistant { calls, .. } if calls.iter().any(|call| call.name == name)
            )
        })
        .unwrap_or_else(|| panic!("the call `{name}` should be in the request"))
}

fn position_of_result(request: &poph_core::llm::Request, id: &str) -> usize {
    request
        .messages
        .iter()
        .position(|message| {
            matches!(message, Message::TransitionOutcome { id: found, .. } if found == id)
        })
        .unwrap_or_else(|| panic!("the result of `{id}` should be in the request"))
}

fn assert_well_formed(request: &poph_core::llm::Request) {
    let mut open: Vec<String> = Vec::new();
    for message in &request.messages {
        match message {
            Message::Assistant { calls, .. } => {
                assert!(
                    open.is_empty(),
                    "a new model turn started before the previous results: {open:?}"
                );
                open = calls.iter().map(|call| call.id.clone()).collect();
            }
            Message::TransitionOutcome { id, .. } => {
                let position = open
                    .iter()
                    .position(|open_id| open_id == id)
                    .unwrap_or_else(|| panic!("result `{id}` without its call: {open:?}"));
                open.remove(position);
            }
            _ => assert!(
                open.is_empty(),
                "text between a call and its results: {open:?}"
            ),
        }
    }
    assert!(open.is_empty(), "call without result: {open:?}");
}

async fn two_turns(scenario: &Scenario, conversation: ConversationId) -> Arc<FakeProvider> {
    let (engine, fake) = scenario.engine(
        vec![
            call("c1", "transfer_to_department"),
            response("first answer"),
            response("second answer"),
        ],
        Arc::new(Tools),
    );
    let first = scenario.say(conversation, "I want to talk to the suporte team");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("first turn runs");
    scenario.advance(60_000);
    let second = scenario.say(conversation, "and now?");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, second),
            &mut NoopObserver,
        )
        .await
        .expect("second turn runs");
    fake
}

#[tokio::test]
async fn second_turn_keeps_the_transfer_exchange() {
    let scenario = Scenario::new("transfer");
    scenario.enable(&["transfer_to_department"]);
    let conversation = scenario.conversation("cli");
    let fake = two_turns(&scenario, conversation).await;

    let requests = fake.received();
    assert_eq!(
        requests.len(),
        3,
        "two rounds of the first turn and the second"
    );
    assert!(
        results(&requests[0]).is_empty(),
        "the first request of the conversation rebuilds nothing"
    );

    let second_turn = &requests[2];
    assert_well_formed(second_turn);
    assert_eq!(call_turn(second_turn).len(), 1);
    let (id, name, _) = call_turn(second_turn)[0];
    assert_eq!(name, "transfer_to_department");
    assert_eq!(results(second_turn).len(), 1);
    assert_eq!(
        results(second_turn)[0].0,
        id,
        "the result keeps the call id"
    );
    assert!(results(second_turn)[0].1.contains("TR-X"));
    assert!(
        position_of_call(second_turn, "transfer_to_department")
            < position_of_result(second_turn, id)
    );
    assert!(
        position_of_result(second_turn, id) < position_of_text(second_turn, "first answer"),
        "the exchange of turn 1 comes before its text"
    );
}

#[tokio::test]
async fn first_turn_of_the_conversation_rebuilds_nothing() {
    let scenario = Scenario::new("first");
    let conversation = scenario.conversation("cli");
    let (engine, fake) = scenario.engine(vec![response("hello")], Arc::new(Tools));

    let trigger = scenario.say(conversation, "hello");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, trigger),
            &mut NoopObserver,
        )
        .await
        .expect("turn runs");

    let requests = fake.received();
    assert_eq!(requests.len(), 1);
    assert!(results(&requests[0]).is_empty());
    assert!(call_turn(&requests[0]).is_empty());
}

#[tokio::test]
async fn another_conversation_does_not_see_the_transfer() {
    let scenario = Scenario::new("another");
    scenario.enable(&["transfer_to_department"]);
    let first_conversation = scenario.conversation("cli");
    let second_conversation = scenario.conversation("cli");
    let (engine, fake) = scenario.engine(
        vec![
            call("c1", "transfer_to_department"),
            response("first answer"),
            response("second answer"),
        ],
        Arc::new(Tools),
    );

    let first = scenario.say(first_conversation, "the transfer please");
    engine
        .run(
            TurnInput::new(scenario.org, first_conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("first turn runs");
    scenario.advance(60_000);
    let second = scenario.say(second_conversation, "another subject");
    engine
        .run(
            TurnInput::new(scenario.org, second_conversation, second),
            &mut NoopObserver,
        )
        .await
        .expect("second turn runs");

    let requests = fake.received();
    assert!(
        results(&requests[2]).is_empty(),
        "the other conversation has no tool exchange to rebuild"
    );
}

#[tokio::test]
async fn two_rounds_keep_their_order_and_ids() {
    let scenario = Scenario::new("rounds");
    scenario.enable(&["transfer_to_department", "list_slots"]);
    let conversation = scenario.conversation("cli");
    let (engine, fake) = scenario.engine(
        vec![
            call("c1", "transfer_to_department"),
            call("c2", "list_slots"),
            response("first answer"),
            response("second answer"),
        ],
        Arc::new(Tools),
    );

    let first = scenario.say(conversation, "transfer and show me the slots");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("first turn runs");
    scenario.advance(60_000);
    let second = scenario.say(conversation, "and now?");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, second),
            &mut NoopObserver,
        )
        .await
        .expect("second turn runs");

    let requests = fake.received();
    let rebuilt = &requests[3];
    assert_well_formed(rebuilt);
    let calls = call_turn(rebuilt);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].1, "transfer_to_department");
    assert_eq!(calls[1].1, "list_slots");
    let found = results(rebuilt);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].0, calls[0].0, "round 0 keeps its id");
    assert_eq!(found[1].0, calls[1].0, "round 1 keeps its id");
    assert!(
        position_of_call(rebuilt, "transfer_to_department")
            < position_of_result(rebuilt, calls[0].0)
    );
    assert!(position_of_result(rebuilt, calls[0].0) < position_of_call(rebuilt, "list_slots"));
    assert_eq!(
        rebuilt.messages.last().and_then(|message| match message {
            Message::User(parts) => Some(parts.len()),
            _ => None,
        }),
        Some(1)
    );
}

#[tokio::test]
async fn a_null_argument_arrives_as_an_object() {
    let scenario = Scenario::new("null");
    scenario.enable(&["list_slots"]);
    let conversation = scenario.conversation("cli");
    let (engine, fake) = scenario.engine(
        vec![
            call_with("c1", "list_slots", serde_json::Value::Null),
            response("first answer"),
            response("second answer"),
        ],
        Arc::new(Tools),
    );

    let first = scenario.say(conversation, "which slots are free?");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, first),
            &mut NoopObserver,
        )
        .await
        .expect("first turn runs");
    scenario.advance(60_000);
    let second = scenario.say(conversation, "and now?");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, second),
            &mut NoopObserver,
        )
        .await
        .expect("second turn runs");

    let requests = fake.received();
    let rebuilt = &requests[2];
    let arguments = rebuilt
        .messages
        .iter()
        .find_map(|message| match message {
            Message::Assistant { calls, .. } if !calls.is_empty() => {
                Some(calls[0].arguments.clone())
            }
            _ => None,
        })
        .expect("the rebuilt call");
    assert_eq!(arguments, serde_json::json!({}));
}

#[tokio::test]
async fn a_tiny_budget_drops_the_oldest_exchange_first() {
    let scenario = Scenario::with_tokens("budget", 1_000);
    scenario.enable(&["tool_1", "tool_2", "tool_3", "tool_4", "tool_5", "tool_6"]);
    let conversation = scenario.conversation("cli");
    let mut scripts = Vec::new();
    for index in 1..=6 {
        scripts.push(call(&format!("c{index}"), &format!("tool_{index}")));
        scripts.push(response(&format!("answer {index}")));
    }
    scripts.push(response("last answer"));
    let (engine, fake) = scenario.engine(scripts, Arc::new(LongTools));

    for index in 1..=6 {
        let trigger = scenario.say(conversation, &format!("question {index}"));
        engine
            .run(
                TurnInput::new(scenario.org, conversation, trigger),
                &mut NoopObserver,
            )
            .await
            .expect("turn runs");
        scenario.advance(60_000);
    }
    let trigger = scenario.say(conversation, "one more");
    engine
        .run(
            TurnInput::new(scenario.org, conversation, trigger),
            &mut NoopObserver,
        )
        .await
        .expect("the last turn runs");

    let requests = fake.received();
    let rebuilt = requests.last().expect("the last request");
    assert_well_formed(rebuilt);
    assert!(
        call_turn(rebuilt)
            .iter()
            .any(|(_, name, _)| *name == "tool_6"),
        "the newest exchange stays: {:?}",
        call_turn(rebuilt)
    );
    assert!(
        call_turn(rebuilt)
            .iter()
            .all(|(_, name, _)| *name != "tool_1"),
        "the oldest exchange is dropped: {:?}",
        call_turn(rebuilt)
    );
}

fn site_policy() -> SiteChatConfig {
    let mut policy = SiteChatConfig::default();
    policy.allowed_tools.insert("consultar_base".to_owned());
    policy
}

fn site_turn(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    key: &str,
    text: &str,
) -> (SiteTurnKey, MessageId) {
    let submission = store
        .site_chat()
        .submit(org, conversation, key.to_owned(), text.to_owned(), None)
        .expect("submits the message");
    let turn = match submission {
        SiteSubmission::Accepted(_, turn) => turn,
        _ => panic!("the message should be accepted"),
    };
    let scope = SiteTurnKey {
        org,
        conversation,
        turn,
    };
    let claimed = store
        .site_chat()
        .claim(scope)
        .expect("claims the turn")
        .expect("the turn was queued");
    (scope, claimed.1)
}

#[tokio::test]
async fn site_chat_keeps_the_tool_of_the_previous_turn() {
    let scenario = Scenario::new("site");
    scenario.enable(&["consultar_base"]);
    let (conversation, _) = scenario
        .store
        .site_chat()
        .create(scenario.org, scenario.agent, "browser".to_owned())
        .expect("opens the site conversation");
    let policy = site_policy();
    let (engine, fake) = scenario.engine(
        vec![
            call("c1", "consultar_base"),
            response("first answer"),
            response("second answer"),
        ],
        Arc::new(Tools),
    );
    let cancel = Cancellation::new();

    let (key, message) = site_turn(&scenario.store, scenario.org, conversation, "k1", "when?");
    let reply = engine
        .run_site(
            SiteRun {
                key,
                agent: scenario.agent,
                message,
                voice: None,
            },
            &policy,
            &cancel,
            &mut NoopObserver,
        )
        .await
        .expect("first site turn runs");
    assert_eq!(reply.text, "first answer");
    scenario
        .store
        .site_chat()
        .finish(key, poph_store::SiteOutcome::Success(reply))
        .expect("finishes the first turn");

    let (key, message) = site_turn(
        &scenario.store,
        scenario.org,
        conversation,
        "k2",
        "and the deadline?",
    );
    let reply = engine
        .run_site(
            SiteRun {
                key,
                agent: scenario.agent,
                message,
                voice: None,
            },
            &policy,
            &cancel,
            &mut NoopObserver,
        )
        .await
        .expect("second site turn runs");
    assert_eq!(reply.text, "second answer");

    let requests = fake.received();
    assert_eq!(requests.len(), 3);
    assert!(results(&requests[0]).is_empty());
    let second_turn = &requests[2];
    assert_well_formed(second_turn);
    let calls = call_turn(second_turn);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].1, "consultar_base");
    let found = results(second_turn);
    assert_eq!(found[0].0, calls[0].0);
    assert!(found[0].1.contains("lead_time=5 business days"));
    assert!(
        position_of_result(second_turn, calls[0].0) < position_of_text(second_turn, "first answer"),
        "the exchange of the first site turn comes before its text"
    );
}
