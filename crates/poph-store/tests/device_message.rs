use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{ConversationStatus, NewAgent, NewDeviceMessage, NewOrg, Origin, Received, Store};
use poph_types::{AgentId, IntegrationId, OrgId, TurnId};
use rusqlite::Connection;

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

fn fresh(ready: &OrgReady, external_id: &str, texto: &str) -> NewDeviceMessage {
    NewDeviceMessage {
        integration_id: ready.integration,
        agent_id: ready.agent,
        canal: "whatsapp".to_owned(),
        peer: "5511999990000".to_owned(),
        external_id: external_id.to_owned(),
        texto: texto.to_owned(),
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
    assert_eq!(received.mensagem.direction.as_text(), "out");
    assert_eq!(received.mensagem.origin, Origin::Device);
    assert!(received.mensagem.turn_id.is_none(), "without a turn");
    assert_eq!(received.mensagem.texto, "I already sent it, thanks");

    let row = single_line(
        store,
        "SELECT status, version FROM conversations WHERE id = ?1",
        &received.conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
    assert_eq!(row[1].as_deref(), Some("2"));

    let mensagem = single_line(store, SQL_MESSAGE, "MSG-AP-1");
    assert_eq!(mensagem[0].as_deref(), Some("out"));
    assert_eq!(mensagem[1].as_deref(), Some("assistant"));
    assert_eq!(mensagem[2].as_deref(), Some("device"));
    assert_eq!(mensagem[3], None, "without a turn");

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
    assert_eq!(second.mensagem.id, first.mensagem.id);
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
fn closed_conversation_opens_another() {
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

    assert_ne!(later.conversation, first.conversation, "new conversation");
    assert!(later.just_transferred);
    let row = single_line(
        store,
        "SELECT status FROM conversations WHERE id = ?1",
        &later.conversation.to_string(),
    );
    assert_eq!(row[0].as_deref(), Some("transferred"));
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

    let turno = TurnId::generate();
    let saida = store
        .messages()
        .write_with_output(
            ready.org,
            poph_store::NewMessage {
                conversation_id: received.conversation,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                origin: Origin::Agente,
                author_name: None,
                texto: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turno),
            },
            poph_store::NewOutboxItem {
                conversation_id: received.conversation,
                turn_id: turno,
                seq: 0,
                tipo: "text".to_owned(),
                content_json: "{\"texto\":\"hi\"}".to_owned(),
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
        .confirm_send_with_id(ready.org, saida.id, Some("EVO-XYZ"))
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
