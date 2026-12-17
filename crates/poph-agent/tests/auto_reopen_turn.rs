use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::future::BoxFuture;
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{NoopObserver, TurnEngine, TurnInput, TurnOptions, TurnSummary};
use poph_core::llm::{
    FakeProvider, FinishReason, LlmError, LlmEvent, LlmProvider, LlmStream, Request, Script,
    ToolCall, Usage,
};
use poph_store::{
    ConversationStatus, Direction, NewAgent, NewConversation, NewMessage, NewOrg, Origin, Page,
    Role, Store, TurnState,
};
use poph_types::{AgentId, ClosedBy, ConversationId, MessageId, OrgId, RecordStatus};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Arc<Store>,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-reopen-turn-{label}-{}-{}",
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
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        Self {
            folder,
            store,
            org,
            agent,
        }
    }

    fn enable_tools(&self, tools: &[&str]) {
        let structured = json!({
            "tone": { "language": "en" },
            "tools": tools
                .iter()
                .map(|name| json!({ "name": name, "enabled": true }))
                .collect::<Vec<_>>()
        })
        .to_string();
        let expected = match self.store.instructions().version(self.org, self.agent) {
            Ok(Some(version)) => version,
            _ => 0,
        };
        self.store
            .instructions()
            .save(
                self.org,
                self.agent,
                expected,
                &structured,
                "# Bia\n\nYou are the attendant.",
                true,
            )
            .expect("writes the instructions");
    }

    fn conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "test".to_owned(),
                    external_peer: Some("fictional-client".to_owned()),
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
                    origin: Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the customer message")
            .id
    }

    fn engine(&self, provider: Arc<dyn LlmProvider>, closing_tool: bool) -> TurnEngine {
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
        .with_summary(poph_agent::summary::SummaryOptions {
            active: false,
            ..poph_agent::summary::SummaryOptions::default()
        });
        if closing_tool {
            let registration = poph_agent::turn::register_flow_tools(
                poph_agent::turn::DefaultRegistry::new(),
                Arc::clone(&self.store),
                &poph_types::FlowsConfig::default(),
            );
            let registration =
                poph_agent::turn::register_closing_tool(registration, Arc::clone(&self.store));
            engine = engine.with_tools(Arc::new(registration));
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
            .expect("runs the turn")
    }

    fn status(&self, conversation: ConversationId) -> ConversationStatus {
        self.store
            .conversations()
            .get(self.org, conversation)
            .expect("reads the conversation")
            .status
    }

    fn outbound_texts(&self, conversation: ConversationId) -> Vec<String> {
        self.store
            .messages()
            .list(self.org, conversation, Page::with_limit(50))
            .expect("lists the messages")
            .into_iter()
            .filter(|m| m.direction == Direction::Outbound && m.role == Role::Assistant)
            .map(|m| m.text)
            .collect()
    }

    fn pending_outbox(&self, conversation: ConversationId) -> i64 {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.query_row(
            "SELECT count(*) FROM outbox
              WHERE org_id = ?1 AND conversation_id = ?2 AND state = 'pending'",
            params![self.org.to_string(), conversation.to_string()],
            |row| row.get(0),
        )
        .expect("counts the outbox")
    }

    fn assignee_is_null(&self, conversation: ConversationId) -> bool {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens the database");
        let found: Option<Option<String>> = conn
            .query_row(
                "SELECT assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                params![self.org.to_string(), conversation.to_string()],
                |row| row.get(0),
            )
            .optional()
            .expect("reads the assignee");
        matches!(found, Some(None))
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn text(content: &str) -> Script {
    Script::Events(vec![
        LlmEvent::Text(content.to_owned()),
        LlmEvent::Usage(Usage {
            input: 10,
            output: 5,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

fn call(name: &str, arguments: serde_json::Value) -> Script {
    Script::Events(vec![
        LlmEvent::Tool(ToolCall {
            id: "call-1".to_owned(),
            name: name.to_owned(),
            arguments,
        }),
        LlmEvent::End(FinishReason::Completed),
    ])
}

struct ClosingProvider {
    inner: Arc<FakeProvider>,
    store: Arc<Store>,
    org: OrgId,
    conversation: ConversationId,
    done: AtomicBool,
}

impl LlmProvider for ClosingProvider {
    fn stream<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<LlmStream, LlmError>> {
        Box::pin(async move {
            if !self.done.swap(true, Ordering::SeqCst) {
                let version = self
                    .store
                    .conversations()
                    .get(self.org, self.conversation)
                    .expect("reads the conversation")
                    .version;
                self.store
                    .conversations()
                    .close_audited(
                        self.org,
                        self.conversation,
                        version,
                        "admin-token".to_owned(),
                    )
                    .expect("closes the conversation mid-turn");
            }
            self.inner.stream(request).await
        })
    }
}

#[tokio::test]
async fn closing_tool_keeps_conversation_closed_and_sends_goodbye() {
    let c = Scenario::new("encerrar");
    c.enable_tools(&["atendimento_encerrar"]);
    let conversation = c.conversation();
    let provider: Arc<dyn LlmProvider> = Arc::new(FakeProvider::with_scripts(vec![
        call("atendimento_encerrar", json!({"reason": "resolved"})),
        text("Goodbye!"),
    ]));
    let engine = c.engine(provider, true);

    let trigger = c.say(conversation, "that is all, thanks");
    let summary = c.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(c.status(conversation), ConversationStatus::Closed);
    let case = c
        .store
        .cases()
        .by_conversation(c.org, conversation)
        .expect("reads the case")
        .expect("the conversation has a case");
    assert_eq!(case.status, RecordStatus::Closed);
    assert_eq!(case.closed_by, Some(ClosedBy::Agent));
    assert_eq!(c.outbound_texts(conversation), vec!["Goodbye!".to_owned()]);
    assert_eq!(c.pending_outbox(conversation), 1);
}

#[tokio::test]
async fn admin_close_mid_turn_is_reopened_by_the_reply() {
    let c = Scenario::new("admin-mid-turn");
    let conversation = c.conversation();
    let provider: Arc<dyn LlmProvider> = Arc::new(ClosingProvider {
        inner: Arc::new(FakeProvider::with_scripts(vec![text("Still here")])),
        store: Arc::clone(&c.store),
        org: c.org,
        conversation,
        done: AtomicBool::new(false),
    });
    let engine = c.engine(provider, false);

    let trigger = c.say(conversation, "are you there?");
    let summary = c.turn(&engine, conversation, trigger).await;

    assert_eq!(summary.state, TurnState::Completed);
    assert_eq!(c.status(conversation), ConversationStatus::Open);
    assert!(c.assignee_is_null(conversation));
    assert_eq!(
        c.outbound_texts(conversation),
        vec!["Still here".to_owned()]
    );
    assert_eq!(c.pending_outbox(conversation), 1);
}

#[tokio::test]
async fn customer_message_on_closed_test_conversation_runs_the_turn() {
    let c = Scenario::new("test-reopen");
    let conversation = c.conversation();
    let provider: Arc<dyn LlmProvider> = Arc::new(FakeProvider::with_scripts(vec![
        text("first reply"),
        text("second reply"),
    ]));
    let engine = c.engine(provider, false);

    let first_trigger = c.say(conversation, "hello");
    let first = c.turn(&engine, conversation, first_trigger).await;
    assert_eq!(first.state, TurnState::Completed);

    assert!(
        c.store
            .conversations()
            .close_by_agent(c.org, conversation, c.agent, "resolved".to_owned())
            .expect("closes the conversation")
    );
    assert_eq!(c.status(conversation), ConversationStatus::Closed);

    let second_trigger = c
        .store
        .messages()
        .write_with_attachments(
            c.org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                text: "I am back".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: Origin::Agent,
                author_name: None,
            },
            &[],
        )
        .expect("writes the customer message")
        .id;
    assert_eq!(c.status(conversation), ConversationStatus::Open);

    let second = c.turn(&engine, conversation, second_trigger).await;
    assert_eq!(second.state, TurnState::Completed);
    assert_eq!(
        c.outbound_texts(conversation),
        vec!["first reply".to_owned(), "second reply".to_owned()]
    );
}
