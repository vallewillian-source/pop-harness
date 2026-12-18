use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::backup::ImportTarget;
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Conversation, Direction, NewAgent, NewConversation, NewMessage, NewOrg, NewOutboxItem, Org,
    Origin, Page, Role, Store,
};
use poph_types::{ConversationId, MessageId};
use serde_json::Value;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-origin-{label}-{}-{n}", std::process::id()));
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

fn org_and_conversation(store: &Store, slug: &str) -> (Org, Conversation) {
    let org = store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org");
    let agent = store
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
    let conversation = store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: Some("client-1".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    (org, conversation)
}

fn output_from_agent(conversation: ConversationId, text: &str) -> NewMessage {
    NewMessage {
        conversation_id: conversation,
        direction: Direction::Outbound,
        role: Role::Assistant,
        origin: Origin::Agent,
        author_name: None,
        text: text.to_owned(),
        attachments_json: "[]".to_owned(),
        external_id: None,
        turn_id: None,
    }
}

fn raw_row(store: &Store, id: MessageId) -> (String, Option<String>) {
    let conn = rusqlite::Connection::open(store.harness_path()).expect("opens the database");
    conn.query_row(
        "SELECT origin, author_name FROM messages WHERE id = ?1",
        [id.to_string()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .expect("reads the row")
}

#[test]
fn turn_message_remains_agent_without_author() {
    let scenario = Scenario::new("turn");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "turn");

    let stored = store
        .messages()
        .write(org.id, output_from_agent(conversation.id, "hello"))
        .expect("records");
    assert_eq!(stored.origin, Origin::Agent);
    assert_eq!(stored.author_name, None);
    assert_eq!(
        raw_row(store, stored.id),
        ("agent".to_owned(), None),
        "the database stores `agent` and a null author"
    );

    let turn = store
        .turns()
        .start(org.id, conversation.id, None)
        .expect("starts the turn")
        .id;
    let (with_output, _item) = store
        .messages()
        .write_with_output(
            org.id,
            NewMessage {
                turn_id: Some(turn),
                ..output_from_agent(conversation.id, "turn reply")
            },
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{}".to_owned(),
            },
        )
        .expect("records with outbox");
    assert_eq!(with_output.origin, Origin::Agent);
    assert_eq!(with_output.author_name, None);
    assert_eq!(raw_row(store, with_output.id), ("agent".to_owned(), None));

    let read_rows = store
        .messages()
        .list(org.id, conversation.id, Page::default())
        .expect("list");
    assert_eq!(read_rows.len(), 2);
    assert!(
        read_rows
            .iter()
            .all(|m| m.origin == Origin::Agent && m.author_name.is_none())
    );
}

#[test]
fn human_response_goes_and_returns_in_backup_with_author() {
    let origin = Scenario::new("backup-origin");
    let (org, conversation) = org_and_conversation(origin.store(), "human");
    let human = origin
        .store()
        .messages()
        .write(
            org.id,
            NewMessage {
                origin: Origin::Human,
                author_name: Some("Ana Attendant".to_owned()),
                ..output_from_agent(conversation.id, "*[Ana Attendant]*: can I help")
            },
        )
        .expect("records the human response");
    assert_eq!(
        raw_row(origin.store(), human.id),
        ("human".to_owned(), Some("Ana Attendant".to_owned()))
    );

    let snapshot = origin
        .store()
        .org_snapshot(org.id, true)
        .expect("org snapshot");
    let row = snapshot.tables["messages"]
        .iter()
        .find(|row| row["id"] == Value::String(human.id.to_string()))
        .expect("the human message is in the file");
    assert_eq!(row["origin"], Value::String("human".to_owned()));
    assert_eq!(
        row["author_name"],
        Value::String("Ana Attendant".to_owned())
    );

    let destination = Scenario::new("backup-destination");
    destination
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the file");

    let read_rows = destination
        .store()
        .messages()
        .list(org.id, conversation.id, Page::default())
        .expect("list at the destination");
    assert_eq!(read_rows.len(), 1);
    assert_eq!(read_rows[0].origin, Origin::Human);
    assert_eq!(read_rows[0].author_name.as_deref(), Some("Ana Attendant"));
}

#[test]
fn old_backup_without_columns_imports_as_agent() {
    let origin = Scenario::new("old-backup-origin");
    let (org, conversation) = org_and_conversation(origin.store(), "old");
    origin
        .store()
        .messages()
        .write(
            org.id,
            output_from_agent(conversation.id, "message from before MX-03"),
        )
        .expect("records");

    let mut snapshot = origin
        .store()
        .org_snapshot(org.id, true)
        .expect("org snapshot");
    for row in snapshot.tables.get_mut("messages").expect("has messages") {
        let object = row.as_object_mut().expect("row is an object");
        object.remove("origin");
        object.remove("author_name");
    }

    let destination = Scenario::new("old-backup-destination");
    destination
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the old file");

    let read_rows = destination
        .store()
        .messages()
        .list(org.id, conversation.id, Page::default())
        .expect("list at the destination");
    assert_eq!(read_rows.len(), 1);
    assert_eq!(read_rows[0].origin, Origin::Agent);
    assert_eq!(read_rows[0].author_name, None);
}

#[test]
fn origin_migration_keeps_messages_that_already_existed() {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("poph-origin-migration-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the folder");
    let path = folder.join("harness.db");
    let conn = rusqlite::Connection::open(&path).expect("opens the database");

    migrate(&conn, "harness.db", &path, &HARNESS_MIGRATIONS[..2], 1).expect("migrates up to 2");
    conn.execute_batch("PRAGMA foreign_keys = OFF;")
        .expect("disables the check");
    conn.execute_batch(
        "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at)
            VALUES ('m-1', 'org-1', 'conv-1', 'out', 'assistant', 'first', 10),
                   ('m-2', 'org-1', 'conv-1', 'in', 'user', 'second', 20);",
    )
    .expect("writes messages in the old format");

    let report =
        migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates up to 3");
    assert_eq!(report.version_before, 2);
    assert_eq!(report.version_after, poph_store::harness_target_version());

    let total: i64 = conn
        .query_row("SELECT count(*) FROM messages", [], |row| row.get(0))
        .expect("counts");
    assert_eq!(total, 2, "no row lost");

    let rows: Vec<(String, String, Option<String>)> = {
        let mut statement = conn
            .prepare("SELECT id, origin, author_name FROM messages ORDER BY id")
            .expect("prepares");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    };
    assert_eq!(
        rows,
        vec![
            ("m-1".to_owned(), "agent".to_owned(), None),
            ("m-2".to_owned(), "agent".to_owned(), None),
        ],
        "the old messages get `agent` and a null author"
    );

    let refused = conn.execute(
        "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at, origin)
            VALUES ('m-3', 'org-1', 'conv-1', 'out', 'assistant', 'x', 30, 'robo')",
        [],
    );
    assert!(
        refused.is_err(),
        "an origin outside the set must be refused"
    );

    drop(conn);
    let _ = fs::remove_dir_all(&folder);
}
