use std::path::PathBuf;
use std::sync::Arc;

use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{
    DefaultRegistry, ToolContext, ToolRegistry, TurnEngine, TurnEvent, TurnInput, TurnObserver,
    TurnOptions, UseTools, register_transfer_tool,
};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script, ToolCall};
use poph_store::{
    Agent, AgentChange, AuditEntry, Conversation, ConversationStatus, NewAgent, NewConversation,
    NewDepartment, NewMessage, NewOrg, Page, Store,
};
use poph_types::{
    AgentId, ConversationId, DepartmentId, OrgId, PromptLocale, StructuredInstructions, ToolConfig,
    TurnId,
};

#[derive(Default)]
struct Recorder {
    events: Vec<TurnEvent>,
}

impl TurnObserver for Recorder {
    fn event(&mut self, event: TurnEvent) {
        self.events.push(event);
    }
}

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    handoff_department: Option<DepartmentId>,
    default_department: Option<DepartmentId>,
}

struct Options {
    tool_enabled: bool,
    handoff_active: bool,
    with_handoff_department: bool,
    with_default_department: bool,
    jev_json: String,
    channel: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tool_enabled: true,
            handoff_active: true,
            with_handoff_department: true,
            with_default_department: false,
            jev_json: "{}".to_owned(),
            channel: "cli".to_owned(),
        }
    }
}

impl Scenario {
    fn new(label: &str, options: Options) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-transfer-tool-{label}-{}-{}",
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
        let department = |name: &str| {
            store
                .departments()
                .create(
                    org,
                    NewDepartment {
                        name: name.to_owned(),
                        description: String::new(),
                    },
                )
                .expect("creates the department")
                .id
        };
        let handoff_department = options
            .with_handoff_department
            .then(|| department("Support"));
        let default_department = options
            .with_default_department
            .then(|| department("General"));
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Attendant {label}"),
                    slug: format!("attendant-{label}"),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let current: Agent = store.agents().get(org, agent).expect("reads the agent");
        store
            .agents()
            .update(
                org,
                agent,
                current.version,
                AgentChange {
                    handoff_active: Some(options.handoff_active),
                    handoff_department,
                    default_department,
                    jev_json: Some(options.jev_json.clone()),
                    ..AgentChange::default()
                },
            )
            .expect("configures the handoff");
        let tools = if options.tool_enabled {
            vec![ToolConfig {
                name: "transferir".to_owned(),
                enabled: true,
                when_to_use: String::new(),
            }]
        } else {
            Vec::new()
        };
        let mut structured = StructuredInstructions {
            tools,
            ..StructuredInstructions::default()
        };
        structured.tone.language = "en".to_owned();
        store
            .instructions()
            .save(
                org,
                agent,
                0,
                &structured.to_json(),
                "# Attendant\n\nYou are the attendant.",
                true,
            )
            .expect("writes the instructions");
        let conversation = store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: options.channel.clone(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("creates the conversation")
            .id;
        Self {
            folder,
            store,
            org,
            agent,
            conversation,
            handoff_department,
            default_department,
        }
    }

    fn engine(&self, scripts: Vec<Script>) -> (TurnEngine, Arc<FakeProvider>) {
        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let provider: Arc<dyn LlmProvider> = fake.clone();
        let config = ConfigHot::new(
            Arc::clone(&self.store),
            HotConfigOptions::default(),
            MetricsMemory::own(),
        );
        let limiter = Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own()));
        let registry = register_transfer_tool(DefaultRegistry::new(), Arc::clone(&self.store));
        let engine = TurnEngine::new(
            Arc::clone(&self.store),
            config,
            limiter,
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        )
        .with_tools(Arc::new(registry));
        (engine, fake)
    }

    fn say(&self, text: &str) -> poph_types::MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: self.conversation,
                    direction: poph_store::Direction::Inbound,
                    role: poph_store::Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the message")
            .id
    }

    async fn run_turn(&self, engine: &TurnEngine, text: &str, observer: &mut dyn TurnObserver) {
        let trigger = self.say(text);
        engine
            .run(
                TurnInput::new(self.org, self.conversation, trigger),
                observer,
            )
            .await
            .expect("the turn runs");
    }

    fn conversation(&self) -> Conversation {
        self.store
            .conversations()
            .get(self.org, self.conversation)
            .expect("reads the conversation")
    }

    fn transfer_audits(&self) -> Vec<AuditEntry> {
        self.store
            .audit()
            .list(self.org, Page::with_limit(50))
            .expect("reads the audit")
            .into_iter()
            .filter(|entry| entry.action == "transfer" && entry.entity == "conversation")
            .collect()
    }

    fn tools_json(&self) -> serde_json::Value {
        let turn = self
            .store
            .turns()
            .list(self.org, self.conversation, Page::default())
            .expect("lists the turns")
            .into_iter()
            .next_back()
            .expect("there is a turn");
        serde_json::from_str(&turn.tools_json).expect("tools_json is JSON")
    }

    fn registry(&self) -> DefaultRegistry {
        register_transfer_tool(DefaultRegistry::new(), Arc::clone(&self.store))
    }

    async fn run_tool_direct(&self, arguments: serde_json::Value) -> Result<String, String> {
        let tool = self
            .registry()
            .tool("transferir")
            .expect("the tool is registered");
        let context = ToolContext {
            org: self.org,
            conversation: self.conversation,
            agent: self.agent,
            turn: TurnId::generate(),
            locale: PromptLocale::En,
            usage: UseTools::new(),
        };
        tool.run(context, arguments).await
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn text_script(text: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(text.to_owned()),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn call_script(calls: Vec<ToolCall>, reply: &str) -> Vec<Script> {
    let mut events: Vec<LlmEvent> = calls.into_iter().map(LlmEvent::Tool).collect();
    events.push(LlmEvent::End(FinishReason::ToolCalls));
    vec![Script::Events(events), text_script(reply)]
}

fn call(id: &str, arguments: serde_json::Value) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: "transferir".to_owned(),
        arguments,
    }
}

fn handoff_events(events: &[TurnEvent]) -> Vec<&TurnEvent> {
    events
        .iter()
        .filter(|event| matches!(event, TurnEvent::Handoff { .. }))
        .collect()
}

#[tokio::test]
async fn happy_path_transfers_with_one_audit_and_one_handoff_event() {
    let scenario = Scenario::new(
        "happy",
        Options {
            with_default_department: true,
            ..Options::default()
        },
    );
    let scripts = call_script(
        vec![call(
            "c1",
            serde_json::json!({"reason": "customer asked for a person"}),
        )],
        "A person from our team will continue with you.",
    );
    let (engine, _) = scenario.engine(scripts);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want to talk to a person", &mut observer)
        .await;

    let conversation = scenario.conversation();
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(
        conversation.target_department, scenario.handoff_department,
        "the handoff department wins over the default department"
    );
    let audits = scenario.transfer_audits();
    assert_eq!(audits.len(), 1, "exactly one transfer audit row");
    let detail: serde_json::Value =
        serde_json::from_str(&audits[0].detail_json).expect("detail is JSON");
    assert_eq!(detail["origin"], "tool");
    assert_eq!(detail["tool"], "transferir");
    assert_eq!(detail["reason"], "customer asked for a person");

    let record = scenario.tools_json();
    let calls = record["calls"].as_array().expect("list of calls");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["name"], "transferir");
    assert_eq!(calls[0]["state"], "executed");

    let handed_off = handoff_events(&observer.events);
    assert_eq!(handed_off.len(), 1, "exactly one Handoff event");
    match handed_off[0] {
        TurnEvent::Handoff {
            department,
            risk_kind,
            guidance,
        } => {
            assert_eq!(*department, scenario.handoff_department);
            assert!(risk_kind.is_none());
            assert!(!guidance);
        }
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn not_offered_when_tool_is_disabled() {
    let scenario = Scenario::new(
        "tool-off",
        Options {
            tool_enabled: false,
            ..Options::default()
        },
    );
    let (engine, fake) = scenario.engine(vec![text_script("Hello! How can I help?")]);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want to talk to a person", &mut observer)
        .await;
    let requests = fake.received();
    assert_eq!(requests.len(), 1);
    assert!(
        !requests[0]
            .tools
            .iter()
            .any(|tool| tool.name == "transferir"),
        "transferir must not be offered when disabled: {:?}",
        requests[0].tools
    );
    assert_eq!(scenario.conversation().status, ConversationStatus::Open);
}

#[tokio::test]
async fn not_offered_when_human_handoff_is_disabled() {
    let scenario = Scenario::new(
        "handoff-off",
        Options {
            handoff_active: false,
            ..Options::default()
        },
    );
    let (engine, fake) = scenario.engine(vec![text_script("Hello! How can I help?")]);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want to talk to a person", &mut observer)
        .await;
    let requests = fake.received();
    assert_eq!(requests.len(), 1);
    assert!(
        !requests[0]
            .tools
            .iter()
            .any(|tool| tool.name == "transferir"),
        "transferir must not be offered when human handoff is off: {:?}",
        requests[0].tools
    );
}

#[tokio::test]
async fn not_offered_without_a_destination() {
    let scenario = Scenario::new(
        "no-destination",
        Options {
            with_handoff_department: false,
            ..Options::default()
        },
    );
    let (engine, fake) = scenario.engine(vec![text_script("Hello! How can I help?")]);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want to talk to a person", &mut observer)
        .await;
    let requests = fake.received();
    assert_eq!(requests.len(), 1);
    assert!(
        !requests[0]
            .tools
            .iter()
            .any(|tool| tool.name == "transferir"),
        "transferir must not be offered without a destination: {:?}",
        requests[0].tools
    );
}

#[tokio::test]
async fn description_contains_handoff_situations_and_the_no_promise_rule() {
    let scenario = Scenario::new(
        "description",
        Options {
            jev_json: serde_json::json!({
                "handoff_situations": ["customer insists on a person", "legal threat"]
            })
            .to_string(),
            ..Options::default()
        },
    );
    let (engine, fake) = scenario.engine(vec![text_script("Hello! How can I help?")]);
    let mut observer = Recorder::default();
    scenario.run_turn(&engine, "hello", &mut observer).await;
    let requests = fake.received();
    let tool = requests[0]
        .tools
        .iter()
        .find(|tool| tool.name == "transferir")
        .expect("transferir is offered");
    assert!(
        tool.description.contains("customer insists on a person"),
        "description carries the situation: {}",
        tool.description
    );
    assert!(
        tool.description.contains("legal threat"),
        "description carries the situation: {}",
        tool.description
    );
    assert!(
        tool.description
            .contains("Do not promise a transfer in text"),
        "description carries the no-promise rule: {}",
        tool.description
    );
}

#[tokio::test]
async fn second_call_in_the_same_turn_is_idempotent() {
    let scenario = Scenario::new("idempotent", Options::default());
    let scripts = call_script(
        vec![
            call("c1", serde_json::json!({"reason": "first"})),
            call("c2", serde_json::json!({"reason": "second"})),
        ],
        "A person from our team will continue with you.",
    );
    let (engine, _) = scenario.engine(scripts);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want to talk to a person", &mut observer)
        .await;

    assert_eq!(
        scenario.conversation().status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        scenario.transfer_audits().len(),
        1,
        "the second call writes no second audit row"
    );
    let record = scenario.tools_json();
    let calls = record["calls"].as_array().expect("list of calls");
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["state"], "executed");
    assert_eq!(calls[1]["state"], "executed");
    assert!(
        calls[1]["result"]
            .as_str()
            .expect("result")
            .contains("already transferred"),
        "the second call reports already transferred: {}",
        calls[1]["result"]
    );
    assert!(
        calls[1]["result"]
            .as_str()
            .expect("result")
            .contains("Do not promise a time or deadline"),
        "the second call carries the no-timing rule: {}",
        calls[1]["result"]
    );
    assert_eq!(
        handoff_events(&observer.events).len(),
        1,
        "exactly one Handoff event for the single transfer"
    );
}

#[tokio::test]
async fn closed_conversation_returns_a_clear_error_without_state_change() {
    let scenario = Scenario::new("closed", Options::default());
    scenario
        .store
        .conversations()
        .close_by_agent(
            scenario.org,
            scenario.conversation,
            scenario.agent,
            "closed by the agent".to_owned(),
        )
        .expect("closes the conversation");
    assert_eq!(scenario.conversation().status, ConversationStatus::Closed);

    let result = scenario
        .run_tool_direct(serde_json::json!({"reason": "too late"}))
        .await;
    let error = result.expect_err("a closed conversation cannot be transferred");
    assert!(
        error.contains("closed"),
        "the error says the conversation is closed: {error}"
    );
    assert!(
        !error.starts_with("error:"),
        "the tool returns the bare message and the caller adds one prefix: {error}"
    );
    assert_eq!(scenario.conversation().status, ConversationStatus::Closed);
    assert_eq!(
        scenario.conversation().target_department,
        None,
        "no destination was written"
    );
    assert!(
        scenario.transfer_audits().is_empty(),
        "no transfer audit row was written"
    );
}

#[tokio::test]
async fn reason_is_truncated_to_300_chars_and_default_department_is_the_fallback() {
    let scenario = Scenario::new(
        "truncate",
        Options {
            with_handoff_department: false,
            with_default_department: true,
            ..Options::default()
        },
    );
    let long_reason = "a".repeat(400);
    let result = scenario
        .run_tool_direct(serde_json::json!({"reason": long_reason}))
        .await
        .expect("the transfer runs");
    assert!(
        result.contains("transferred to the human team"),
        "result text: {result}"
    );
    let conversation = scenario.conversation();
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(
        conversation.target_department, scenario.default_department,
        "the default department is the fallback destination"
    );
    let audits = scenario.transfer_audits();
    assert_eq!(audits.len(), 1);
    let detail: serde_json::Value =
        serde_json::from_str(&audits[0].detail_json).expect("detail is JSON");
    let reason = detail["reason"].as_str().expect("reason is text");
    assert_eq!(
        reason.chars().count(),
        300,
        "the reason is cut at 300 chars"
    );
    assert!(reason.chars().all(|character| character == 'a'));
}

#[tokio::test]
async fn offered_on_the_whatsapp_channel() {
    let scenario = Scenario::new(
        "whatsapp-channel",
        Options {
            channel: "whatsapp".to_owned(),
            ..Options::default()
        },
    );
    let (engine, fake) = scenario.engine(vec![text_script("Hello! How can I help?")]);
    let mut observer = Recorder::default();
    scenario.run_turn(&engine, "hello", &mut observer).await;
    let requests = fake.received();
    assert!(
        requests[0]
            .tools
            .iter()
            .any(|tool| tool.name == "transferir"),
        "transferir is offered on a non-site channel: {:?}",
        requests[0].tools
    );
}

#[tokio::test]
async fn null_reason_is_treated_as_absent() {
    let scenario = Scenario::new("null-reason", Options::default());
    let result = scenario
        .run_tool_direct(serde_json::json!({"reason": null}))
        .await
        .expect("a null reason transfers like an absent reason");
    assert!(
        result.contains("transferred to the human team"),
        "result text: {result}"
    );
    let audits = scenario.transfer_audits();
    assert_eq!(audits.len(), 1);
    let detail: serde_json::Value =
        serde_json::from_str(&audits[0].detail_json).expect("detail is JSON");
    assert_eq!(detail["reason"], "");
}

#[tokio::test]
async fn non_string_reason_is_rejected() {
    let scenario = Scenario::new("bad-reason", Options::default());
    let error = scenario
        .run_tool_direct(serde_json::json!({"reason": 42}))
        .await
        .expect_err("a non-string reason is rejected");
    assert!(
        error.contains("must be a string"),
        "the error names the argument: {error}"
    );
    assert!(
        !error.starts_with("error:"),
        "the tool returns the bare message and the caller adds one prefix: {error}"
    );
    assert_eq!(scenario.conversation().status, ConversationStatus::Open);
    assert!(scenario.transfer_audits().is_empty());
}

#[tokio::test]
async fn already_transferred_result_carries_the_no_timing_rule() {
    let scenario = Scenario::new("already", Options::default());
    scenario
        .run_tool_direct(serde_json::json!({"reason": "first"}))
        .await
        .expect("the first transfer runs");
    let result = scenario
        .run_tool_direct(serde_json::json!({"reason": "second"}))
        .await
        .expect("the second call is idempotent");
    assert!(
        result.contains("already transferred"),
        "result text: {result}"
    );
    assert!(
        result.contains("Do not promise a time or deadline"),
        "the already transferred text carries the no-timing rule: {result}"
    );
    assert_eq!(scenario.transfer_audits().len(), 1);
}

#[tokio::test]
async fn tool_error_reaches_the_model_with_a_single_error_prefix() {
    let scenario = Scenario::new(
        "single-prefix",
        Options {
            handoff_active: false,
            ..Options::default()
        },
    );
    let scripts = call_script(
        vec![call("c1", serde_json::json!({"reason": "help"}))],
        "I cannot transfer you right now.",
    );
    let (engine, _) = scenario.engine(scripts);
    let mut observer = Recorder::default();
    scenario
        .run_turn(&engine, "I want a person", &mut observer)
        .await;
    let record = scenario.tools_json();
    let calls = record["calls"].as_array().expect("list of calls");
    assert_eq!(calls.len(), 1);
    let result = calls[0]["result"].as_str().expect("result");
    assert!(
        result.starts_with("error: human handoff is not enabled"),
        "exactly one error prefix reaches the model: {result}"
    );
    assert!(
        !result.starts_with("error: error:"),
        "no double error prefix: {result}"
    );
}
