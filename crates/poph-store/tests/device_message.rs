use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    ConversationStatus, DeviceMedia, FilterConversations, IntegrationOwner, NewAgent,
    NewChannelInboxItem, NewConversation, NewDepartment, NewDeviceMessage, NewOrg, Origin,
    Received, Store,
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
        channel: "whatsapp".to_owned(),
        peer: "5511999990000".to_owned(),
        external_id: external_id.to_owned(),
        text: text.to_owned(),
        takeover: true,
        media: None,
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
            IntegrationOwner::None,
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
                channel: "whatsapp".to_owned(),
                peer: "5511999990000".to_owned(),
                external_id: "MSG-AP-NO-1".to_owned(),
                text: "typed on the phone".to_owned(),
                takeover: true,
                media: None,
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
    let second_integration: IntegrationId = store
        .create_integration(
            ready.org,
            ready.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
        )
        .expect("creates a second line in the same org")
        .id
        .parse()
        .expect("integration id");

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
            .sent_with_external_id(ready.org, ready.integration, "EVO-XYZ")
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
            .sent_with_external_id(ready.org, ready.integration, "EVO-XYZ")
            .expect("queries the echo"),
        "the id returned by Evolution is the echo"
    );
    assert!(
        !store
            .outbox()
            .sent_with_external_id(ready.org, second_integration, "EVO-XYZ")
            .expect("queries the echo on another line of the same org"),
        "a confirmed id on one line does not match another line of the same org"
    );
    assert!(
        !store
            .outbox()
            .sent_with_external_id(other.org, other.integration, "EVO-XYZ")
            .expect("queries the echo of the other org"),
        "the echo does not cross orgs"
    );
    assert!(
        !store
            .outbox()
            .sent_with_external_id(ready.org, ready.integration, "EVO-OTHER")
            .expect("queries another id"),
        "an unknown id is not an echo"
    );

    let echo = store
        .inbox()
        .receive_from_device(ready.org, fresh(&ready, "EVO-XYZ", "hi"))
        .expect("answers the confirmed echo");
    assert_eq!(echo.situation, Received::Duplicate);
    assert!(echo.echo, "the confirmed id is an echo inside the writer");
    assert!(!echo.deferred);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM messages WHERE external_id = 'EVO-XYZ'"
        ),
        0,
        "the confirmed echo is not recorded"
    );

    let other_line = store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: second_integration,
                channel: "whatsapp".to_owned(),
                peer: "5511999990000".to_owned(),
                external_id: "EVO-XYZ".to_owned(),
                text: "hi".to_owned(),
                takeover: false,
                media: None,
            },
        )
        .expect("records on the other line");
    assert_eq!(other_line.situation, Received::New);
    assert!(!other_line.echo);
    assert_eq!(other_line.message.external_id.as_deref(), Some("EVO-XYZ"));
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

fn record_only(ready: &OrgReady, external_id: &str, text: &str) -> NewDeviceMessage {
    NewDeviceMessage {
        integration_id: ready.integration,
        channel: "whatsapp".to_owned(),
        peer: "5511999990000".to_owned(),
        external_id: external_id.to_owned(),
        text: text.to_owned(),
        takeover: false,
        media: None,
    }
}

fn insert_outbox(store: &Store, ready: &OrgReady, conversation: &str, payload: &str, state: &str) {
    connection(store)
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at)
             VALUES (?1, ?2, ?3, 'turn-open-echo', 0, 'text', ?4, ?5, 0, 1795177000000)",
            rusqlite::params![
                poph_types::OutboxId::generate().to_string(),
                ready.org.to_string(),
                conversation,
                payload,
                state,
            ],
        )
        .expect("inserts the outbox row");
}

#[test]
fn record_only_records_device_message_and_keeps_open_conversation() {
    let scenario = Scenario::new("record-only-open");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-open");

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-RO-1", "typed on the phone"),
        )
        .expect("records the device message");

    assert_eq!(received.situation, Received::New);
    assert!(!received.echo);
    assert!(!received.just_transferred);
    assert_eq!(received.message.direction.as_text(), "out");
    assert_eq!(received.message.role.as_text(), "assistant");
    assert_eq!(received.message.origin, Origin::Device);
    assert_eq!(received.message.author_name, None);
    assert!(received.message.turn_id.is_none());
    assert_eq!(received.message.text, "typed on the phone");

    let conversation = store
        .conversations()
        .get(ready.org, received.conversation)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Open);
    assert_eq!(conversation.version, 1);
    assert_eq!(conversation.agent_id, ready.agent);
    assert_eq!(conversation.integration_id, Some(ready.integration));
    assert_eq!(
        conversation.last_message_at,
        Some(received.message.created_at)
    );
    assert_eq!(conversation.updated_at, received.message.created_at);

    let audit = single_line(
        store,
        "SELECT actor_kind, action, entity, detail_json FROM audit_log WHERE entity_id = ?1",
        &received.conversation.to_string(),
    );
    assert_eq!(audit[0].as_deref(), Some("system"));
    assert_eq!(audit[1].as_deref(), Some("device_message"));
    assert_eq!(audit[2].as_deref(), Some("conversation"));
    let detail: serde_json::Value =
        serde_json::from_str(audit[3].as_deref().expect("detail")).expect("detail json");
    assert_eq!(
        detail["message_id"].as_str(),
        Some(received.message.id.to_string().as_str())
    );

    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM cases"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        0
    );
    let events = store
        .org_events()
        .list_since(ready.org, None, 50)
        .expect("lists org events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "message.created")
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == "conversation.updated")
            .count(),
        1
    );
    let counts = store
        .conversations()
        .counts(ready.org, &FilterConversations::default(), "user:viewer")
        .expect("counts");
    assert_eq!(counts.unread, 0, "a device message is never unread");

    let repeated = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-RO-1", "typed on the phone"),
        )
        .expect("answers the repeated device message");
    assert_eq!(repeated.situation, Received::Duplicate);
    assert!(!repeated.echo);
    assert_eq!(repeated.message.id, received.message.id);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
}

#[test]
fn record_only_reuses_open_conversation_and_keeps_it_open() {
    let scenario = Scenario::new("record-only-reuse");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-reuse");
    let inbound = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-IN-RO-1".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation_id = inbound.message.conversation_id;

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-RO-2", "answered on the phone"),
        )
        .expect("records the device message");
    assert_eq!(received.situation, Received::New);
    assert_eq!(received.conversation, conversation_id);
    assert!(!received.just_transferred);
    let conversation = store
        .conversations()
        .get(ready.org, conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Open);
    assert_eq!(conversation.version, 1);
    assert_eq!(
        conversation.last_message_at,
        Some(received.message.created_at)
    );
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
}

#[test]
fn record_only_reopens_closed_conversation_as_transferred() {
    let scenario = Scenario::new("record-only-closed");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-closed");
    let inbound = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-IN-RO-2".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation_id = inbound.message.conversation_id;
    let current = store
        .conversations()
        .get(ready.org, conversation_id)
        .expect("reads the conversation");
    store
        .conversations()
        .change_status(
            ready.org,
            conversation_id,
            current.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");

    let later = store
        .inbox()
        .receive_from_device(ready.org, record_only(&ready, "MSG-RO-3", "after closing"))
        .expect("records the device message");
    assert_eq!(later.situation, Received::New);
    assert_eq!(later.conversation, conversation_id);
    let row = single_line(
        store,
        "SELECT status, assignee_id FROM conversations WHERE id = ?1",
        &conversation_id.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
    assert_eq!(row[1], None);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM conversations"), 1);
    let case_row = single_line(
        store,
        "SELECT status, closed_at FROM cases WHERE conversation_id = ?1",
        &conversation_id.to_string(),
    );
    assert_eq!(case_row[0].as_deref(), Some("open"));
    assert_eq!(case_row[1], None);
    let reopen = single_line(
        store,
        "SELECT actor_kind, actor_id FROM audit_log WHERE action = 'reopen' AND entity_id = ?1",
        &conversation_id.to_string(),
    );
    assert_eq!(reopen[0].as_deref(), Some("system"));
    assert_eq!(reopen[1].as_deref(), Some("device"));
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        0
    );
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM turns"), 0);
}

#[test]
fn record_only_on_personal_channel_assigns_the_owner() {
    let scenario = Scenario::new("record-only-member");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-member");
    let channel = store
        .create_org_integration(
            ready.org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the personal channel");
    let integration: IntegrationId = channel.id.parse().expect("integration id");

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                peer: "5511999990005".to_owned(),
                external_id: "MSG-RO-MEMBER-1".to_owned(),
                text: "typed on the personal phone".to_owned(),
                takeover: false,
                media: None,
            },
        )
        .expect("records the device message");
    assert_eq!(received.situation, Received::New);
    let conversation = store
        .conversations()
        .get(ready.org, received.conversation)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, channel.agent_id);
    assert_eq!(conversation.target_department, None);
    let assignment = store
        .conversations()
        .assignments(ready.org, &[received.conversation])
        .expect("reads the assignment")
        .remove(&received.conversation)
        .expect("the conversation has an assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
    assert!(assignment.assigned_at.is_some());
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
}

#[test]
fn record_only_on_no_assistant_channel_keeps_department_and_anchor() {
    let scenario = Scenario::new("record-only-no-assistant");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-no-assistant");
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
            IntegrationOwner::None,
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
                channel: "whatsapp".to_owned(),
                peer: "5511999990006".to_owned(),
                external_id: "MSG-RO-NO-ASSIST-1".to_owned(),
                text: "typed on the phone".to_owned(),
                takeover: false,
                media: None,
            },
        )
        .expect("records the device message");
    assert_eq!(received.situation, Received::New);
    let conversation = store
        .conversations()
        .get(ready.org, received.conversation)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, channel.agent_id);
    assert_eq!(conversation.target_department, Some(department.id));
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM turns"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM inbox"), 0);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_takeover'"
        ),
        0
    );
}

#[test]
fn echo_guard_matches_rendered_pending_and_sending_text_on_open_conversation() {
    let scenario = Scenario::new("record-only-text-echo");
    let store = scenario.store();
    let ready = org_ready(store, "record-only-text-echo");
    let inbound = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-IN-ECHO-1".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation_id = inbound.message.conversation_id;
    let conversation = conversation_id.to_string();
    let payload = json!({ "text": "**promo**" }).to_string();
    insert_outbox(store, &ready, &conversation, &payload, "pending");

    let pending_echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-ECHO-PENDING", "*promo*"),
        )
        .expect("answers the pending echo");
    assert_eq!(pending_echo.situation, Received::Duplicate);
    assert!(pending_echo.echo);
    assert_eq!(pending_echo.conversation, conversation_id);
    assert!(!pending_echo.just_transferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);

    connection(store)
        .execute("UPDATE outbox SET state = 'sending'", [])
        .expect("marks the outbox row as sending");
    let sending_echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-ECHO-SENDING", "  *promo*  "),
        )
        .expect("answers the sending echo");
    assert_eq!(sending_echo.situation, Received::Duplicate);
    assert!(sending_echo.echo);
    assert_eq!(sending_echo.conversation, conversation_id);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        0
    );
    let row = single_line(
        store,
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(row[0].as_deref(), Some("open"));
    assert_eq!(row[1].as_deref(), Some("1"));

    let recorded = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "MSG-NOT-ECHO-1", "*another text*"),
        )
        .expect("records a different device message");
    assert_eq!(recorded.situation, Received::New);
    assert!(!recorded.echo);
    assert_eq!(recorded.conversation, conversation_id);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 2);
    let row = single_line(
        store,
        "SELECT status, version FROM conversations WHERE id = ?1",
        &conversation,
    );
    assert_eq!(row[0].as_deref(), Some("open"));
    assert_eq!(row[1].as_deref(), Some("1"));
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
}

fn open_conversation(store: &Store, ready: &OrgReady, external_id: &str) -> String {
    let inbound = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: external_id.to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    inbound.message.conversation_id.to_string()
}

fn insert_file_outbox(
    store: &Store,
    ready: &OrgReady,
    conversation: &str,
    payload: &serde_json::Value,
    state: &str,
) -> String {
    let id = poph_types::OutboxId::generate().to_string();
    connection(store)
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, 'file', ?5, ?6, 0, 1795177000000)",
            rusqlite::params![
                &id,
                ready.org.to_string(),
                conversation,
                format!("turn-{id}"),
                payload.to_string(),
                state,
            ],
        )
        .expect("inserts the file outbox row");
    id
}

fn device_media_message(
    ready: &OrgReady,
    external_id: &str,
    text: &str,
    media: DeviceMedia,
) -> NewDeviceMessage {
    NewDeviceMessage {
        integration_id: ready.integration,
        channel: "whatsapp".to_owned(),
        peer: "5511999990000".to_owned(),
        external_id: external_id.to_owned(),
        text: text.to_owned(),
        takeover: false,
        media: Some(media),
    }
}

#[test]
fn outgoing_captioned_media_pending_is_echo_before_confirmation() {
    let scenario = Scenario::new("media-caption-echo");
    let store = scenario.store();
    let ready = org_ready(store, "media-caption-echo");
    let conversation = open_conversation(store, &ready, "MSG-MEDIA-IN-1");
    let payload = json!({
        "blob_ref": "org/photo.png",
        "name": "photo.png",
        "mime": "image/png",
        "size_bytes": 1234,
        "caption": "**hello**"
    });
    insert_file_outbox(store, &ready, &conversation, &payload, "sending");

    let echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(
                &ready,
                "MSG-MEDIA-ECHO-1",
                "*hello*",
                DeviceMedia {
                    mime: "image/jpeg".to_owned(),
                    caption: Some("*hello*".to_owned()),
                    name: None,
                    declared_size: Some(999),
                },
            ),
        )
        .expect("answers the outgoing media echo");
    assert_eq!(echo.situation, Received::Duplicate);
    assert!(echo.echo, "the captioned outgoing media is an echo");
    assert!(!echo.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        0
    );

    let genuine = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(
                &ready,
                "MSG-MEDIA-PHONE-1",
                "another caption",
                DeviceMedia {
                    mime: "image/jpeg".to_owned(),
                    caption: Some("another caption".to_owned()),
                    name: None,
                    declared_size: Some(111),
                },
            ),
        )
        .expect("records genuine phone media");
    assert_eq!(genuine.situation, Received::New);
    assert!(!genuine.echo);
    assert!(!genuine.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 2);
}

#[test]
fn outgoing_captioned_document_pending_is_echo_before_confirmation() {
    let scenario = Scenario::new("media-document-echo");
    let store = scenario.store();
    let ready = org_ready(store, "media-document-echo");
    let conversation = open_conversation(store, &ready, "MSG-MEDIA-IN-2");
    let payload = json!({
        "blob_ref": "org/report.pdf",
        "name": "report.pdf",
        "mime": "application/pdf",
        "size_bytes": 4567,
        "caption": "the report"
    });
    insert_file_outbox(store, &ready, &conversation, &payload, "pending");

    let echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(
                &ready,
                "MSG-MEDIA-ECHO-2",
                "the report",
                DeviceMedia {
                    mime: "application/pdf".to_owned(),
                    caption: Some("the report".to_owned()),
                    name: Some("report.pdf".to_owned()),
                    declared_size: Some(4567),
                },
            ),
        )
        .expect("answers the outgoing document echo");
    assert!(echo.echo);
    assert!(!echo.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
}

#[test]
fn outgoing_captionless_media_defers_then_echoes_after_confirmation() {
    let scenario = Scenario::new("media-captionless-echo");
    let store = scenario.store();
    let ready = org_ready(store, "media-captionless-echo");
    let conversation = open_conversation(store, &ready, "MSG-MEDIA-IN-3");
    let payload = json!({
        "blob_ref": "org/photo.png",
        "name": "photo.png",
        "mime": "image/png",
        "size_bytes": 1234
    });
    let outbox_id = insert_file_outbox(store, &ready, &conversation, &payload, "sending");
    let placeholder = poph_types::UnsupportedContent::File
        .history_text()
        .to_owned();
    let media = DeviceMedia {
        mime: "image/jpeg".to_owned(),
        caption: None,
        name: Some("image-MSG-MEDIA-ECHO-3.jpg".to_owned()),
        declared_size: Some(888),
    };

    let deferred = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(&ready, "MSG-MEDIA-ECHO-3", &placeholder, media.clone()),
        )
        .expect("defers the ambiguous media");
    assert!(deferred.deferred);
    assert!(!deferred.echo);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);

    connection(store)
        .execute(
            "UPDATE outbox SET state = 'sent', external_message_id = 'MSG-MEDIA-ECHO-3' WHERE id = ?1",
            [&outbox_id],
        )
        .expect("simulates the receipt confirmation");
    let echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(&ready, "MSG-MEDIA-ECHO-3", &placeholder, media),
        )
        .expect("answers the confirmed media echo");
    assert!(echo.echo);
    assert!(!echo.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        0
    );
}

#[test]
fn outgoing_captionless_media_defers_then_records_genuine_phone_media() {
    let scenario = Scenario::new("media-captionless-genuine");
    let store = scenario.store();
    let ready = org_ready(store, "media-captionless-genuine");
    let conversation = open_conversation(store, &ready, "MSG-MEDIA-IN-4");
    let payload = json!({
        "blob_ref": "org/photo.png",
        "name": "photo.png",
        "mime": "image/png",
        "size_bytes": 1234
    });
    let outbox_id = insert_file_outbox(store, &ready, &conversation, &payload, "sending");
    let placeholder = poph_types::UnsupportedContent::File
        .history_text()
        .to_owned();
    let media = DeviceMedia {
        mime: "image/jpeg".to_owned(),
        caption: None,
        name: Some("image-MSG-MEDIA-PHONE-2.jpg".to_owned()),
        declared_size: Some(321),
    };

    let deferred = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(&ready, "MSG-MEDIA-PHONE-2", &placeholder, media.clone()),
        )
        .expect("defers the ambiguous media");
    assert!(deferred.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 1);

    connection(store)
        .execute(
            "UPDATE outbox SET state = 'sent', external_message_id = 'EVO-OWN-MEDIA-2' WHERE id = ?1",
            [&outbox_id],
        )
        .expect("simulates the receipt confirmation");
    let genuine = store
        .inbox()
        .receive_from_device(
            ready.org,
            device_media_message(&ready, "MSG-MEDIA-PHONE-2", &placeholder, media),
        )
        .expect("records the genuine phone media");
    assert_eq!(genuine.situation, Received::New);
    assert!(!genuine.echo);
    assert!(!genuine.deferred);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 2);
    let row = single_line(
        store,
        "SELECT origin, direction, text FROM messages WHERE external_id = ?1",
        "MSG-MEDIA-PHONE-2",
    );
    assert_eq!(row[0].as_deref(), Some("device"));
    assert_eq!(row[1].as_deref(), Some("out"));
    assert_eq!(row[2].as_deref(), Some(placeholder.as_str()));
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        1
    );
}

#[test]
fn confirmed_outbox_id_echoes_inside_the_writer_without_external_message_id() {
    let scenario = Scenario::new("confirmed-inside-writer");
    let store = scenario.store();
    let ready = org_ready(store, "confirmed-inside-writer");
    let existing = store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-CONFIRM-IN-1".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation = existing.message.conversation_id;
    let turn = store
        .turns()
        .start(ready.org, conversation, Some(ready.agent))
        .expect("starts the turn")
        .id;
    let (_, output) = store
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
                content_json: "{\"text\":\"**agent reply**\"}".to_owned(),
            },
        )
        .expect("records the reply and outbox");
    store
        .outbox()
        .start_send(ready.org, output.id)
        .expect("starts sending");
    store
        .outbox()
        .confirm_send_with_id(ready.org, output.id, Some("EVO-CONFIRMED-1"))
        .expect("confirms the sending");
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM messages WHERE external_id = 'EVO-CONFIRMED-1'"
        ),
        0,
        "confirmation does not write the message external id"
    );

    let echo = store
        .inbox()
        .receive_from_device(
            ready.org,
            record_only(&ready, "EVO-CONFIRMED-1", "*agent reply*"),
        )
        .expect("answers the confirmed echo");
    assert_eq!(echo.situation, Received::Duplicate);
    assert!(
        echo.echo,
        "the confirmed outbox id is checked inside the writer"
    );
    assert!(!echo.deferred);
    assert_eq!(echo.conversation, conversation);
    assert_eq!(count_rows(store, "SELECT COUNT(*) FROM messages"), 2);
    assert_eq!(
        count_rows(
            store,
            "SELECT COUNT(*) FROM audit_log WHERE action = 'device_message'"
        ),
        0
    );
}
