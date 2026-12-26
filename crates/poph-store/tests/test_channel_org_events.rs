use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Conversation, ConversationStatus, Direction, NewAdapterMessage, NewAdapterTurn, NewAgent,
    NewChannelAttachment, NewChannelInboxItem, NewConversation, NewHumanMessage, NewMessage,
    NewOrg, NewOutboxItem, Org, OrgEvent, Origin, OutboxItem, Role, SiteOutcome, SiteReply,
    SiteSubmission, SiteTurnKey, Store,
};
use poph_types::{AgentId, ConversationId, IntegrationId, OrgId, TurnId};
use serde_json::Value;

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
            "poph-test-events-{label}-{}-{n}",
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

    fn last_seq(&self, org: OrgId) -> u64 {
        self.store()
            .org_events()
            .list_since(org, None, 1000)
            .expect("lists the events")
            .last()
            .map(|event| event.seq)
            .unwrap_or(0)
    }

    fn events_since(&self, org: OrgId, after: u64, conversation: ConversationId) -> Vec<OrgEvent> {
        self.store()
            .org_events()
            .list_since(org, Some(after), 1000)
            .expect("lists the events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(conversation))
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn customer_message(
    conversation: ConversationId,
    text: &str,
    external_id: Option<String>,
) -> NewMessage {
    NewMessage {
        conversation_id: conversation,
        direction: Direction::Inbound,
        role: Role::User,
        origin: Origin::Agent,
        author_name: None,
        text: text.to_owned(),
        attachments_json: "[]".to_owned(),
        external_id,
        turn_id: None,
    }
}

fn agent_reply(conversation: ConversationId, turn: TurnId, text: &str) -> NewMessage {
    NewMessage {
        conversation_id: conversation,
        direction: Direction::Outbound,
        role: Role::Assistant,
        origin: Origin::Agent,
        author_name: None,
        text: text.to_owned(),
        attachments_json: "[]".to_owned(),
        external_id: None,
        turn_id: Some(turn),
    }
}

fn text_output(conversation: ConversationId, turn: TurnId, text: &str) -> NewOutboxItem {
    NewOutboxItem {
        conversation_id: conversation,
        turn_id: turn,
        seq: 0,
        kind: "text".to_owned(),
        content_json: serde_json::json!({ "text": text }).to_string(),
    }
}

fn payload(event: &OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload")
}

fn payload_keys(event: &OrgEvent) -> BTreeSet<String> {
    payload(event)
        .as_object()
        .expect("payload object")
        .keys()
        .cloned()
        .collect()
}

fn kinds(events: &[OrgEvent]) -> Vec<&str> {
    events.iter().map(|event| event.kind.as_str()).collect()
}

fn outbox_message_id(c: &Scenario, item: &OutboxItem) -> Option<String> {
    let db = rusqlite::Connection::open(c.folder.join("harness.db")).expect("opens the database");
    db.query_row(
        "SELECT message_id FROM outbox WHERE id = ?1",
        [item.id.to_string()],
        |row| row.get(0),
    )
    .expect("reads the outbox message link")
}

fn key_set(keys: &[&str]) -> BTreeSet<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn assert_message_event(event: &OrgEvent, conversation: ConversationId, message: &str) {
    assert_eq!(event.kind, "message.created");
    assert_eq!(
        payload_keys(event),
        key_set(&[
            "conversation_id",
            "message_id",
            "direction",
            "role",
            "origin",
            "author_id",
        ])
    );
    let body = payload(event);
    assert_eq!(body["conversation_id"], conversation.to_string());
    assert_eq!(body["message_id"], message);
    assert_eq!(body["direction"], "in");
    assert_eq!(body["role"], "user");
    assert_eq!(body["origin"], "agent");
    assert!(body["author_id"].is_null());
}

fn assert_agent_message_event(event: &OrgEvent, conversation: ConversationId, message: &str) {
    assert_eq!(event.kind, "message.created");
    assert_eq!(
        payload_keys(event),
        key_set(&[
            "conversation_id",
            "message_id",
            "direction",
            "role",
            "origin",
            "author_id",
        ])
    );
    let body = payload(event);
    assert_eq!(body["conversation_id"], conversation.to_string());
    assert_eq!(body["message_id"], message);
    assert_eq!(body["direction"], "out");
    assert_eq!(body["role"], "assistant");
    assert_eq!(body["origin"], "agent");
    assert!(body["author_id"].is_null());
}

fn assert_conversation_event(event: &OrgEvent, conversation: ConversationId, status: &str) {
    assert_eq!(event.kind, "conversation.updated");
    assert_eq!(
        payload_keys(event),
        key_set(&[
            "conversation_id",
            "status",
            "assignee_id",
            "target_department_id",
        ])
    );
    let body = payload(event);
    assert_eq!(body["conversation_id"], conversation.to_string());
    assert_eq!(body["status"], status);
}

fn attachment() -> NewChannelAttachment {
    NewChannelAttachment {
        name: "note.txt".to_owned(),
        mime: "text/plain".to_owned(),
        size_bytes: 5,
        sha256: "abc123".to_owned(),
        blob_path: "orgs/test/blob".to_owned(),
        extracted_text: None,
        extraction_status: "ok",
        stored_at: None,
    }
}

#[test]
fn test_text_write_publishes_message_and_conversation_events() {
    let c = Scenario::new("text-write");
    let (org, agent) = c.org_and_agent("text-write");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();

    let after = c.last_seq(org.id);
    let message = c
        .store()
        .messages()
        .write(org.id, customer_message(conversation.id, "hello", None))
        .expect("writes the customer message");

    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");
}

#[test]
fn test_attachment_write_publishes_same_events_as_whatsapp_inbound() {
    let c = Scenario::new("attachment-write");
    let (org, agent) = c.org_and_agent("attachment-write");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();

    let after = c.last_seq(org.id);
    let (message, reopened) = c
        .store()
        .messages()
        .write_with_attachments_reopened(
            org.id,
            customer_message(conversation.id, "see the file", None),
            &[attachment()],
        )
        .expect("writes the customer message with its attachment");
    assert!(!reopened);

    let test_events = c.events_since(org.id, after, conversation.id);
    assert_eq!(
        kinds(&test_events),
        ["message.created", "conversation.updated"]
    );
    assert_message_event(&test_events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&test_events[1], conversation.id, "open");

    let integration: IntegrationId = c
        .store()
        .create_integration(org.id, agent, "whatsapp".into(), "active".into())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let whatsapp_after = c.last_seq(org.id);
    let received = c
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "w-1".to_owned(),
                peer: "peer-w".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the whatsapp message");
    let whatsapp_events = c.events_since(org.id, whatsapp_after, received.message.conversation_id);
    assert_eq!(
        kinds(&whatsapp_events),
        ["message.created", "conversation.updated"]
    );
    assert_eq!(
        payload_keys(&test_events[0]),
        payload_keys(&whatsapp_events[0])
    );
    assert_eq!(
        payload_keys(&test_events[1]),
        payload_keys(&whatsapp_events[1])
    );
    assert_eq!(
        payload(&test_events[0])["direction"],
        payload(&whatsapp_events[0])["direction"]
    );
    assert_eq!(
        payload(&test_events[0])["role"],
        payload(&whatsapp_events[0])["role"]
    );
    assert_eq!(
        payload(&test_events[0])["origin"],
        payload(&whatsapp_events[0])["origin"]
    );
}

#[test]
fn test_duplicate_write_publishes_no_extra_events() {
    let c = Scenario::new("duplicate-write");
    let (org, agent) = c.org_and_agent("duplicate-write");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();

    let after = c.last_seq(org.id);
    let first = c
        .store()
        .messages()
        .write(
            org.id,
            customer_message(conversation.id, "hello", Some("dup-1".to_owned())),
        )
        .expect("writes the customer message");
    let published = c.events_since(org.id, after, conversation.id);
    assert_eq!(
        kinds(&published),
        ["message.created", "conversation.updated"]
    );

    let second = c
        .store()
        .messages()
        .write(
            org.id,
            customer_message(conversation.id, "hello", Some("dup-1".to_owned())),
        )
        .expect("replays the customer message");
    assert_eq!(second.id, first.id);
    assert_eq!(
        c.events_since(org.id, after, conversation.id).len(),
        published.len()
    );
    assert!(
        c.events_since(
            org.id,
            published.last().expect("published event").seq,
            conversation.id,
        )
        .is_empty()
    );
}

#[test]
fn reopened_test_conversation_publishes_one_of_each_event() {
    let c = Scenario::new("reopen-write");
    let (org, agent) = c.org_and_agent("reopen-write");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    c.close_by_admin(&org, &conversation);

    let after = c.last_seq(org.id);
    let (message, reopened) = c
        .store()
        .messages()
        .write_with_attachments_reopened(
            org.id,
            customer_message(conversation.id, "back again", None),
            &[],
        )
        .expect("writes the customer message");
    assert!(reopened);

    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");

    let after_second_write = c.last_seq(org.id);
    let (second, reopened_again) = c
        .store()
        .messages()
        .write_with_attachments_reopened(
            org.id,
            customer_message(conversation.id, "and again", None),
            &[],
        )
        .expect("writes another customer message");
    assert!(!reopened_again);

    let second_events = c.events_since(org.id, after_second_write, conversation.id);
    assert_eq!(
        kinds(&second_events),
        ["message.created", "conversation.updated"]
    );
    assert_message_event(&second_events[0], conversation.id, &second.id.to_string());
    assert_conversation_event(&second_events[1], conversation.id, "open");
}

#[test]
fn external_channel_writes_publish_and_internal_assistant_and_cli_do_not() {
    let c = Scenario::new("other-channels");
    let (org, agent) = c.org_and_agent("other-channels");

    let whatsapp = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let after = c.last_seq(org.id);
    let message = c
        .store()
        .messages()
        .write(org.id, customer_message(whatsapp.id, "hello", None))
        .expect("writes the whatsapp customer message");
    let events = c.events_since(org.id, after, whatsapp.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_message_event(&events[0], whatsapp.id, &message.id.to_string());
    assert_conversation_event(&events[1], whatsapp.id, "open");

    for channel in ["internal", "assistant", "cli"] {
        let conversation = c.conversation(&org, agent, channel);
        c.advance();
        let after = c.last_seq(org.id);
        c.store()
            .messages()
            .write(org.id, customer_message(conversation.id, "hello", None))
            .expect("writes the customer message");
        assert!(
            c.events_since(org.id, after, conversation.id).is_empty(),
            "channel {channel} publishes no org events from write"
        );
    }
}

#[test]
fn test_agent_reply_publishes_same_events_as_whatsapp_inbound() {
    let c = Scenario::new("agent-reply");
    let (org, agent) = c.org_and_agent("agent-reply");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");

    let after = c.last_seq(org.id);
    let (message, item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply with its output");
    assert_eq!(item.turn_id, turn.id);

    let test_events = c.events_since(org.id, after, conversation.id);
    assert_eq!(
        kinds(&test_events),
        ["message.created", "conversation.updated"]
    );
    assert_agent_message_event(&test_events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&test_events[1], conversation.id, "open");

    let integration: IntegrationId = c
        .store()
        .create_integration(org.id, agent, "whatsapp".into(), "active".into())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let whatsapp_after = c.last_seq(org.id);
    let received = c
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "w-agent-1".to_owned(),
                peer: "peer-w".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the whatsapp message");
    let whatsapp_events = c.events_since(org.id, whatsapp_after, received.message.conversation_id);
    assert_eq!(
        kinds(&whatsapp_events),
        ["message.created", "conversation.updated"]
    );
    assert_eq!(
        payload_keys(&test_events[0]),
        payload_keys(&whatsapp_events[0])
    );
    assert_eq!(
        payload_keys(&test_events[1]),
        payload_keys(&whatsapp_events[1])
    );
}

#[test]
fn test_agent_reply_replay_publishes_no_extra_events() {
    let c = Scenario::new("agent-replay");
    let (org, agent) = c.org_and_agent("agent-replay");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");

    let after = c.last_seq(org.id);
    let (_message, item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    let published = c.events_since(org.id, after, conversation.id);
    assert_eq!(
        kinds(&published),
        ["message.created", "conversation.updated"]
    );

    let (_replayed_message, replayed_item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("replays the agent reply");
    assert_eq!(replayed_item.id, item.id);
    assert_eq!(
        c.events_since(org.id, after, conversation.id).len(),
        published.len()
    );
    assert!(
        c.events_since(
            org.id,
            published.last().expect("published event").seq,
            conversation.id,
        )
        .is_empty()
    );
}

#[test]
fn whatsapp_agent_reply_publishes_and_internal_assistant_and_cli_do_not() {
    let c = Scenario::new("agent-other-channels");
    let (org, agent) = c.org_and_agent("agent-other-channels");

    let whatsapp = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, whatsapp.id, Some(agent))
        .expect("starts the turn");
    let after = c.last_seq(org.id);
    let (message, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(whatsapp.id, turn.id, "agent reply"),
            text_output(whatsapp.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    let events = c.events_since(org.id, after, whatsapp.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], whatsapp.id, &message.id.to_string());
    assert_conversation_event(&events[1], whatsapp.id, "open");

    for channel in ["internal", "assistant", "cli"] {
        let conversation = c.conversation(&org, agent, channel);
        c.advance();
        let turn = c
            .store()
            .turns()
            .start(org.id, conversation.id, Some(agent))
            .expect("starts the turn");
        let after = c.last_seq(org.id);
        c.store()
            .messages()
            .write_with_output(
                org.id,
                agent_reply(conversation.id, turn.id, "agent reply"),
                text_output(conversation.id, turn.id, "agent reply"),
            )
            .expect("writes the agent reply");
        assert!(
            c.events_since(org.id, after, conversation.id).is_empty(),
            "channel {channel} publishes no org events from write_with_output"
        );
    }
}

#[test]
fn test_customer_and_agent_writes_publish_independently() {
    let c = Scenario::new("customer-and-agent");
    let (org, agent) = c.org_and_agent("customer-and-agent");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();

    let after_customer = c.last_seq(org.id);
    let customer = c
        .store()
        .messages()
        .write(org.id, customer_message(conversation.id, "hello", None))
        .expect("writes the customer message");
    let customer_events = c.events_since(org.id, after_customer, conversation.id);
    assert_eq!(
        kinds(&customer_events),
        ["message.created", "conversation.updated"]
    );
    assert_message_event(
        &customer_events[0],
        conversation.id,
        &customer.id.to_string(),
    );

    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    let after_agent = c.last_seq(org.id);
    let (reply, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    let agent_events = c.events_since(org.id, after_agent, conversation.id);
    assert_eq!(
        kinds(&agent_events),
        ["message.created", "conversation.updated"]
    );
    assert_agent_message_event(&agent_events[0], conversation.id, &reply.id.to_string());
    assert_conversation_event(&agent_events[1], conversation.id, "open");

    let all_events = c.events_since(org.id, after_customer, conversation.id);
    assert_eq!(
        kinds(&all_events),
        [
            "message.created",
            "conversation.updated",
            "turn.started",
            "message.created",
            "conversation.updated",
        ]
    );
}

#[test]
fn agent_reply_replay_after_admin_close_is_a_no_op() {
    let c = Scenario::new("agent-replay-closed");
    let (org, agent) = c.org_and_agent("agent-replay-closed");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    let (message, item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    c.advance();
    c.close_by_admin(&org, &conversation);
    let after_close = c.last_seq(org.id);
    c.advance();

    let (replayed_message, replayed_item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("replays the agent reply");

    assert_eq!(replayed_item.id, item.id);
    assert_eq!(replayed_message.id, message.id);
    assert_eq!(
        c.store()
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts messages"),
        1
    );
    assert_eq!(
        c.store()
            .outbox()
            .count_turn(org.id, turn.id)
            .expect("counts outbox"),
        1
    );
    assert_eq!(
        c.store()
            .conversations()
            .get(org.id, conversation.id)
            .expect("reads the conversation")
            .status,
        ConversationStatus::Closed
    );
    assert!(
        c.events_since(org.id, after_close, conversation.id)
            .is_empty()
    );
}

#[test]
fn agent_reply_replay_while_open_is_a_no_op() {
    let c = Scenario::new("agent-replay-open");
    let (org, agent) = c.org_and_agent("agent-replay-open");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    let (message, item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    let after_write = c.last_seq(org.id);
    c.advance();

    let (replayed_message, replayed_item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "agent reply"),
            text_output(conversation.id, turn.id, "agent reply"),
        )
        .expect("replays the agent reply");

    assert_eq!(replayed_item.id, item.id);
    assert_eq!(replayed_message.id, message.id);
    assert_eq!(
        c.store()
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts messages"),
        1
    );
    assert_eq!(
        c.store()
            .conversations()
            .get(org.id, conversation.id)
            .expect("reads the conversation")
            .status,
        ConversationStatus::Open
    );
    assert!(
        c.events_since(org.id, after_write, conversation.id)
            .is_empty()
    );
}

#[test]
fn foreign_org_turn_and_seq_fails_without_returning_other_org_outbox() {
    let c = Scenario::new("foreign-turn-scope");
    let (org_a, agent_a) = c.org_and_agent("foreign-a");
    let (org_b, agent_b) = c.org_and_agent("foreign-b");
    let conversation_a = c.conversation(&org_a, agent_a, "test");
    let conversation_b = c.conversation(&org_b, agent_b, "test");
    let turn = c
        .store()
        .turns()
        .start(org_a.id, conversation_a.id, Some(agent_a))
        .expect("starts the turn");
    let (_message_a, item_a) = c
        .store()
        .messages()
        .write_with_output(
            org_a.id,
            agent_reply(conversation_a.id, turn.id, "agent reply"),
            text_output(conversation_a.id, turn.id, "agent reply"),
        )
        .expect("writes the agent reply");
    let after_a = c.last_seq(org_a.id);
    let after_b = c.last_seq(org_b.id);

    let error = c
        .store()
        .messages()
        .write_with_output(
            org_b.id,
            agent_reply(conversation_b.id, turn.id, "agent reply"),
            text_output(conversation_b.id, turn.id, "agent reply"),
        )
        .expect_err("a foreign org turn and seq must fail");
    assert!(error.is_not_found());

    assert_eq!(
        c.store()
            .messages()
            .count_rows(org_b.id, conversation_b.id)
            .expect("counts messages"),
        0
    );
    assert!(
        c.store()
            .outbox()
            .list_pending(org_b.id, 10)
            .expect("lists pending")
            .is_empty()
    );
    assert!(
        c.events_since(org_b.id, after_b, conversation_b.id)
            .is_empty()
    );
    assert!(
        c.events_since(org_a.id, after_a, conversation_a.id)
            .is_empty()
    );
    let pending_a = c
        .store()
        .outbox()
        .list_pending(org_a.id, 10)
        .expect("lists pending");
    assert_eq!(pending_a.len(), 1);
    assert_eq!(pending_a[0].id, item_a.id);
    assert_eq!(pending_a[0].org_id, org_a.id);

    let conversation_a2 = c.conversation(&org_a, agent_a, "test");
    let error = c
        .store()
        .messages()
        .write_with_output(
            org_a.id,
            agent_reply(conversation_a2.id, turn.id, "agent reply"),
            text_output(conversation_a2.id, turn.id, "agent reply"),
        )
        .expect_err("a foreign conversation turn and seq must fail");
    assert!(error.is_not_found());
    assert_eq!(
        c.store()
            .messages()
            .count_rows(org_a.id, conversation_a2.id)
            .expect("counts messages"),
        0
    );
    assert!(
        c.events_since(org_a.id, after_a, conversation_a2.id)
            .is_empty()
    );
}

#[test]
fn reopened_test_conversation_agent_reply_publishes_one_of_each_event() {
    let c = Scenario::new("agent-reopen");
    let (org, agent) = c.org_and_agent("agent-reopen");
    let conversation = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    c.advance();
    c.close_by_admin(&org, &conversation);

    let after = c.last_seq(org.id);
    let (message, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "back again"),
            text_output(conversation.id, turn.id, "back again"),
        )
        .expect("writes the agent reply");

    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");
}

#[test]
fn foreign_org_reply_with_owner_turn_and_unused_seq_is_refused() {
    let c = Scenario::new("foreign-org-unused-seq");
    let (org_a, agent_a) = c.org_and_agent("owner-org");
    let (org_b, agent_b) = c.org_and_agent("foreign-org");
    let conversation_a = c.conversation(&org_a, agent_a, "test");
    let conversation_b = c.conversation(&org_b, agent_b, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org_a.id, conversation_a.id, Some(agent_a))
        .expect("starts the owner turn");
    c.advance();
    let mut part = text_output(conversation_a.id, turn.id, "part");
    part.seq = 1;
    let (_queued, item_a) = c
        .store()
        .outbox()
        .enqueue(org_a.id, part)
        .expect("queues the owner part");
    let after_a = c.last_seq(org_a.id);
    let after_b = c.last_seq(org_b.id);
    c.advance();

    let error = c
        .store()
        .messages()
        .write_with_output(
            org_b.id,
            agent_reply(conversation_b.id, turn.id, "wrong"),
            text_output(conversation_b.id, turn.id, "wrong"),
        )
        .expect_err("a foreign org reply with the owner turn must be refused");
    assert!(error.is_not_found());
    assert_eq!(
        c.store()
            .messages()
            .count_rows(org_b.id, conversation_b.id)
            .expect("counts foreign messages"),
        0
    );
    assert!(
        c.store()
            .outbox()
            .list_pending(org_b.id, 10)
            .expect("lists foreign pending")
            .is_empty()
    );
    assert_eq!(c.last_seq(org_b.id), after_b);
    assert_eq!(c.last_seq(org_a.id), after_a);
    assert!(
        c.events_since(org_b.id, after_b, conversation_b.id)
            .is_empty()
    );
    assert!(
        c.events_since(org_a.id, after_a, conversation_a.id)
            .is_empty()
    );
    assert_eq!(outbox_message_id(&c, &item_a), None);

    c.advance();
    let (reply, item) = c
        .store()
        .messages()
        .write_with_output(
            org_a.id,
            agent_reply(conversation_a.id, turn.id, "answer"),
            text_output(conversation_a.id, turn.id, "answer"),
        )
        .expect("the owner seq 0 is still accepted");
    assert_eq!(item.seq, 0);
    assert_eq!(
        outbox_message_id(&c, &item_a),
        Some(reply.id.to_string()),
        "the owner part links to the owner reply"
    );
    assert_eq!(outbox_message_id(&c, &item), Some(reply.id.to_string()));
}

#[test]
fn same_org_other_conversation_reply_with_turn_and_unused_seq_is_refused() {
    let c = Scenario::new("same-org-unused-seq");
    let (org, agent) = c.org_and_agent("same-org");
    let conversation_a = c.conversation(&org, agent, "test");
    let conversation_b = c.conversation(&org, agent, "test");
    assert_ne!(conversation_a.id, conversation_b.id);
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation_a.id, Some(agent))
        .expect("starts the owner turn");
    c.advance();
    let mut part = text_output(conversation_a.id, turn.id, "part");
    part.seq = 1;
    let (_queued, item_a) = c
        .store()
        .outbox()
        .enqueue(org.id, part)
        .expect("queues the owner part");
    let after_a = c.last_seq(org.id);
    c.advance();

    let error = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation_b.id, turn.id, "wrong"),
            text_output(conversation_b.id, turn.id, "wrong"),
        )
        .expect_err("a reply from another conversation with the owner turn must be refused");
    assert!(error.is_not_found());
    assert_eq!(
        c.store()
            .messages()
            .count_rows(org.id, conversation_b.id)
            .expect("counts other-conversation messages"),
        0
    );
    assert_eq!(
        c.store()
            .outbox()
            .count_turn(org.id, turn.id)
            .expect("counts owner turn outbox"),
        1
    );
    assert_eq!(c.last_seq(org.id), after_a);
    assert!(
        c.events_since(org.id, after_a, conversation_b.id)
            .is_empty()
    );
    assert!(
        c.events_since(org.id, after_a, conversation_a.id)
            .is_empty()
    );
    assert_eq!(outbox_message_id(&c, &item_a), None);

    c.advance();
    let (reply, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation_a.id, turn.id, "answer"),
            text_output(conversation_a.id, turn.id, "answer"),
        )
        .expect("the owner seq 0 is still accepted");
    assert_eq!(
        outbox_message_id(&c, &item_a),
        Some(reply.id.to_string()),
        "the owner part links to the owner reply, not an attacker message"
    );
    let events = c.events_since(org.id, after_a, conversation_a.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], conversation_a.id, &reply.id.to_string());
    assert_conversation_event(&events[1], conversation_a.id, "open");
}

#[test]
fn attach_turn_refs_links_only_outbox_rows_of_the_same_conversation() {
    let c = Scenario::new("turn-refs-scope");
    let (org, agent) = c.org_and_agent("turn-refs-scope");
    let integration: IntegrationId = c
        .store()
        .create_integration(org.id, agent, "whatsapp".into(), "active".into())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    let conversation_a = c
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("peer-a".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the owner conversation");
    let conversation_b = c.conversation(&org, agent, "test");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation_a.id, Some(agent))
        .expect("starts the owner turn");
    c.advance();
    let (_queued, other_item) = c
        .store()
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation_b.id,
                turn_id: turn.id,
                seq: 2,
                kind: "file".to_owned(),
                content_json: "{}".to_owned(),
            },
        )
        .expect("queues a foreign-conversation outbox row");
    c.store()
        .outbox()
        .confirm_send_with_id(org.id, other_item.id, Some("EXT-OTHER"))
        .expect("confirms the foreign-conversation row");
    c.advance();
    let (reply, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation_a.id, turn.id, "answer"),
            text_output(conversation_a.id, turn.id, "answer"),
        )
        .expect("writes the owner reply");
    let db = rusqlite::Connection::open(c.folder.join("harness.db")).expect("opens the database");
    let refs: i64 = db
        .query_row(
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'EXT-OTHER'",
            [],
            |row| row.get(0),
        )
        .expect("counts foreign references");
    assert_eq!(refs, 0);
    let owner_refs: i64 = db
        .query_row(
            "SELECT count(*) FROM message_channel_refs WHERE message_id = ?1",
            [reply.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts owner references");
    assert_eq!(owner_refs, 0);
}

#[test]
fn whatsapp_agent_file_reply_publishes_one_message_and_conversation_event() {
    let c = Scenario::new("whatsapp-file-reply");
    let (org, agent) = c.org_and_agent("whatsapp-file-reply");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let after = c.last_seq(org.id);
    let message = c
        .store()
        .messages()
        .write_with_attachments(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: String::new(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
            &[attachment()],
        )
        .expect("writes the agent file reply");
    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");
    let files = c
        .store()
        .messages()
        .attachments(org.id, message.id)
        .expect("reads the attachment");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "note.txt");
}

#[test]
fn whatsapp_agent_file_reply_links_outbox_file_to_the_reply_message() {
    let c = Scenario::new("whatsapp-file-outbox");
    let (org, agent) = c.org_and_agent("whatsapp-file-outbox");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    let sha256 = "a".repeat(64);
    let blob_ref = format!("{}/{sha256}", org.id);
    let (enqueued, file_item) = c
        .store()
        .outbox()
        .enqueue(
            org.id,
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 17,
                kind: "file".to_owned(),
                content_json: serde_json::json!({
                    "blob_ref": blob_ref,
                    "file_id": "0190a1f6-a5cd-7000-8000-000000000000",
                    "name": "catalog.pdf",
                    "mime": "application/pdf",
                    "size_bytes": 2048,
                    "sha256": sha256,
                })
                .to_string(),
            },
        )
        .expect("queues the file output");
    assert!(enqueued);
    c.advance();
    let after = c.last_seq(org.id);
    let (message, item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "I am sending the catalog."),
            text_output(conversation.id, turn.id, "I am sending the catalog."),
        )
        .expect("writes the agent reply");
    assert_eq!(item.kind, "text");
    assert_eq!(
        c.store()
            .outbox()
            .count_turn(org.id, turn.id)
            .expect("counts the turn outputs"),
        2
    );

    let attachments = c
        .store()
        .messages()
        .attachments(org.id, message.id)
        .expect("reads the reply attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].name, "catalog.pdf");
    assert_eq!(attachments[0].mime, "application/pdf");
    assert_eq!(attachments[0].size_bytes, 2048);
    assert_eq!(attachments[0].sha256, sha256);
    assert_eq!(attachments[0].blob_path, blob_ref);
    let ids: Vec<String> =
        serde_json::from_str(&message.attachments_json).expect("reply attachments json");
    assert_eq!(ids, vec![attachments[0].id.to_string()]);
    let detail = c
        .store()
        .messages()
        .get(org.id, conversation.id, message.id)
        .expect("reads the reply detail");
    assert_eq!(detail.attachments_json, message.attachments_json);
    assert_eq!(
        outbox_message_id(&c, &file_item),
        Some(message.id.to_string())
    );

    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");

    let (repeated, _) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "I am sending the catalog."),
            text_output(conversation.id, turn.id, "I am sending the catalog."),
        )
        .expect("repeats the reply");
    assert_eq!(repeated.id, message.id);
    assert_eq!(repeated.attachments_json, message.attachments_json);
    assert_eq!(
        c.store()
            .messages()
            .attachments(org.id, message.id)
            .expect("rereads the reply attachments")
            .len(),
        1
    );
}

#[test]
fn reopened_whatsapp_conversation_agent_reply_publishes_one_of_each_event() {
    let c = Scenario::new("whatsapp-agent-reopen");
    let (org, agent) = c.org_and_agent("whatsapp-agent-reopen");
    let conversation = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let turn = c
        .store()
        .turns()
        .start(org.id, conversation.id, Some(agent))
        .expect("starts the turn");
    c.advance();
    c.close_by_admin(&org, &conversation);

    let after = c.last_seq(org.id);
    let (message, _item) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(conversation.id, turn.id, "back again"),
            text_output(conversation.id, turn.id, "back again"),
        )
        .expect("writes the agent reply");

    let events = c.events_since(org.id, after, conversation.id);
    assert_eq!(kinds(&events), ["message.created", "conversation.updated"]);
    assert_agent_message_event(&events[0], conversation.id, &message.id.to_string());
    assert_conversation_event(&events[1], conversation.id, "open");
}

#[test]
fn existing_writers_publish_one_message_event_per_message() {
    let c = Scenario::new("no-duplicates");
    let (org, agent) = c.org_and_agent("no-duplicates");

    let test_conversation = c.conversation(&org, agent, "test");
    c.advance();
    let test_after = c.last_seq(org.id);
    let (first, _) = c
        .store()
        .messages()
        .write_with_attachments_reopened(
            org.id,
            customer_message(test_conversation.id, "hello", None),
            &[],
        )
        .expect("writes the test customer message");
    let turn = c
        .store()
        .turns()
        .start(org.id, test_conversation.id, Some(agent))
        .expect("starts the test turn");
    let (reply, _) = c
        .store()
        .messages()
        .write_with_output(
            org.id,
            agent_reply(test_conversation.id, turn.id, "reply"),
            text_output(test_conversation.id, turn.id, "reply"),
        )
        .expect("writes the test reply");
    let test_events = c.events_since(org.id, test_after, test_conversation.id);
    assert_eq!(
        kinds(&test_events),
        [
            "message.created",
            "conversation.updated",
            "turn.started",
            "message.created",
            "conversation.updated",
        ]
    );
    assert_message_event(&test_events[0], test_conversation.id, &first.id.to_string());
    assert_agent_message_event(&test_events[3], test_conversation.id, &reply.id.to_string());

    let (site, _) = c
        .store()
        .site_chat()
        .create(org.id, agent, "site-peer".to_owned())
        .expect("creates the site conversation");
    c.advance();
    let site_after = c.last_seq(org.id);
    let SiteSubmission::Accepted(_, site_turn) = c
        .store()
        .site_chat()
        .submit(org.id, site, "site-key".to_owned(), "hello".to_owned())
        .expect("submits the site message")
    else {
        panic!("the site message is accepted");
    };
    let key = SiteTurnKey {
        org: org.id,
        conversation: site,
        turn: site_turn,
    };
    c.store()
        .site_chat()
        .claim(key)
        .expect("claims the site turn");
    c.store()
        .site_chat()
        .finish(
            key,
            SiteOutcome::Success(SiteReply {
                text: "the reply".to_owned(),
                input_tokens: 1,
                output_tokens: 2,
            }),
        )
        .expect("finishes the site turn");
    let site_events = c.events_since(org.id, site_after, site);
    assert_eq!(
        kinds(&site_events),
        [
            "message.created",
            "conversation.updated",
            "message.created",
            "conversation.updated",
        ]
    );

    let (adapter, _) = c
        .store()
        .adapter_chat()
        .create_or_resume(
            org.id,
            agent,
            "email".to_owned(),
            "adapter-ref".to_owned(),
            false,
        )
        .expect("creates the adapter conversation");
    c.advance();
    let adapter_after = c.last_seq(org.id);
    c.store()
        .adapter_chat()
        .write_message(
            org.id,
            adapter,
            NewAdapterMessage {
                text: "a direct message".to_owned(),
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Human,
                author_name: Some("ana".to_owned()),
                external_message_id: None,
                idempotency_key: "adapter-direct".to_owned(),
            },
        )
        .expect("writes the adapter message");
    c.store()
        .adapter_chat()
        .submit_turn(
            org.id,
            adapter,
            NewAdapterTurn {
                idempotency_key: "adapter-turn".to_owned(),
                text: "a turn".to_owned(),
                author_name: None,
                external_message_id: None,
            },
        )
        .expect("submits the adapter turn");
    let adapter_events = c.events_since(org.id, adapter_after, adapter);
    assert_eq!(
        kinds(&adapter_events),
        [
            "message.created",
            "conversation.updated",
            "message.created",
            "conversation.updated",
        ]
    );

    let whatsapp = c.conversation(&org, agent, "whatsapp");
    c.advance();
    let human_after = c.last_seq(org.id);
    c.store()
        .messages()
        .register_response_human_message(
            org.id,
            whatsapp.id,
            NewHumanMessage {
                client_message_id: "human-1",
                raw_text: "hello",
                sent_text: "hello",
                author_id: "user:ana",
                author_name: "Ana",
                attachment_ids: &[],
            },
            None,
        )
        .expect("writes the human message");
    let human_events = c.events_since(org.id, human_after, whatsapp.id);
    assert_eq!(
        kinds(&human_events),
        ["message.created", "conversation.updated"]
    );
}
