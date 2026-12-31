use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    AttachmentRecord, Conversation, ConversationStatus, Direction, HumanMessage,
    HumanMessageOutcome, InternalConversation, InternalMessage, NewAgent, NewAttachmentFile,
    NewChannelAttachment, NewConversation, NewHumanFile, NewInternalConversation, NewMessage,
    NewOrg, Org, Origin, Page, Role, Store, file_version, harness_target_version,
};
use poph_types::{ConversationId, OrgId};
use rusqlite::{Connection, params};

const T0: i64 = 1_700_000_000_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-attachments-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(T0));
        let handle = Arc::clone(&clock);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || handle.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            clock,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn set_now(&self, now: i64) {
        self.clock.store(now, Ordering::SeqCst);
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn create_org(store: &Store, slug: &str) -> Org {
    store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
}

fn org_and_conversation(store: &Store, slug: &str) -> (Org, Conversation) {
    let org = create_org(store, slug);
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
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000000".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    (org, conversation)
}

fn internal_conversation(
    store: &Store,
    org: OrgId,
    creator: &str,
    members: &[&str],
) -> InternalConversation {
    let participant_ids: Vec<String> = members.iter().map(|actor| (*actor).to_owned()).collect();
    store
        .internal_chat()
        .create(
            org,
            NewInternalConversation {
                title: Some("Shift"),
                created_by: creator,
                participant_ids: &participant_ids,
            },
        )
        .expect("creates the internal conversation")
}

fn sha(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

fn attachment_input<'a>(
    name: &'a str,
    sha256: &'a str,
    blob_path: &'a str,
) -> NewAttachmentFile<'a> {
    NewAttachmentFile {
        name,
        mime: "image/png",
        size_bytes: 128,
        sha256,
        blob_path,
        extracted_text: None,
        extraction_status: "skipped",
    }
}

fn human_file<'a>(
    client_message_id: &'a str,
    author_id: &'a str,
    author_name: &'a str,
    caption: &'a str,
    file: NewAttachmentFile<'a>,
    stored_at: Option<i64>,
) -> NewHumanFile<'a> {
    NewHumanFile {
        client_message_id,
        author_id,
        author_name,
        caption,
        file,
        stored_at,
    }
}

fn connection(store: &Store) -> Connection {
    Connection::open(store.harness_path()).expect("opens the database to check")
}

fn count(store: &Store, sql: &str, parameter: &str) -> i64 {
    let conn = connection(store);
    if parameter.is_empty() {
        conn.query_row(sql, [], |row| row.get(0)).expect("counts")
    } else {
        conn.query_row(sql, [parameter], |row| row.get(0))
            .expect("counts")
    }
}

fn stored_human(outcome: HumanMessageOutcome) -> HumanMessage {
    match outcome {
        HumanMessageOutcome::Stored(human) => *human,
        other => panic!("expected Stored, got {other:?}"),
    }
}

#[test]
fn migration_adds_stored_at_and_partial_index_and_keeps_rows() {
    let scenario = Scenario::new("migration");
    let store = scenario.store();
    let columns = store.columns("attachments").expect("attachment columns");
    assert_eq!(
        columns
            .iter()
            .filter(|column| *column == "stored_at")
            .count(),
        1
    );

    let last = HARNESS_MIGRATIONS.last().expect("last migration");
    assert_eq!(last.name, "0049_push_subscription_person");
    assert_eq!(last.version, 49);
    assert_eq!(
        file_version(store.harness_path()).expect("version"),
        Some(harness_target_version())
    );
    assert_eq!(harness_target_version(), 49);

    let conn = connection(store);
    let index_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master
              WHERE type = 'index' AND name = 'ix_attachments_unstored'
                AND tbl_name = 'attachments'",
            [],
            |row| row.get(0),
        )
        .expect("partial index");
    assert!(index_sql.contains("attachments (created_at)"));
    assert!(index_sql.contains("WHERE stored_at IS NULL"));
    let mut statement = conn
        .prepare("PRAGMA index_info(ix_attachments_unstored)")
        .expect("info");
    let indexed: Vec<String> = statement
        .query_map([], |row| row.get(2))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    assert_eq!(indexed, vec!["created_at".to_owned()]);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    assert!(
        store
            .broken_foreign_keys()
            .expect("foreign keys")
            .is_empty()
    );

    let folder =
        std::env::temp_dir().join(format!("poph-attachments-upgrade-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("upgrade folder");
    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("opens old database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let before: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 38)
        .collect();
    assert_eq!(before.last().expect("previous last").version, 38);
    migrate(&conn, "harness.db", &path, &before, 1).expect("migrates up to 38");
    let previous_columns: Vec<String> = conn
        .prepare("PRAGMA table_info(attachments)")
        .expect("info")
        .query_map([], |row| row.get(1))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    assert!(!previous_columns.iter().any(|column| column == "stored_at"));
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-old', 'Org', 'org-old', 1, 1)",
        [],
    )
    .expect("old org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES ('agent-old', 'org-old', 'Agent', 'agent-old', 'antigravity2api', 'gemini', 1, 1)",
        [],
    )
    .expect("old agent");
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, channel, status, version, created_at, updated_at)
         VALUES ('conv-old', 'org-old', 'agent-old', 'whatsapp', 'transferred', 1, 1, 1)",
        [],
    )
    .expect("old conversation");
    conn.execute(
        "INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, created_at)
         VALUES ('msg-old', 'org-old', 'conv-old', 'in', 'user', 'hi', 1)",
        [],
    )
    .expect("old message");
    conn.execute(
        "INSERT INTO attachments
            (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path, created_at)
         VALUES ('att-old', 'org-old', 'msg-old', 'old.png', 'image/png', 10, ?1, 'org/old', 1)",
        params![sha(1)],
    )
    .expect("old attachment");
    let up_to_39: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 39)
        .collect();
    let report = migrate(&conn, "harness.db", &path, &up_to_39, 2).expect("migrates");
    assert_eq!(report.version_after, 39);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].version, 39);
    assert_eq!(report.applied[0].name, "0039_attachment_storage");
    let stored_at: Option<i64> = conn
        .query_row(
            "SELECT stored_at FROM attachments WHERE id = 'att-old'",
            [],
            |row| row.get(0),
        )
        .expect("old row");
    assert_eq!(stored_at, None);
    let total: i64 = conn
        .query_row("SELECT count(*) FROM attachments", [], |row| row.get(0))
        .expect("count");
    assert_eq!(total, 1);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    {
        let mut foreign = conn.prepare("PRAGMA foreign_key_check").expect("fk check");
        assert!(
            foreign
                .query_map([], |_| Ok(()))
                .expect("query")
                .next()
                .is_none()
        );
    }
    drop(conn);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn human_file_stores_author_caption_attachment_stored_at_and_file_outbox() {
    let scenario = Scenario::new("human-file");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "human-file");
    let sha_a = sha(1);
    let stored_at = T0 + 5;
    let human = stored_human(
        store
            .messages()
            .record_human_file(
                org.id,
                conversation.id,
                human_file(
                    "client-msg-1",
                    "user:ana",
                    "Ana",
                    "Look at this",
                    NewAttachmentFile {
                        name: "photo.png",
                        mime: "image/png",
                        size_bytes: 128,
                        sha256: &sha_a,
                        blob_path: "org/photo",
                        extracted_text: Some("caption text"),
                        extraction_status: "ok",
                    },
                    Some(stored_at),
                ),
                None,
            )
            .expect("records the human file"),
    );

    assert_eq!(human.author_id, "user:ana");
    assert!(human.transferred);
    assert_eq!(human.message.direction, Direction::Outbound);
    assert_eq!(human.message.role, Role::Assistant);
    assert_eq!(human.message.origin, Origin::Human);
    assert_eq!(human.message.author_name.as_deref(), Some("Ana"));
    assert_eq!(human.message.text, "Look at this");
    assert_eq!(human.message.external_id.as_deref(), Some("client-msg-1"));
    assert_eq!(human.message.conversation_id, conversation.id);
    assert_eq!(human.message.created_at, T0);

    let attachments = store
        .messages()
        .attachments(org.id, human.message.id)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1);
    let attachment: &AttachmentRecord = &attachments[0];
    assert_eq!(attachment.name, "photo.png");
    assert_eq!(attachment.mime, "image/png");
    assert_eq!(attachment.size_bytes, 128);
    assert_eq!(attachment.sha256, sha_a);
    assert_eq!(attachment.blob_path, "org/photo");
    assert_eq!(attachment.extracted_text.as_deref(), Some("caption text"));
    assert_eq!(attachment.extraction_status, "ok");
    assert_eq!(attachment.stored_at, Some(stored_at));
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&human.message.attachments_json).expect("ids"),
        vec![attachment.id.to_string()]
    );
    let by_conversation = store
        .messages()
        .attachment_of_conversation(org.id, conversation.id, attachment.id)
        .expect("reads the attachment")
        .expect("attachment exists");
    assert_eq!(by_conversation.stored_at, Some(stored_at));

    let author_id: Option<String> = connection(store)
        .query_row(
            "SELECT author_id FROM messages WHERE id = ?1",
            [human.message.id.to_string()],
            |row| row.get(0),
        )
        .expect("message author");
    assert_eq!(author_id.as_deref(), Some("user:ana"));

    assert_eq!(human.outbox.kind, "file");
    assert_eq!(human.outbox.conversation_id, conversation.id);
    assert_eq!(human.outbox.created_at, T0);
    let payload: serde_json::Value =
        serde_json::from_str(&human.outbox.content_json).expect("payload");
    assert_eq!(payload["blob_ref"], "org/photo");
    assert_eq!(payload["file_id"], attachment.id.to_string());
    assert_eq!(payload["name"], "photo.png");
    assert_eq!(payload["mime"], "image/png");
    assert_eq!(payload["size_bytes"], 128);
    assert_eq!(payload["sha256"], sha_a);
    assert_eq!(payload["caption"], "Look at this");

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(later.version, 2);
    assert_eq!(later.last_message_at, Some(T0));
    let assignments = store
        .conversations()
        .assignments(org.id, &[conversation.id])
        .expect("assignments");
    let assignment = assignments.get(&conversation.id).expect("assignment");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));
    assert_eq!(assignment.assigned_at, Some(T0));

    let (actor_kind, actor_id, action): (String, String, String) = connection(store)
        .query_row(
            "SELECT actor_kind, actor_id, action FROM audit_log
              WHERE action = 'human_takeover' AND entity_id = ?1",
            [conversation.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("audit row");
    assert_eq!(actor_kind, "human");
    assert_eq!(actor_id, "user:ana");
    assert_eq!(action, "human_takeover");

    let events = store
        .org_events()
        .list_since(org.id, None, 1000)
        .expect("events");
    let created = events
        .iter()
        .find(|event| event.kind == "message.created")
        .expect("message.created event");
    let created_payload: serde_json::Value =
        serde_json::from_str(&created.payload).expect("event payload");
    assert_eq!(
        created_payload["conversation_id"],
        conversation.id.to_string()
    );
    assert_eq!(created_payload["message_id"], human.message.id.to_string());
    assert_eq!(created_payload["direction"], "out");
    assert_eq!(created_payload["origin"], "human");
    assert_eq!(created_payload["author_id"], "user:ana");
    let updated = events
        .iter()
        .find(|event| event.kind == "conversation.updated")
        .expect("conversation.updated event");
    let updated_payload: serde_json::Value =
        serde_json::from_str(&updated.payload).expect("event payload");
    assert_eq!(
        updated_payload["conversation_id"],
        conversation.id.to_string()
    );
    assert_eq!(updated_payload["status"], "transferred");
    assert_eq!(updated_payload["assignee_id"], "user:ana");
}

#[test]
fn human_file_repeat_returns_same_message_and_conflict_on_different_content() {
    let scenario = Scenario::new("human-repeat");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "human-repeat");
    let sha_a = sha(2);
    let sha_b = sha(3);
    let first = stored_human(
        store
            .messages()
            .record_human_file(
                org.id,
                conversation.id,
                human_file(
                    "client-repeat",
                    "user:ana",
                    "Ana",
                    "same caption",
                    attachment_input("photo.png", &sha_a, "org/a"),
                    Some(T0),
                ),
                None,
            )
            .expect("records"),
    );

    scenario.set_now(T0 + 100);
    let repeated = match store
        .messages()
        .record_human_file(
            org.id,
            conversation.id,
            human_file(
                "client-repeat",
                "user:ana",
                "Ana",
                "same caption",
                attachment_input("photo.png", &sha_a, "org/a"),
                Some(T0 + 100),
            ),
            None,
        )
        .expect("repeats")
    {
        HumanMessageOutcome::Repeated(human) => *human,
        other => panic!("expected Repeated, got {other:?}"),
    };
    assert_eq!(repeated.message.id, first.message.id);
    assert_eq!(repeated.outbox.id, first.outbox.id);
    assert!(!repeated.transferred);
    assert_eq!(repeated.author_id, "user:ana");
    assert_eq!(repeated.outbox.kind, "file");
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover'",
            ""
        ),
        1
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    assert_eq!(later.version, 2);

    let different_sha = store
        .messages()
        .record_human_file(
            org.id,
            conversation.id,
            human_file(
                "client-repeat",
                "user:ana",
                "Ana",
                "same caption",
                attachment_input("photo.png", &sha_b, "org/b"),
                Some(T0 + 200),
            ),
            None,
        )
        .expect("conflicts");
    assert_eq!(different_sha, HumanMessageOutcome::Conflict);

    let different_caption = store
        .messages()
        .record_human_file(
            org.id,
            conversation.id,
            human_file(
                "client-repeat",
                "user:ana",
                "Ana",
                "other caption",
                attachment_input("photo.png", &sha_a, "org/a"),
                Some(T0 + 300),
            ),
            None,
        )
        .expect("conflicts");
    assert_eq!(different_caption, HumanMessageOutcome::Conflict);

    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
}

#[test]
fn human_file_on_closed_conversation_reopens_to_sender() {
    let scenario = Scenario::new("human-closed");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "human-closed");
    store
        .conversations()
        .change_status(
            org.id,
            conversation.id,
            conversation.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the conversation");
    let sha_a = sha(4);

    let outcome = store
        .messages()
        .record_human_file(
            org.id,
            conversation.id,
            human_file(
                "client-closed",
                "user:ana",
                "Ana",
                "too late",
                attachment_input("photo.png", &sha_a, "org/a"),
                Some(T0),
            ),
            None,
        )
        .expect("calls");
    let human = stored_human(outcome);
    assert!(human.reopened, "the file write reopened the conversation");
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover'",
            ""
        ),
        1
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(later.version, 3);
}

#[test]
fn human_file_missing_or_other_org_conversation_writes_nothing() {
    let scenario = Scenario::new("human-isolation");
    let store = scenario.store();
    let (org_a, conversation_a) = org_and_conversation(store, "human-a");
    let org_b = create_org(store, "human-b");
    let sha_a = sha(5);

    for (org, conversation) in [
        (org_b.id, conversation_a.id),
        (org_a.id, ConversationId::generate()),
    ] {
        let outcome = store
            .messages()
            .record_human_file(
                org,
                conversation,
                human_file(
                    "client-missing",
                    "user:ana",
                    "Ana",
                    "where?",
                    attachment_input("photo.png", &sha_a, "org/a"),
                    Some(T0),
                ),
                None,
            )
            .expect("calls");
        assert_eq!(outcome, HumanMessageOutcome::ConversationMissing);
    }
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation_a.id.to_string()
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org_a.id.to_string()
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_a.id.to_string()
        ),
        0
    );
    let later = store
        .conversations()
        .get(org_a.id, conversation_a.id)
        .expect("conversation");
    assert_eq!(later.status, ConversationStatus::Open);
    assert_eq!(later.version, 1);
}

#[test]
fn second_human_file_keeps_transferred_conversation_without_raising_version() {
    let scenario = Scenario::new("human-transfer");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "human-transfer");
    let sha_a = sha(6);
    let sha_b = sha(7);

    let first = stored_human(
        store
            .messages()
            .record_human_file(
                org.id,
                conversation.id,
                human_file(
                    "client-one",
                    "user:ana",
                    "Ana",
                    "first",
                    attachment_input("one.png", &sha_a, "org/a"),
                    Some(T0),
                ),
                None,
            )
            .expect("first"),
    );
    assert!(first.transferred);
    scenario.set_now(T0 + 50);
    let second = stored_human(
        store
            .messages()
            .record_human_file(
                org.id,
                conversation.id,
                human_file(
                    "client-two",
                    "user:ana",
                    "Ana",
                    "second",
                    attachment_input("two.png", &sha_b, "org/b"),
                    Some(T0 + 50),
                ),
                None,
            )
            .expect("second"),
    );
    assert!(!second.transferred);
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        2
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(later.version, 2);
    assert_eq!(later.last_message_at, Some(T0 + 50));
}

#[test]
fn internal_chat_post_file_stores_message_and_attachment_without_outbox() {
    let scenario = Scenario::new("internal-file");
    let store = scenario.store();
    let org = create_org(store, "internal-file");
    let conversation = internal_conversation(store, org.id, "user:ana", &["user:bia"]);
    let sha_a = sha(8);
    let stored_at = T0 + 9;
    let posted = store
        .internal_chat()
        .post_file(
            org.id,
            conversation.id,
            "user:ana",
            "Ana",
            "  see attached  ",
            NewAttachmentFile {
                name: "report.pdf",
                mime: "application/pdf",
                size_bytes: 4096,
                sha256: &sha_a,
                blob_path: "org/report",
                extracted_text: Some("extracted"),
                extraction_status: "ok",
            },
            Some(stored_at),
            None,
        )
        .expect("posts the file");

    assert_eq!(posted.org_id, org.id);
    assert_eq!(posted.conversation_id, conversation.id);
    assert_eq!(posted.author_id.as_deref(), Some("user:ana"));
    assert_eq!(posted.author_name.as_deref(), Some("Ana"));
    assert_eq!(posted.text, "see attached");
    assert_eq!(posted.created_at, T0);
    assert_eq!(posted.attachments.len(), 1);
    let attachment = &posted.attachments[0];
    assert_eq!(attachment.message_id, posted.id);
    assert_eq!(attachment.name, "report.pdf");
    assert_eq!(attachment.mime, "application/pdf");
    assert_eq!(attachment.size_bytes, 4096);
    assert_eq!(attachment.sha256, sha_a);
    assert_eq!(attachment.blob_path, "org/report");
    assert_eq!(attachment.extracted_text.as_deref(), Some("extracted"));
    assert_eq!(attachment.extraction_status, "ok");
    assert_eq!(attachment.stored_at, Some(stored_at));

    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org.id.to_string()
        ),
        1
    );
    let (status, last_message_at): (String, Option<i64>) = connection(store)
        .query_row(
            "SELECT status, last_message_at FROM conversations WHERE id = ?1",
            [conversation.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("conversation row");
    assert_eq!(status, "closed");
    assert_eq!(last_message_at, Some(T0));

    let events = store
        .org_events()
        .list_since(org.id, None, 1000)
        .expect("events");
    let created = events
        .iter()
        .find(|event| event.kind == "message.created")
        .expect("message.created event");
    let payload: serde_json::Value = serde_json::from_str(&created.payload).expect("payload");
    assert_eq!(payload["conversation_id"], conversation.id.to_string());
    assert_eq!(payload["channel"], "internal");
    assert_eq!(payload["message_id"], posted.id.to_string());
    assert_eq!(payload["author_id"], "user:ana");
    assert_eq!(payload["author_name"], "Ana");
    let participants: Vec<String> =
        serde_json::from_value(payload["participants"].clone()).expect("participants");
    assert_eq!(
        participants,
        vec!["user:ana".to_owned(), "user:bia".to_owned()]
    );

    let text_message = store
        .internal_chat()
        .post(
            org.id,
            conversation.id,
            "user:bia",
            "Bia",
            "plain text",
            None,
        )
        .expect("text post");
    assert!(text_message.attachments.is_empty());

    let listed = store
        .internal_chat()
        .messages(org.id, conversation.id, "user:ana", Page::with_limit(50))
        .expect("lists messages");
    assert_eq!(listed.len(), 2);
    let found: &InternalMessage = listed
        .iter()
        .find(|message| message.id == posted.id)
        .expect("file message in the list");
    assert_eq!(found.attachments, posted.attachments);
    let plain = listed
        .iter()
        .find(|message| message.id == text_message.id)
        .expect("text message in the list");
    assert!(plain.attachments.is_empty());
}

#[test]
fn internal_chat_file_only_last_message_preview_uses_file_name() {
    let scenario = Scenario::new("internal-preview");
    let store = scenario.store();
    let org = create_org(store, "internal-preview");
    let conversation = internal_conversation(store, org.id, "user:ana", &["user:bia"]);
    let sha_a = sha(9);
    let sha_b = sha(10);

    let file_only = store
        .internal_chat()
        .post_file(
            org.id,
            conversation.id,
            "user:ana",
            "Ana",
            "   ",
            attachment_input("photo.png", &sha_a, "org/a"),
            Some(T0),
            None,
        )
        .expect("file only");
    assert_eq!(file_only.text, "");
    assert_eq!(file_only.attachments.len(), 1);

    let items = store
        .internal_chat()
        .list_for(org.id, "user:ana", Page::with_limit(50))
        .expect("lists conversations");
    let item = items
        .iter()
        .find(|item| item.conversation.id == conversation.id)
        .expect("conversation item");
    let last = item.last_message.as_ref().expect("last message");
    assert_eq!(last.id, file_only.id);
    assert_eq!(last.text, "photo.png");
    assert_eq!(last.author_id.as_deref(), Some("user:ana"));
    assert_eq!(last.author_name.as_deref(), Some("Ana"));

    let listed = store
        .internal_chat()
        .messages(org.id, conversation.id, "user:ana", Page::with_limit(50))
        .expect("lists messages");
    let stored = listed
        .iter()
        .find(|message| message.id == file_only.id)
        .expect("file message");
    assert_eq!(stored.text, "");

    scenario.set_now(T0 + 20);
    let captioned = store
        .internal_chat()
        .post_file(
            org.id,
            conversation.id,
            "user:ana",
            "Ana",
            "with caption",
            attachment_input("report.pdf", &sha_b, "org/b"),
            None,
            None,
        )
        .expect("captioned");
    let items = store
        .internal_chat()
        .list_for(org.id, "user:ana", Page::with_limit(50))
        .expect("lists conversations");
    let item = items
        .iter()
        .find(|item| item.conversation.id == conversation.id)
        .expect("conversation item");
    let last = item.last_message.as_ref().expect("last message");
    assert_eq!(last.id, captioned.id);
    assert_eq!(last.text, "with caption");
}

#[test]
fn internal_chat_post_file_is_refused_for_non_participant_and_other_org() {
    let scenario = Scenario::new("internal-isolation");
    let store = scenario.store();
    let org_a = create_org(store, "internal-a");
    let org_b = create_org(store, "internal-b");
    let conversation = internal_conversation(store, org_a.id, "user:ana", &["user:bia"]);
    let sha_a = sha(11);
    let before_events = store
        .org_events()
        .list_since(org_a.id, None, 1000)
        .expect("events")
        .len();

    let non_participant = store
        .internal_chat()
        .post_file(
            org_a.id,
            conversation.id,
            "user:carol",
            "Carol",
            "hi",
            attachment_input("photo.png", &sha_a, "org/a"),
            Some(T0),
            None,
        )
        .expect_err("non participant refused");
    assert!(non_participant.is_not_found());

    let other_org = store
        .internal_chat()
        .post_file(
            org_b.id,
            conversation.id,
            "user:ana",
            "Ana",
            "hi",
            attachment_input("photo.png", &sha_a, "org/a"),
            Some(T0),
            None,
        )
        .expect_err("other org refused");
    assert!(other_org.is_not_found());

    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org_b.id.to_string()
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &org_a.id.to_string()
        ),
        0
    );
    let after_events = store
        .org_events()
        .list_since(org_a.id, None, 1000)
        .expect("events")
        .len();
    assert_eq!(after_events, before_events);
}

#[test]
fn pending_attachment_uploads_lists_oldest_unstored_and_mark_sets_stored_at() {
    let scenario = Scenario::new("pending");
    let store = scenario.store();
    let org_a = create_org(store, "pending-a");
    let org_b = create_org(store, "pending-b");
    let conv_a = internal_conversation(store, org_a.id, "user:ana", &["user:bia"]);
    let conv_b = internal_conversation(store, org_b.id, "user:bia", &["user:ana"]);
    let sha_stored = sha(12);
    let sha_b = sha(13);
    let sha_c = sha(14);
    let sha_e = sha(15);

    scenario.set_now(1000);
    let stored = store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "already stored",
            attachment_input("stored.png", &sha_stored, "org/stored"),
            Some(1000),
            None,
        )
        .expect("stored file");

    scenario.set_now(1500);
    let e = store
        .internal_chat()
        .post_file(
            org_b.id,
            conv_b.id,
            "user:bia",
            "Bia",
            "e",
            attachment_input("e.png", &sha_e, "org/e"),
            None,
            None,
        )
        .expect("pending e");

    scenario.set_now(2000);
    let b = store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "b",
            attachment_input("b.png", &sha_b, "org/b"),
            None,
            None,
        )
        .expect("pending b");

    scenario.set_now(3000);
    let c = store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "c",
            attachment_input("c.png", &sha_c, "org/c"),
            None,
            None,
        )
        .expect("pending c");

    let all = store
        .messages()
        .pending_attachment_uploads(10)
        .expect("pending");
    assert_eq!(
        all,
        vec![
            (
                org_b.id,
                e.attachments[0].id,
                sha_e.clone(),
                "image/png".to_owned(),
                "org/e".to_owned()
            ),
            (
                org_a.id,
                b.attachments[0].id,
                sha_b.clone(),
                "image/png".to_owned(),
                "org/b".to_owned()
            ),
            (
                org_a.id,
                c.attachments[0].id,
                sha_c.clone(),
                "image/png".to_owned(),
                "org/c".to_owned()
            ),
        ]
    );
    let first_two = store
        .messages()
        .pending_attachment_uploads(2)
        .expect("pending limited");
    assert_eq!(first_two, all[..2].to_vec());
    assert_eq!(
        store
            .messages()
            .pending_attachment_uploads(0)
            .expect("pending zero"),
        Vec::new()
    );

    store
        .messages()
        .mark_attachment_stored(org_a.id, b.attachments[0].id, 5000)
        .expect("marks stored");
    store
        .messages()
        .mark_attachment_stored(org_b.id, c.attachments[0].id, 6000)
        .expect("wrong org is a no-op");
    let remaining = store
        .messages()
        .pending_attachment_uploads(10)
        .expect("pending after mark");
    assert_eq!(
        remaining,
        vec![
            (
                org_b.id,
                e.attachments[0].id,
                sha_e,
                "image/png".to_owned(),
                "org/e".to_owned()
            ),
            (
                org_a.id,
                c.attachments[0].id,
                sha_c,
                "image/png".to_owned(),
                "org/c".to_owned()
            ),
        ]
    );
    let marked = store
        .messages()
        .attachments(org_a.id, b.id)
        .expect("attachments of b");
    assert_eq!(marked[0].stored_at, Some(5000));
    let still_pending = store
        .messages()
        .attachments(org_a.id, c.id)
        .expect("attachments of c");
    assert_eq!(still_pending[0].stored_at, None);
    let already = store
        .messages()
        .attachments(org_a.id, stored.id)
        .expect("attachments of stored");
    assert_eq!(already[0].stored_at, Some(1000));
}

#[test]
fn attachment_hashes_are_isolated_per_org() {
    let scenario = Scenario::new("hashes");
    let store = scenario.store();
    let org_a = create_org(store, "hashes-a");
    let org_b = create_org(store, "hashes-b");
    let org_empty = create_org(store, "hashes-empty");
    let conv_a = internal_conversation(store, org_a.id, "user:ana", &["user:bia"]);
    let conv_b = internal_conversation(store, org_b.id, "user:bia", &["user:ana"]);
    let sha_a = sha(16);
    let sha_b = sha(17);
    let sha_c = sha(18);

    store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "a1",
            attachment_input("one.png", &sha_a, "org/a1"),
            Some(T0),
            None,
        )
        .expect("a1");
    store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "a2",
            attachment_input("two.png", &sha_b, "org/a2"),
            None,
            None,
        )
        .expect("a2");
    store
        .internal_chat()
        .post_file(
            org_a.id,
            conv_a.id,
            "user:ana",
            "Ana",
            "a3",
            attachment_input("dup.png", &sha_a, "org/a3"),
            None,
            None,
        )
        .expect("a3");
    store
        .internal_chat()
        .post_file(
            org_b.id,
            conv_b.id,
            "user:bia",
            "Bia",
            "b1",
            attachment_input("three.png", &sha_c, "org/b1"),
            None,
            None,
        )
        .expect("b1");

    let hashes_a = store
        .messages()
        .attachment_hashes(org_a.id)
        .expect("hashes a");
    assert_eq!(hashes_a, HashSet::from([sha_a, sha_b]));
    let hashes_b = store
        .messages()
        .attachment_hashes(org_b.id)
        .expect("hashes b");
    assert_eq!(hashes_b, HashSet::from([sha_c]));
    let hashes_empty = store
        .messages()
        .attachment_hashes(org_empty.id)
        .expect("hashes empty");
    assert!(hashes_empty.is_empty());
}

#[test]
fn inbound_write_passes_stored_at_through() {
    let scenario = Scenario::new("inbound");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "inbound");
    let sha_a = sha(19);
    let message = store
        .messages()
        .write_with_attachments(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "inbound".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
            &[NewChannelAttachment {
                name: "in.png".to_owned(),
                mime: "image/png".to_owned(),
                size_bytes: 64,
                sha256: sha_a.clone(),
                blob_path: "org/in".to_owned(),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(T0 + 3),
            }],
        )
        .expect("writes inbound with attachment");
    let attachments = store
        .messages()
        .attachments(org.id, message.id)
        .expect("attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].sha256, sha_a);
    assert_eq!(attachments[0].stored_at, Some(T0 + 3));
    let pending = store
        .messages()
        .pending_attachment_uploads(10)
        .expect("pending");
    assert!(pending.is_empty());
}
