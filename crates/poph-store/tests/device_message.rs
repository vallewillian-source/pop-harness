use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    ConversationStatus, InboundRouting, NewAgent, NewChannelInboxItem, NewConversation,
    NewDepartment, NewDeviceMessage, NewOrg, Origin, Received, Store,
};
use poph_types::{AgentId, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::json;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-device-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(store),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct OrgReady {
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
}

fn org_ready(store: &Store, slug: &str) -> OrgReady {
    let org = store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id;
    let agent = store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
        .id;
    let integration: IntegrationId = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    OrgReady {
        org,
        agent,
        integration,
    }
}

fn fresh(ready: &OrgReady, external_id: &str, text: &str) -> NewDeviceMessage {
    NewDeviceMessage {
        integration_id: ready.integration,
        agent_id: ready.agent,
        routing: poph_store::InboundRouting::Assistant,
        channel: "whatsapp".to_owned(),
        peer: "5511999990000".to_owned(),
        external_id: external_id.to_owned(),
        text: text.to_owned(),
    }
}

fn connection(store: &Store) -> Connection {
    Connection::open(store.harness_path()).expect("opens the database to check")
}

fn count_rows(store: &Store, sql: &str) -> i64 {
    connection(store)
        .query_row(sql, [], |row| row.get(0))
        .expect("counts")
}

fn single_line(store: &Store, sql: &str, parametro: &str) -> Vec<Option<String>> {
    connection(store)
        .query_row(sql, [parametro], |row| {
            let mut values = Vec::new();
            for i in 0..row.as_ref().column_count() {
                values.push(match row.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => None,
                    rusqlite::types::ValueRef::Integer(n) => Some(n.to_string()),
                    rusqlite::types::ValueRef::Real(n) => Some(n.to_string()),
                    rusqlite::types::ValueRef::Text(t) => {
                        Some(String::from_utf8_lossy(t).into_owned())
                    }
                    rusqlite::types::ValueRef::Blob(_) => Some("<blob>".to_owned()),
                });
            }
            Ok(values)
        })
        .expect("reads the row")
}

const SQL_MESSAGE: &str =
    "SELECT direction, role, origin, turn_id FROM messages WHERE external_id = ?1";

#[test]
fn writes_device_message_and_pauses_agent() {
    let scenario = Scenario::new("feliz");
    let store = scenario.store();
    let ready = org_ready(store, "device-happy");

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            fresh(&ready, "MSG-AP-1", "I already sent it, thanks"),
        )
        .expect("records the device message");

    assert_eq!(received.situation, Received::New);
    assert!(
        received.just_transferred,
        "the conversation was born here and paused"
    );
    assert_eq!(received.message.direction.as_text(), "out");
    assert_eq!(received.message.origin, Origin::Device);
    assert!(received.message.turn_id.is_none(), "without a turn");
    assert_eq!(received.message.text, "I already sent it, thanks");

    let row = single_line(
        store,
        "SELECT status, version FROM conversations WHERE id = ?1",
        &received.conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
    assert_eq!(row[1].as_deref(), Some("2"));

    let message = single_line(store, SQL_MESSAGE, "MSG-AP-1");
    assert_eq!(message[0].as_deref(), Some("out"));
    assert_eq!(message[1].as_deref(), Some("assistant"));
    assert_eq!(message[2].as_deref(), Some("device"));
    assert_eq!(message[3], None, "without a turn");

    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM inbox"), 0, "inbox");
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM outbox"),
        0,
        "outbox"
    );

    let audit = single_line(
        store,
        "SELECT actor_kind, action, entity FROM audit_log WHERE entity_id = ?1",
        &received.conversation.to_string(),
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_takeover"));
    assert_eq!(audit[2].as_deref(), Some("conversation"));

    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM cases"),
        1,
        "case of the new conversation"
    );
}

#[test]
fn redelivery_of_same_external_id_does_not_duplicate() {
    let scenario = Scenario::new("reentrega");
    let store = scenario.store();
    let ready = org_ready(store, "device-redelivery");

    let first = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-2", "oi"))
        .expect("first delivery");
    let second = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-2", "oi"))
        .expect("reentrega");

    assert_eq!(second.situation, Received::Duplicate);
    assert_eq!(second.message.id, first.message.id);
    assert_eq!(second.conversation, first.conversation);
    assert!(
        !second.just_transferred,
        "the second one does not transfer again"
    );
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        1
    );
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM conversations"), 1);

    let version = single_line(
        store,
        "SELECT version FROM conversations WHERE id = ?1",
        &first.conversation.to_string(),
    );
    assert_eq!(version[0].as_deref(), Some("2"));
}

#[test]
fn already_transferred_conversation_does_not_raise_version() {
    let scenario = Scenario::new("already-transferred");
    let store = scenario.store();
    let ready = org_ready(store, "device-already-transferred");

    let first = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-3", "first"))
        .expect("first");
    let second = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-4", "second"))
        .expect("second");

    assert_eq!(second.situation, Received::New);
    assert!(!second.just_transferred);
    assert_eq!(second.conversation, first.conversation, "same conversation");
    let row = single_line(
        store,
        "SELECT status, version FROM conversations WHERE id = ?1",
        &first.conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
    assert_eq!(
        row[1].as_deref(),
        Some("2"),
        "the version does not go up again"
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        2,
        "each device message leaves its audit"
    );
}

#[test]
fn closed_conversation_reopens_as_transferred_without_assignee() {
    let scenario = Scenario::new("closed");
    let store = scenario.store();
    let ready = org_ready(store, "device-closed");

    let first = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-5", "before closing"))
        .expect("first");
    let current = store
        .conversations()
        .get(ready.org, first.conversation)
        .expect("reads the conversation");
    store
        .conversations()
        .change_status(
            ready.org,
            first.conversation,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");

    let later = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-6", "after closing"))
        .expect("message after the closing");

    assert_eq!(later.situation, Received::New);
    assert!(!later.echo);
    assert_eq!(
        later.conversation, first.conversation,
        "the closed conversation is reused"
    );
    assert!(later.just_transferred);
    let row = single_line(
        store,
        "SELECT status, assignee_id FROM conversations WHERE id = ?1",
        &later.conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
    assert_eq!(row[1], None, "without an assignee");
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM conversations"),
        1,
        "no new conversation"
    );
    let case_row = single_line(
        store,
        "SELECT status, closed_at FROM cases WHERE conversation_id = ?1",
        &later.conversation.to_string(),
    );
    assert_eq!(case_row[0].as_deref(), Some("open"), "the case reopened");
    assert_eq!(case_row[1], None, "the case is no longer closed");
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'reopen'"
        ),
        1,
        "one reopening audit"
    );
    let reopen_audit = single_line(
        store,
        "SELECT actor_kind, actor_id FROM audit_log WHERE action = 'reopen' AND entity_id = ?1",
        &later.conversation.to_string(),
    );
    assert_eq!(reopen_audit[0].as_deref(), Some("system"));
    assert_eq!(reopen_audit[1].as_deref(), Some("device"));
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        2,
        "the device takeover audit still exists"
    );
}

#[test]
fn device_message_on_closed_with_sending_outbox_is_echo_and_records_nothing() {
    let scenario = Scenario::new("closed-echo");
    let store = scenario.store();
    let ready = org_ready(store, "device-closed-echo");

    let first = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                agent_id: ready.agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-AP-9".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation = first.message.conversation_id;
    let turn = store
        .turns()
        .start(ready.org, conversation, Some(ready.agent))
        .expect("starts the turn")
        .id;
    let output = store
        .messages()
        .write_with_output(
            ready.org,
            poph_store::NewMessage {
                conversation_id: conversation,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
            poph_store::NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"hi\"}".to_owned(),
            },
        )
        .expect("records the outbox")
        .1;
    store
        .outbox()
        .start_send(ready.org, output.id)
        .expect("marks the sending as in progress");
    let current = store
        .conversations()
        .get(ready.org, conversation)
        .expect("reads the conversation");
    store
        .conversations()
        .change_status(
            ready.org,
            conversation,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");

    let messages_before = count_rows(store, "SELECT COUNT(*) FROM messages");
    let conversations_before = count_rows(store, "SELECT COUNT(*) FROM conversations");
    let audits_before = count_rows(store, "SELECT COUNT(*) FROM audit_log");

    let received = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-10", "typed on the phone"))
        .expect("the device echo is answered");

    assert_eq!(received.situation, Received::Duplicate);
    assert!(received.echo, "treated as an echo");
    assert!(!received.just_transferred);
    assert_eq!(received.conversation, conversation);
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM messages"),
        messages_before,
        "nothing recorded"
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM messages WHERE external_id = 'MSG-AP-10'"
        ),
        0,
        "the echo message is not stored"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM conversations"),
        conversations_before,
        "no new conversation"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM audit_log"),
        audits_before,
        "no audit row"
    );
    let row = single_line(
        store,
        "SELECT status FROM conversations WHERE id = ?1",
        &conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("closed"), "still closed");
}

#[test]
fn device_message_on_no_assistant_channel_keeps_transferred() {
    let scenario = Scenario::new("no-assistant");
    let store = scenario.store();
    let ready = org_ready(store, "device-no-assistant");
    let department = store
        .departments()
        .create(
            ready.org,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    let channel = store
        .create_org_integration(
            ready.org,
            None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "department_id": department.id.to_string() }),
            None,
        )
        .expect("creates the channel without an assistant");
    let integration: IntegrationId = channel.id.parse().expect("integration id");

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: integration,
                agent_id: channel.agent_id,
                routing: InboundRouting::NoAssistant {
                    department: Some(department.id),
                },
                channel: "whatsapp".to_owned(),
                peer: "5511999990000".to_owned(),
                external_id: "MSG-AP-NO-1".to_owned(),
                text: "typed on the phone".to_owned(),
            },
        )
        .expect("records the device message");

    assert_eq!(received.situation, Received::New);
    assert_eq!(received.message.direction.as_text(), "out");
    assert_eq!(received.message.origin, Origin::Device);
    let conversation = store
        .conversations()
        .get(ready.org, received.conversation)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, channel.agent_id);
    assert_eq!(conversation.target_department, Some(department.id));
    let assignment = store
        .conversations()
        .assignments(ready.org, &[received.conversation])
        .expect("reads the assignment")
        .remove(&received.conversation)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM outbox"), 0);
    let case = store
        .cases()
        .by_conversation(ready.org, received.conversation)
        .expect("reads the case")
        .expect("the case is opened");
    assert_eq!(case.agent_id, channel.agent_id);
}

#[test]
fn failure_in_audit_leaves_nothing_stored() {
    let scenario = Scenario::new("failure");
    let store = scenario.store();
    let ready = org_ready(store, "device-failure");

    connection(store)
        .execute_batch(
            "CREATE TRIGGER refuses_device_takeover BEFORE INSERT ON audit_log
             WHEN NEW.action = 'device_takeover'
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )
        .expect("creates the trigger");

    let error = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-7", "will fail"))
        .expect_err("the write must fail");
    assert!(!format!("{error}").is_empty());

    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM messages"),
        0,
        "message"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM conversations"),
        0,
        "conversation"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM audit_log"),
        0,
        "audit"
    );
}

#[test]
fn sent_with_external_id_recognizes_only_id_of_confirmed_send() {
    let scenario = Scenario::new("eco");
    let store = scenario.store();
    let ready = org_ready(store, "device-echo");
    let other = org_ready(store, "device-echo-other");

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            fresh(&ready, "MSG-AP-8", "opens the conversation"),
        )
        .expect("device message");

    let turn = store
        .turns()
        .start(ready.org, received.conversation, Some(ready.agent))
        .expect("starts the turn")
        .id;
    let output = store
        .messages()
        .write_with_output(
            ready.org,
            poph_store::NewMessage {
                conversation_id: received.conversation,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
            poph_store::NewOutboxItem {
                conversation_id: received.conversation,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"hi\"}".to_owned(),
            },
        )
        .expect("records the outbox")
        .1;

    assert!(
        !store
            .outbox()
            .sent_with_external_id(ready.org, "EVO-XYZ")
            .expect("queries the echo"),
        "before the confirmation the id does not exist"
    );

    store
        .outbox()
        .confirm_send_with_id(ready.org, output.id, Some("EVO-XYZ"))
        .expect("confirms the sending with id");

    assert!(
        store
            .outbox()
            .sent_with_external_id(ready.org, "EVO-XYZ")
            .expect("queries the echo"),
        "the id returned by Evolution is the echo"
    );
    assert!(
        !store
            .outbox()
            .sent_with_external_id(other.org, "EVO-XYZ")
            .expect("queries the echo of the other org"),
        "the echo does not cross orgs"
    );
    assert!(
        !store
            .outbox()
            .sent_with_external_id(ready.org, "EVO-OTHER")
            .expect("queries another id"),
        "an unknown id is not an echo"
    );
}

fn seed_closed_with_outbox(
    store: &Store,
    ready: &OrgReady,
    agent: AgentId,
    start_send: bool,
) -> poph_types::ConversationId {
    let conversation = store
        .conversations()
        .create(
            ready.org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(ready.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990000".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    let turn = store
        .turns()
        .start(ready.org, conversation.id, Some(agent))
        .expect("starts the turn")
        .id;
    let output = store
        .messages()
        .write_with_output(
            ready.org,
            poph_store::NewMessage {
                conversation_id: conversation.id,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
            },
            poph_store::NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"hi\"}".to_owned(),
            },
        )
        .expect("records the outbox")
        .1;
    if start_send {
        store
            .outbox()
            .start_send(ready.org, output.id)
            .expect("marks the sending as in progress");
    }
    let current = store
        .conversations()
        .get(ready.org, conversation.id)
        .expect("reads the conversation");
    store
        .conversations()
        .change_status(
            ready.org,
            conversation.id,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");
    conversation.id
}

#[test]
fn device_message_on_closed_with_pending_outbox_is_echo_and_records_nothing() {
    let scenario = Scenario::new("closed-echo-pending");
    let store = scenario.store();
    let ready = org_ready(store, "device-closed-echo-pending");
    let conversation = seed_closed_with_outbox(store, &ready, ready.agent, false);

    let messages_before = count_rows(store, "SELECT COUNT(*) FROM messages");
    let audits_before = count_rows(store, "SELECT COUNT(*) FROM audit_log");

    let received = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-11", "typed on the phone"))
        .expect("the device echo is answered");

    assert_eq!(received.situation, Received::Duplicate);
    assert!(received.echo, "a pending sending also counts as an echo");
    assert_eq!(received.conversation, conversation);
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM messages"),
        messages_before,
        "nothing recorded"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM audit_log"),
        audits_before,
        "no audit row"
    );
    let row = single_line(
        store,
        "SELECT status FROM conversations WHERE id = ?1",
        &conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("closed"), "still closed");
}

#[test]
fn device_echo_guard_applies_before_the_agent_check() {
    let scenario = Scenario::new("closed-echo-agent");
    let store = scenario.store();
    let ready = org_ready(store, "device-closed-echo-agent");
    let other_agent = store
        .agents()
        .create(
            ready.org,
            NewAgent {
                name: "Other".to_owned(),
                slug: "other".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the other agent")
        .id;
    let conversation = seed_closed_with_outbox(store, &ready, other_agent, true);

    let messages_before = count_rows(store, "SELECT COUNT(*) FROM messages");
    let audits_before = count_rows(store, "SELECT COUNT(*) FROM audit_log");

    let received = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "MSG-AP-12", "typed on the phone"))
        .expect("the device echo is answered");

    assert_eq!(received.situation, Received::Duplicate);
    assert!(received.echo, "the echo guard runs before the agent check");
    assert_eq!(received.conversation, conversation);
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM conversations"),
        1,
        "no new conversation"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM messages"),
        messages_before,
        "nothing recorded"
    );
    assert_eq!(
        count_rows(store, "SELECT COUNT(*) FROM audit_log"),
        audits_before,
        "no audit row"
    );
    let row = single_line(
        store,
        "SELECT status FROM conversations WHERE id = ?1",
        &conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("closed"), "still closed");
}
