use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Conversation, ConversationStatus, Direction, NewAgent, NewConversation, NewMessage, NewOrg,
    NewOutboxItem, Org, Origin, OutboxState, Page, Role, SiteSubmission, Store,
};
use poph_types::{AgentId, ConversationId, OrgId, RecordStatus};
use rusqlite::{Connection, OptionalExtension, params};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-reopen-msg-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(1_700_000_000_000));
        let tick = now.clone();
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || tick.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            now,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn advance(&self) {
        self.now.fetch_add(1_000, Ordering::SeqCst);
    }

    fn org_and_agent(&self, slug: &str) -> (Org, AgentId) {
        let org = self
            .store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org");
        let agent = self
            .store()
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: "bia".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent");
        (org, agent.id)
    }

    fn conversation(&self, org: &Org, agent: AgentId, channel: &str) -> Conversation {
        self.store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(format!("peer-{channel}")),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn status(&self, org: OrgId, conversation: ConversationId) -> ConversationStatus {
        self.store()
            .conversations()
            .get(org, conversation)
            .expect("reads the conversation")
            .status
    }

    fn close_by_admin(&self, org: &Org, conversation: &Conversation) {
        let version = self
            .store()
            .conversations()
            .get(org.id, conversation.id)
            .expect("reads the conversation")
            .version;
        self.store()
            .conversations()
            .close_audited(org.id, conversation.id, version, "token".to_owned())
            .expect("closes the conversation");
    }

    fn connection(&self) -> Connection {
        Connection::open(self.store().harness_path()).expect("opens the database to check")
    }

    fn count(&self, org: OrgId, conversation: ConversationId, sql: &str) -> i64 {
        self.connection()
            .query_row(
                sql,
                params![org.to_string(), conversation.to_string()],
                |row| row.get(0),
            )
            .expect("counts the rows")
    }

    fn assignee_is_null(&self, org: OrgId, conversation: ConversationId) -> bool {
        let found: Option<Option<String>> = self
            .connection()
            .query_row(
                "SELECT assignee_id FROM conversations WHERE org_id = ?1 AND id = ?2",
                params![org.to_string(), conversation.to_string()],
                |row| row.get(0),
            )
            .optional()
            .expect("reads the assignee");
        matches!(found, Some(None))
    }

    fn updated_events(&self, org: OrgId, conversation: ConversationId) -> i64 {
        self.count(
            org,
            conversation,
            "SELECT count(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'conversation.updated'",
        )
    }

    fn reopen_audits(&self, org: OrgId, conversation: ConversationId) -> i64 {
        self.count(
            org,
            conversation,
            "SELECT count(*) FROM audit_log
              WHERE org_id = ?1 AND action = 'reopen' AND entity = 'conversation' AND entity_id = ?2",
        )
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn force_status(c: &Scenario, org: OrgId, conversation: ConversationId, status: &str) {
    c.connection()
        .execute(
            "UPDATE conversations SET status = ?3, version = version + 1, updated_at = ?4
              WHERE org_id = ?1 AND id = ?2",
            params![
                org.to_string(),
                conversation.to_string(),
                status,
                1_700_000_100_000_i64
            ],
        )
        .expect("forces the conversation status");
}

fn customer_message(conversation: ConversationId, text: &str) -> NewMessage {
    NewMessage {
        conversation_id: conversation,
        direction: Direction::Inbound,
        role: Role::User,
        origin: Origin::Agent,
        author_name: None,
        text: text.to_owned(),
        attachments_json: "[]".to_owned(),
        external_id: None,
        turn_id: None,
    }
}

fn agent_reply(conversation: ConversationId, turn: Option<poph_types::TurnId>) -> NewMessage {
    NewMessage {
        conversation_id: conversation,
        direction: Direction::Outbound,
        role: Role::Assistant,
        origin: Origin::Agent,
        author_name: None,
        text: "reply".to_owned(),
        attachments_json: "[]".to_owned(),
        external_id: None,
        turn_id: turn,
    }
}

#[test]
fn customer_with_attachments_reopens_closed_test_conversation() {
    let c = Scenario::new("attachments");
    let (org, agent) = c.org_and_agent("attachments");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    c.close_by_admin(&org, &conversation);
    let updated_after_close = c.updated_events(org.id, conversation.id);

    let (message, reopened) = c
        .store()
        .messages()
        .write_with_attachments_reopened(org.id, customer_message(conversation.id, "hello"), &[])
        .expect("writes the customer message");

    assert!(reopened);
    assert_eq!(message.conversation_id, conversation.id);
    assert_eq!(c.status(org.id, conversation.id), ConversationStatus::Open);
    assert!(c.assignee_is_null(org.id, conversation.id));
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
    assert_eq!(
        c.updated_events(org.id, conversation.id),
        updated_after_close + 1
    );
    let case = c
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("reads the case")
        .expect("the test conversation has a case");
    assert_eq!(case.status, RecordStatus::Open);

    let (_, reopened_again) = c
        .store()
        .messages()
        .write_with_attachments_reopened(org.id, customer_message(conversation.id, "again"), &[])
        .expect("writes another customer message");
    assert!(!reopened_again);
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
}

#[test]
fn customer_write_reopens_closed_whatsapp_conversation() {
    let c = Scenario::new("write-customer");
    let (org, agent) = c.org_and_agent("write-customer");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    c.close_by_admin(&org, &conversation);

    c.store()
        .messages()
        .write(org.id, customer_message(conversation.id, "back again"))
        .expect("writes the customer message");

    assert_eq!(c.status(org.id, conversation.id), ConversationStatus::Open);
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
}

#[test]
fn agent_reply_reopens_when_admin_closed_after_turn_start() {
    let c = Scenario::new("agent-admin-close");
    let (org, agent) = c.org_and_agent("agent-admin-close");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    c.advance();
    c.close_by_admin(&org, &conversation);
    let updated_after_close = c.updated_events(org.id, conversation.id);
    c.advance();

    let (message, output) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, Some(turn.id)),
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"reply\"}".to_owned(),
            },
        )
        .expect("writes the agent reply");

    assert_eq!(message.conversation_id, conversation.id);
    assert_eq!(output.state, OutboxState::Pending);
    assert_eq!(c.status(org.id, conversation.id), ConversationStatus::Open);
    assert!(c.assignee_is_null(org.id, conversation.id));
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
    assert_eq!(
        c.updated_events(org.id, conversation.id),
        updated_after_close + 1
    );
}

#[test]
fn agent_reply_stays_closed_when_same_turn_closed_at_same_tick() {
    let c = Scenario::new("same-turn");
    let (org, agent) = c.org_and_agent("same-turn");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    let closed_now = c
        .store()
        .conversations()
        .close_by_agent(org.id, conversation.id, agent, "resolved".to_owned())
        .expect("closes by agent");
    assert!(closed_now);
    let updated_after_close = c.updated_events(org.id, conversation.id);
    c.advance();

    let (message, output) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, Some(turn.id)),
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"goodbye\"}".to_owned(),
            },
        )
        .expect("writes the final reply");

    assert_eq!(message.text, "reply");
    let stored = c
        .store()
        .messages()
        .list(org.id, conversation.id, Page::with_limit(10))
        .expect("lists the messages");
    assert!(stored.iter().any(|m| m.id == message.id));
    assert_eq!(output.state, OutboxState::Pending);
    assert_eq!(
        c.count(
            org.id,
            conversation.id,
            "SELECT count(*) FROM outbox WHERE org_id = ?1 AND conversation_id = ?2 AND state = 'pending'",
        ),
        1
    );
    assert_eq!(
        c.status(org.id, conversation.id),
        ConversationStatus::Closed
    );
    assert_eq!(c.reopen_audits(org.id, conversation.id), 0);
    assert_eq!(
        c.updated_events(org.id, conversation.id),
        updated_after_close + 1
    );
}

#[test]
fn agent_reply_reopens_when_agent_closed_before_this_turn_started() {
    let c = Scenario::new("agent-close-before-turn");
    let (org, agent) = c.org_and_agent("agent-close-before-turn");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    assert!(
        c.store()
            .conversations()
            .close_by_agent(org.id, conversation.id, agent, "resolved".to_owned())
            .expect("closes by agent")
    );
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    c.advance();

    c.store()
        .messages()
        .write(org.id, agent_reply(conversation.id, Some(turn.id)))
        .expect("writes the agent reply");

    assert_eq!(c.status(org.id, conversation.id), ConversationStatus::Open);
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
}

#[test]
fn agent_reply_without_turn_reopens() {
    let c = Scenario::new("agent-no-turn");
    let (org, agent) = c.org_and_agent("agent-no-turn");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    c.close_by_admin(&org, &conversation);
    c.advance();

    c.store()
        .messages()
        .write(org.id, agent_reply(conversation.id, None))
        .expect("writes the agent reply");

    assert_eq!(c.status(org.id, conversation.id), ConversationStatus::Open);
    assert_eq!(c.reopen_audits(org.id, conversation.id), 1);
}

#[test]
fn tool_and_system_messages_never_reopen() {
    let c = Scenario::new("tool-system");
    let (org, agent) = c.org_and_agent("tool-system");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    c.close_by_admin(&org, &conversation);

    for (direction, role) in [
        (Direction::Outbound, Role::Tool),
        (Direction::Inbound, Role::System),
        (Direction::Outbound, Role::System),
    ] {
        c.store()
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation.id,
                    direction,
                    role,
                    origin: Origin::Agent,
                    author_name: None,
                    text: "internal".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the internal message");
        assert_eq!(
            c.status(org.id, conversation.id),
            ConversationStatus::Closed
        );
    }
    assert_eq!(c.reopen_audits(org.id, conversation.id), 0);
}

#[test]
fn internal_and_assistant_channels_never_reopen() {
    let c = Scenario::new("channels");
    let (org, agent) = c.org_and_agent("channels");
    for channel in ["internal", "assistant"] {
        let conversation = c.conversation(&org, agent, channel);
        c.advance();
        c.close_by_admin(&org, &conversation);
        c.store()
            .messages()
            .write(org.id, customer_message(conversation.id, "hello"))
            .expect("writes the customer message");
        c.store()
            .messages()
            .write(org.id, agent_reply(conversation.id, None))
            .expect("writes the agent reply");
        assert_eq!(
            c.status(org.id, conversation.id),
            ConversationStatus::Closed,
            "channel {channel}"
        );
        assert_eq!(
            c.reopen_audits(org.id, conversation.id),
            0,
            "channel {channel}"
        );
    }
}

#[test]
fn site_submit_reopens_closed_and_refuses_transferred() {
    let c = Scenario::new("site");
    let (org, agent) = c.org_and_agent("site");
    let (site_conversation, created) = c
        .store()
        .site_chat()
        .create(org.id, agent, "visitor-1".to_owned())
        .expect("creates the site conversation");
    assert!(created);
    c.advance();
    force_status(&c, org.id, site_conversation, "closed");
    let updated_after_close = c.updated_events(org.id, site_conversation);

    let submission = c
        .store()
        .site_chat()
        .submit(
            org.id,
            site_conversation,
            "key-1".to_owned(),
            "hello".to_owned(),
        )
        .expect("accepts the site message");

    assert!(matches!(submission, SiteSubmission::Accepted(..)));
    assert_eq!(
        c.status(org.id, site_conversation),
        ConversationStatus::Open
    );
    assert_eq!(c.reopen_audits(org.id, site_conversation), 1);
    assert_eq!(
        c.updated_events(org.id, site_conversation),
        updated_after_close + 1
    );

    let other = ConversationId::generate();
    c.connection()
        .execute(
            "INSERT INTO conversations (id, org_id, agent_id, integration_id, channel, external_peer,
                                        status, target_department_id, summary, version, created_at,
                                        updated_at, last_message_at)
             VALUES (?1, ?2, ?3, NULL, 'site', 'peer-transferred', 'transferred', NULL, NULL, 1, ?4, ?4, NULL)",
            params![
                other.to_string(),
                org.id.to_string(),
                agent.to_string(),
                1_700_000_000_000_i64
            ],
        )
        .expect("inserts the transferred site conversation");
    let refused =
        c.store()
            .site_chat()
            .submit(org.id, other, "key-2".to_owned(), "hello".to_owned());
    assert!(refused.is_err());
    assert_eq!(c.status(org.id, other), ConversationStatus::Transferred);
    assert_eq!(c.reopen_audits(org.id, other), 0);
}
