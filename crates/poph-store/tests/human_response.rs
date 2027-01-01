use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Conversation, ConversationStatus, HumanMessageOutcome, HumanRecording, HumanResponse, NewAgent,
    NewAttachmentFile, NewConversation, NewHumanFile, NewHumanMessage, NewHumanResponse, NewOrg,
    Org, Origin, Store,
};
use poph_types::{ConversationId, OrgId, RecordStatus};
use rusqlite::{Connection, params};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-response-{label}-{}-{n}", std::process::id()));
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
    org_and_conversation_on(store, slug, "matrix", "!room:matrix-dev.local")
}

fn org_and_conversation_on(
    store: &Store,
    slug: &str,
    channel: &str,
    peer: &str,
) -> (Org, Conversation) {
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
                channel: channel.to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    (org, conversation)
}

fn close_conversation(store: &Store, org: &Org, conversation: &Conversation) {
    store
        .conversations()
        .close_audited(
            org.id,
            conversation.id,
            conversation.version,
            "token".to_owned(),
        )
        .expect("closes the conversation");
}

fn event_count(store: &Store, org: OrgId, conversation: ConversationId, kind: &str) -> i64 {
    let conn = connection(store);
    conn.query_row(
        "SELECT count(*) FROM org_events WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3",
        params![org.to_string(), conversation.to_string(), kind],
        |row| row.get(0),
    )
    .expect("counts the org events")
}

fn audit_count(store: &Store, org: OrgId, conversation: ConversationId, action: &str) -> i64 {
    let conn = connection(store);
    conn.query_row(
        "SELECT count(*) FROM audit_log
          WHERE org_id = ?1 AND action = ?2 AND entity = 'conversation' AND entity_id = ?3",
        params![org.to_string(), action, conversation.to_string()],
        |row| row.get(0),
    )
    .expect("counts the audit rows")
}

fn connection(store: &Store) -> Connection {
    Connection::open(store.harness_path()).expect("opens the database to check")
}

fn count_rows(store: &Store, sql: &str, parametro: &str) -> i64 {
    let conn = connection(store);
    if parametro.is_empty() {
        conn.query_row(sql, [], |row| row.get(0)).expect("counts")
    } else {
        conn.query_row(sql, [parametro], |row| row.get(0))
            .expect("counts")
    }
}

fn write(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    event: &str,
    text: &str,
) -> poph_store::error::TransitionOutcome<HumanResponse> {
    let sent = format!("*[Ana]*:\n{text}");
    store.messages().register_response_human(
        org,
        conversation,
        NewHumanResponse {
            event_id: event,
            raw_text: text,
            sent_text: &sent,
            author_id: "@ph_ana:matrix-dev.local",
            author_name: "Ana",
        },
        None,
    )
}

#[test]
fn happy_recording_writes_message_output_passage_and_audit() {
    let scenario = Scenario::new("feliz");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "feliz");
    assert_eq!(conversation.version, 1);

    let response = write(store, org.id, conversation.id, "$event-1", "hi, I am Ana")
        .expect("records the response");
    let HumanResponse::Stored(recording) = response else {
        panic!("expected Stored, got {response:?}");
    };
    let HumanRecording {
        message,
        output,
        just_transferred,
        reopened,
    } = *recording;
    assert!(!reopened, "an open conversation does not reopen");

    assert_eq!(message.origin, Origin::Human);
    assert_eq!(message.author_name.as_deref(), Some("Ana"));
    assert_eq!(message.external_id.as_deref(), Some("$event-1"));
    assert_eq!(message.text, "hi, I am Ana");
    assert_eq!(
        message.turn_id,
        Some(output.turn_id),
        "message and outbox linked by the turn"
    );

    assert_eq!(output.seq, 0);
    assert_eq!(output.kind, "text");
    let content: serde_json::Value =
        serde_json::from_str(&output.content_json).expect("payload is JSON");
    assert_eq!(content["text"], "*[Ana]*:\nhi, I am Ana");

    assert!(just_transferred);
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(later.version, 2);

    let (origin, author): (String, Option<String>) = connection(store)
        .query_row(
            "SELECT origin, author_name FROM messages WHERE id = ?1",
            [message.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads the message");
    assert_eq!((origin.as_str(), author.as_deref()), ("human", Some("Ana")));
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        1
    );
    let (actor_kind, actor_identifier, action, entity): (String, String, String, String) =
        connection(store)
            .query_row(
                "SELECT actor_kind, actor_id, action, entity FROM audit_log
              WHERE action = 'human_takeover'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("reads the audit");
    assert_eq!(actor_kind, "matrix_user");
    assert_eq!(actor_identifier, "@ph_ana:matrix-dev.local");
    assert_eq!(action, "human_takeover");
    assert_eq!(entity, "conversation");
}

#[test]
fn repeated_event_returns_duplicate_without_second_output() {
    let scenario = Scenario::new("duplicate");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "duplicate");

    let first = write(store, org.id, conversation.id, "$event-2", "first time").expect("records");
    assert!(matches!(first, HumanResponse::Stored(_)));

    let repeated_item =
        write(store, org.id, conversation.id, "$event-2", "other text").expect("repeats");
    assert_eq!(repeated_item, HumanResponse::Duplicate);

    let conversation_id = conversation.id.to_string();
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_id
        ),
        1,
        "the second call does not create a second outbox row"
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation_id
        ),
        1
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover' AND entity_id = ?1",
            &conversation_id
        ),
        1,
        "the duplicate does not record the audit again"
    );
}

fn write_message(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    client_message_id: &str,
    text: &str,
    author: &str,
) -> poph_store::error::TransitionOutcome<HumanMessageOutcome> {
    let sent = format!("**[Ana]**: {text}");
    store.messages().register_response_human_message(
        org,
        conversation,
        NewHumanMessage {
            client_message_id,
            raw_text: text,
            sent_text: &sent,
            author_id: author,
            author_name: "Ana",
            attachment_ids: &[],
        },
        None,
    )
}

#[test]
fn closed_conversation_writes_nothing() {
    let scenario = Scenario::new("closed");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation_on(store, "closed", "internal", "user:ana");
    close_conversation(store, &org, &conversation);

    let response = write_message(
        store,
        org.id,
        conversation.id,
        "client-3",
        "too late",
        "user:ana",
    )
    .expect("calls");
    assert_eq!(response, HumanMessageOutcome::ConversationClosed);

    let conversation_id = conversation.id.to_string();
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts"),
        0
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_id
        ),
        0
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover'",
            ""
        ),
        0
    );
    assert_eq!(
        audit_count(store, org.id, conversation.id, "reopen"),
        0,
        "an internal conversation never reopens"
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Closed);
}

#[test]
fn conversation_from_other_org_returns_missing() {
    let scenario = Scenario::new("other-org");
    let store = scenario.store();
    let (org_a, conversation_a) = org_and_conversation(store, "org-a");
    let org_b = create_org(store, "org-b");

    let response = write(store, org_b.id, conversation_a.id, "$event-4", "leak?").expect("calls");
    assert_eq!(response, HumanResponse::ConversationMissing);

    let conversation_id = conversation_a.id.to_string();
    assert_eq!(
        store
            .messages()
            .count_rows(org_a.id, conversation_a.id)
            .expect("counts"),
        0
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_id
        ),
        0
    );
    let later = store
        .conversations()
        .get(org_a.id, conversation_a.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Open);
    assert_eq!(later.version, 1);
}

#[test]
fn failure_in_audit_undoes_message_output_and_passage() {
    let scenario = Scenario::new("failure");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "failure");

    connection(store)
        .execute_batch(
            "CREATE TRIGGER refuses_takeover BEFORE INSERT ON audit_log
               WHEN NEW.action = 'human_takeover'
             BEGIN
               SELECT RAISE(ABORT, 'forced failure in the test');
             END;",
        )
        .expect("creates the trigger");

    let result = write(store, org.id, conversation.id, "$event-5", "will fail");
    assert!(result.is_err(), "the audit failure must surface");

    let conversation_id = conversation.id.to_string();
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM messages WHERE external_id = '$event-5'",
            ""
        ),
        0,
        "without a recorded message"
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_id
        ),
        0,
        "without an outbox row"
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(
        later.status,
        ConversationStatus::Open,
        "status did not change"
    );
    assert_eq!(later.version, 1, "version did not go up");

    connection(store)
        .execute_batch("DROP TRIGGER refuses_takeover")
        .expect("removes the trigger");
    let after_trigger = write(store, org.id, conversation.id, "$event-5", "now it goes");
    assert!(matches!(after_trigger, Ok(HumanResponse::Stored(_))));
}

#[test]
fn already_transferred_conversation_stays_transferred_without_raising_version() {
    let scenario = Scenario::new("transferred");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "transferred");
    store
        .conversations()
        .transfer(
            org.id,
            conversation.id,
            None,
            Some("system".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfere");
    let before = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(before.status, ConversationStatus::Transferred);
    assert_eq!(before.version, 2);

    let first = write(store, org.id, conversation.id, "$event-6", "first").expect("records");
    let HumanResponse::Stored(recording) = first else {
        panic!("expected Stored, got {first:?}");
    };
    let just_transferred = recording.just_transferred;
    assert!(
        !just_transferred,
        "it was already transferred: this response does not transfer"
    );

    let second = write(store, org.id, conversation.id, "$event-7", "second").expect("records");
    assert!(matches!(second, HumanResponse::Stored(_)));

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(
        later.version, 2,
        "the version does not go up on every response"
    );
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        2,
        "each new response enters the queue"
    );
}

#[test]
fn audit_migration_keeps_rows_and_accepts_matrix_user() {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("poph-response-mig-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the folder");
    let path = folder.join("harness.db");

    {
        let conn = Connection::open(&path).expect("abre");
        conn.pragma_update(None, "foreign_keys", "ON")
            .expect("pragma");
        migrate(&conn, "harness.db", &path, &HARNESS_MIGRATIONS[..3], 1).expect("migrates up to 3");
        for index in 0..3 {
            conn.execute(
                "INSERT INTO audit_log (id, org_id, actor_kind, actor_id, action, entity, entity_id,
                                        detail_json, created_at)
                 VALUES (?1, NULL, 'cli', NULL, 'old', 'agent', ?2, '{}', ?3)",
                params![format!("aud-{index}"), format!("ent-{index}"), 10 + index],
            )
            .expect("inserts the old audit");
        }
    }

    let conn = Connection::open(&path).expect("reabre");
    let report = migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates");
    assert_eq!(report.version_after, poph_store::harness_target_version());

    let total: i64 = conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE action = 'old'",
            [],
            |l| l.get(0),
        )
        .expect("counts");
    assert_eq!(total, 3, "no audit row was lost");
    let integridade: String = conn
        .query_row("PRAGMA integrity_check", [], |l| l.get(0))
        .expect("integridade");
    assert_eq!(integridade, "ok");

    conn.execute(
        "INSERT INTO audit_log (id, org_id, actor_kind, actor_id, action, entity, entity_id,
                                detail_json, created_at)
         VALUES ('aud-new', NULL, 'matrix_user', '@ph_ana:x', 'human_takeover', 'conversation',
                 'c', '{}', 20)",
        [],
    )
    .expect("matrix_user is accepted");

    let refused = conn.execute(
        "INSERT INTO audit_log (id, org_id, actor_kind, actor_id, action, entity, entity_id,
                                detail_json, created_at)
         VALUES ('aud-bad', NULL, 'engine', NULL, 'x', 'y', NULL, '{}', 21)",
        [],
    );
    assert!(
        refused.is_err(),
        "actor_kind outside the list remains refused"
    );

    let indexes: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master
              WHERE type = 'index' AND name IN ('ix_audit_log_time', 'ix_audit_log_org')",
            [],
            |l| l.get(0),
        )
        .expect("indexes");
    assert_eq!(indexes, 2);

    drop(conn);
    let _ = fs::remove_dir_all(&folder);
}

fn write_file(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    event: &str,
) -> poph_store::error::TransitionOutcome<HumanResponse> {
    store.messages().record_human_response_with_file(
        org,
        conversation,
        poph_store::HumanResponseWithFile {
            event_id: event,
            author_id: "@ph_ana:matrix-dev.local",
            author_name: "Ana",
            file: poph_store::ResponseFile {
                name: "report.pdf",
                mime: "application/pdf",
                size_bytes: 1_024,
                sha256: &"a".repeat(64),
                blob_path: "org/sha",
                caption: "**[Ana]**",
                extraction_status: "skipped",
            },
        },
        None,
    )
}

#[test]
fn response_with_file_writes_message_attachment_queue_passage_and_audit() {
    let scenario = Scenario::new("file-happy");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "file");

    let result = write_file(
        store,
        org.id,
        conversation.id,
        "$event-file:matrix-dev.local",
    )
    .expect("records");
    let HumanResponse::Stored(recording) = result else {
        panic!("expected stored, got {result:?}");
    };

    assert_eq!(recording.message.direction, poph_store::Direction::Outbound);
    assert_eq!(recording.message.origin, Origin::Human);
    assert_eq!(recording.message.text, "");
    assert_eq!(
        recording.message.external_id.as_deref(),
        Some("$event-file:matrix-dev.local")
    );
    assert_eq!(recording.message.author_name.as_deref(), Some("Ana"));

    let attachments = store
        .messages()
        .attachments(org.id, recording.message.id)
        .expect("lists the attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].name, "report.pdf");
    assert_eq!(attachments[0].mime, "application/pdf");
    assert_eq!(attachments[0].size_bytes, 1_024);
    assert_eq!(attachments[0].blob_path, "org/sha");
    assert_eq!(attachments[0].extraction_status, "skipped");
    assert_eq!(attachments[0].stored_at, None);
    assert_eq!(
        recording.message.attachments_json,
        serde_json::json!([attachments[0].id.to_string()]).to_string()
    );

    assert_eq!(recording.output.kind, "file");
    let payload: serde_json::Value =
        serde_json::from_str(&recording.output.content_json).expect("payload in JSON");
    assert_eq!(payload["blob_ref"], "org/sha");
    assert_eq!(payload["name"], "report.pdf");
    assert_eq!(payload["mime"], "application/pdf");
    assert_eq!(payload["size_bytes"], 1_024);
    assert_eq!(payload["sha256"], "a".repeat(64));
    assert_eq!(payload["caption"], "**[Ana]**");
    assert_eq!(payload["file_id"], attachments[0].id.to_string());

    assert!(recording.just_transferred);
    let conversation_read = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(conversation_read.status, ConversationStatus::Transferred);
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover'",
            ""
        ),
        1
    );
}

#[test]
fn redelivery_of_same_file_returns_duplicate_without_second_attachment_nor_output() {
    let scenario = Scenario::new("file-duplicate");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "file-dup");

    write_file(store, org.id, conversation.id, "$event:matrix-dev.local").expect("first");
    let second = write_file(store, org.id, conversation.id, "$event:matrix-dev.local")
        .expect("the second one does not fail");
    assert_eq!(second, HumanResponse::Duplicate);

    assert_eq!(
        count_rows(store, "SELECT count(*) FROM messages", ""),
        1,
        "only one message"
    );
    assert_eq!(
        count_rows(store, "SELECT count(*) FROM attachments", ""),
        1,
        "only one attachment"
    );
    assert_eq!(
        count_rows(store, "SELECT count(*) FROM outbox WHERE kind = 'file'", ""),
        1,
        "only one file item"
    );
}

#[test]
fn closed_conversation_writes_no_file_nor_attachment() {
    let scenario = Scenario::new("file-closed");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "file-closed");
    let version = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads")
        .version;
    store
        .conversations()
        .close_audited(org.id, conversation.id, version, "test".to_owned())
        .expect("closes");

    let result =
        write_file(store, org.id, conversation.id, "$event:matrix-dev.local").expect("responds");
    assert_eq!(result, HumanResponse::ConversationClosed);
    assert_eq!(count_rows(store, "SELECT count(*) FROM messages", ""), 0);
    assert_eq!(count_rows(store, "SELECT count(*) FROM attachments", ""), 0);
    assert_eq!(
        count_rows(store, "SELECT count(*) FROM outbox WHERE kind = 'file'", ""),
        0
    );
}

#[test]
fn closed_whatsapp_conversation_reopens_to_sender() {
    let scenario = Scenario::new("reopen");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation_on(store, "reopen", "whatsapp", "5511999999999");
    close_conversation(store, &org, &conversation);
    let case_before = store
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("reads the case")
        .expect("the case exists");
    assert_eq!(case_before.status, RecordStatus::Closed);
    let updated_before = event_count(
        store,
        org.id,
        conversation.id,
        poph_store::EVENT_CONVERSATION_UPDATED,
    );
    let created_before = event_count(
        store,
        org.id,
        conversation.id,
        poph_store::EVENT_MESSAGE_CREATED,
    );

    let outcome = write_message(
        store,
        org.id,
        conversation.id,
        "client-reopen",
        "I am back",
        "user:ana",
    )
    .expect("records");
    let HumanMessageOutcome::Stored(human) = outcome else {
        panic!("expected Stored, got {outcome:?}");
    };
    assert!(human.reopened, "this write reopened the conversation");
    assert!(
        !human.transferred,
        "the passage to transferred is the reopen"
    );
    assert_eq!(human.author_id, "user:ana");

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(later.version, 3, "close and reopen each add one version");
    let assignment = store
        .conversations()
        .assignments(org.id, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("the assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));

    let case_after = store
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("reads the case")
        .expect("the case exists");
    assert_eq!(case_after.status, RecordStatus::Open);
    assert_eq!(case_after.closed_at, None);
    assert_eq!(case_after.version, case_before.version + 1);

    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1 AND state = 'pending'",
            &conversation.id.to_string()
        ),
        1,
        "the sender reply waits in the outbox"
    );
    assert_eq!(
        event_count(
            store,
            org.id,
            conversation.id,
            poph_store::EVENT_CONVERSATION_UPDATED
        ),
        updated_before + 1,
        "exactly one conversation.updated"
    );
    assert_eq!(
        event_count(
            store,
            org.id,
            conversation.id,
            poph_store::EVENT_MESSAGE_CREATED
        ),
        created_before + 1,
        "exactly one message.created"
    );
    let payload: String = connection(store)
        .query_row(
            "SELECT payload FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'conversation.updated'
              ORDER BY seq DESC LIMIT 1",
            params![org.id.to_string(), conversation.id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the last conversation.updated payload");
    let payload: serde_json::Value = serde_json::from_str(&payload).expect("payload is JSON");
    assert_eq!(payload["status"], "transferred");
    assert_eq!(payload["assignee_id"], "user:ana");
    assert_eq!(audit_count(store, org.id, conversation.id, "reopen"), 1);
    assert_eq!(
        audit_count(store, org.id, conversation.id, "human_takeover"),
        1
    );
}

#[test]
fn matrix_response_on_closed_conversation_stays_closed() {
    let scenario = Scenario::new("matrix-closed");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "matrix-closed", "whatsapp", "5511999999999");
    close_conversation(store, &org, &conversation);

    let response =
        write(store, org.id, conversation.id, "$event-closed", "too late").expect("calls");
    assert_eq!(response, HumanResponse::ConversationClosed);
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts"),
        0
    );
    assert_eq!(audit_count(store, org.id, conversation.id, "reopen"), 0);
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Closed);
}

#[test]
fn repeated_client_message_id_does_not_reopen_again() {
    let scenario = Scenario::new("reopen-repeat");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "reopen-repeat", "whatsapp", "5511999999999");
    close_conversation(store, &org, &conversation);

    let first = write_message(
        store,
        org.id,
        conversation.id,
        "client-once",
        "hi",
        "user:ana",
    )
    .expect("records");
    let HumanMessageOutcome::Stored(human) = first else {
        panic!("expected Stored, got {first:?}");
    };
    assert!(human.reopened);
    let version_after_first = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads")
        .version;

    let repeated = write_message(
        store,
        org.id,
        conversation.id,
        "client-once",
        "hi",
        "user:ana",
    )
    .expect("repeats");
    let HumanMessageOutcome::Repeated(human) = repeated else {
        panic!("expected Repeated, got {repeated:?}");
    };
    assert!(!human.reopened, "a repetition does not reopen");
    assert_eq!(
        audit_count(store, org.id, conversation.id, "reopen"),
        1,
        "no second reopen audit"
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.version, version_after_first);
    assert_eq!(later.status, ConversationStatus::Transferred);
}

#[test]
fn human_file_on_closed_whatsapp_conversation_reopens_to_sender() {
    let scenario = Scenario::new("file-reopen");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "file-reopen", "whatsapp", "5511999999999");
    close_conversation(store, &org, &conversation);

    let outcome = store
        .messages()
        .record_human_file(
            org.id,
            conversation.id,
            NewHumanFile {
                client_message_id: "client-file-reopen",
                author_id: "user:ana",
                author_name: "Ana",
                caption: "report",
                file: NewAttachmentFile {
                    name: "report.pdf",
                    mime: "application/pdf",
                    size_bytes: 1_024,
                    sha256: &"b".repeat(64),
                    blob_path: "org/sha-b",
                    extracted_text: None,
                    extraction_status: "skipped",
                },
                stored_at: None,
            },
            None,
        )
        .expect("records");
    let HumanMessageOutcome::Stored(human) = outcome else {
        panic!("expected Stored, got {outcome:?}");
    };
    assert!(human.reopened, "the file write reopened the conversation");
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.status, ConversationStatus::Transferred);
    let assignment = store
        .conversations()
        .assignments(org.id, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("the assignment row");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));
    assert_eq!(
        count_rows(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1 AND state = 'pending'",
            &conversation.id.to_string()
        ),
        1
    );
    assert_eq!(
        count_rows(store, "SELECT count(*) FROM attachments", ""),
        1,
        "the attachment is stored with the reopening file"
    );
    assert_eq!(audit_count(store, org.id, conversation.id, "reopen"), 1);
}

fn flag_after_first_message(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    personal_owner: Option<&str>,
) {
    connection(store)
        .execute(
            "UPDATE conversations
                SET status = 'transferred', assignee_id = 'user:ana', assigned_at = 1,
                    assistant_after_first_message = 1, personal_owner_id = ?3
              WHERE org_id = ?1 AND id = ?2",
            params![org.to_string(), conversation.to_string(), personal_owner],
        )
        .expect("flags the conversation");
}

fn assignment_of(store: &Store, org: OrgId, conversation: ConversationId) -> Option<String> {
    store
        .conversations()
        .assignments(org, &[conversation])
        .expect("reads the assignment")
        .remove(&conversation)
        .expect("the assignment row")
        .assignee_id
}

fn conversation_events(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    kind: &str,
) -> Vec<String> {
    let conn = connection(store);
    let mut statement = conn
        .prepare(
            "SELECT payload FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3
              ORDER BY seq",
        )
        .expect("prepares the event query");
    let rows = statement
        .query_map(
            params![org.to_string(), conversation.to_string(), kind],
            |row| row.get(0),
        )
        .expect("queries the events");
    rows.collect::<rusqlite::Result<Vec<String>>>()
        .expect("collects the events")
}

#[test]
fn first_human_message_returns_to_assistant_and_clears_the_option() {
    let scenario = Scenario::new("return-assistant");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "return-assistant", "whatsapp", "5511999990101");
    flag_after_first_message(store, org.id, conversation.id, None);

    let outcome = write_message(
        store,
        org.id,
        conversation.id,
        "first-message",
        "hello customer",
        "user:ana",
    )
    .expect("records the first human message");
    let HumanMessageOutcome::Stored(human) = outcome else {
        panic!("expected Stored, got {outcome:?}");
    };
    assert!(!human.transferred, "the human was already in charge");
    assert!(!human.reopened);

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Open);
    assert_eq!(assignment_of(store, org.id, conversation.id), None);
    assert!(!later.assistant_after_first_message);
    assert_eq!(later.version, 2, "the handback changes the version");
    let assignment = store
        .conversations()
        .assignments(org.id, &[conversation.id])
        .expect("reads the assignment")
        .remove(&conversation.id)
        .expect("the assignment row");
    assert_eq!(assignment.assigned_at, None);

    let detail: String = connection(store)
        .query_row(
            "SELECT detail_json FROM audit_log
              WHERE action = 'human_takeover' AND entity_id = ?1",
            [conversation.id.to_string()],
            |row| row.get(0),
        )
        .expect("reads the audit detail");
    let detail: serde_json::Value = serde_json::from_str(&detail).expect("detail json");
    assert_eq!(detail["returned_to_assistant"], true);

    let updated = conversation_events(store, org.id, conversation.id, "conversation.updated");
    let last: serde_json::Value =
        serde_json::from_str(updated.last().expect("updated event")).expect("event payload");
    assert_eq!(last["status"], "open");
    assert_eq!(last["assignee_id"], serde_json::Value::Null);
    let assignment_events =
        conversation_events(store, org.id, conversation.id, "assignment.changed");
    assert_eq!(assignment_events.len(), 1);
    let assignment_event: serde_json::Value =
        serde_json::from_str(&assignment_events[0]).expect("assignment payload");
    assert_eq!(assignment_event["status"], "open");
    assert_eq!(assignment_event["assignee_id"], serde_json::Value::Null);
    assert_eq!(assignment_event["previous_assignee_id"], "user:ana");
}

#[test]
fn second_human_message_takes_over_again_after_the_handback() {
    let scenario = Scenario::new("second-takeover");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "second-takeover", "whatsapp", "5511999990102");
    flag_after_first_message(store, org.id, conversation.id, None);

    write_message(
        store,
        org.id,
        conversation.id,
        "first-message",
        "hello customer",
        "user:ana",
    )
    .expect("records the first human message");
    let after_first = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(after_first.status, ConversationStatus::Open);

    let second = write_message(
        store,
        org.id,
        conversation.id,
        "second-message",
        "one more detail",
        "user:ana",
    )
    .expect("records the second human message");
    let HumanMessageOutcome::Stored(second) = second else {
        panic!("expected Stored, got {second:?}");
    };
    assert!(second.transferred, "the second message takes over again");
    let after_second = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(after_second.status, ConversationStatus::Transferred);
    assert_eq!(
        assignment_of(store, org.id, conversation.id).as_deref(),
        Some("user:ana")
    );
    assert!(!after_second.assistant_after_first_message);
    assert_eq!(after_second.version, after_first.version + 1);
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts the messages"),
        2
    );
}

#[test]
fn repeated_first_human_message_does_not_return_twice() {
    let scenario = Scenario::new("repeat-return");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "repeat-return", "whatsapp", "5511999990103");
    flag_after_first_message(store, org.id, conversation.id, None);

    write_message(
        store,
        org.id,
        conversation.id,
        "first-message",
        "hello customer",
        "user:ana",
    )
    .expect("records the first human message");
    let after_first = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    let updated_before =
        conversation_events(store, org.id, conversation.id, "conversation.updated").len();

    let repeated = write_message(
        store,
        org.id,
        conversation.id,
        "first-message",
        "hello customer",
        "user:ana",
    )
    .expect("repeats the first human message");
    assert!(matches!(repeated, HumanMessageOutcome::Repeated(_)));

    let after_repeat = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(after_repeat.status, ConversationStatus::Open);
    assert_eq!(assignment_of(store, org.id, conversation.id), None);
    assert_eq!(after_repeat.version, after_first.version);
    assert_eq!(
        conversation_events(store, org.id, conversation.id, "conversation.updated").len(),
        updated_before,
        "the repetition does not publish another update"
    );
    assert_eq!(
        conversation_events(store, org.id, conversation.id, "assignment.changed").len(),
        1
    );
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts the messages"),
        1
    );
    assert_eq!(
        audit_count(store, org.id, conversation.id, "human_takeover"),
        1
    );
}

#[test]
fn personal_conversation_never_returns_to_the_assistant() {
    let scenario = Scenario::new("personal-return");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "personal-return", "whatsapp", "5511999990104");
    flag_after_first_message(store, org.id, conversation.id, Some("user:ana"));

    write_message(
        store,
        org.id,
        conversation.id,
        "personal-message",
        "still mine",
        "user:ana",
    )
    .expect("records the personal message");

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(
        assignment_of(store, org.id, conversation.id).as_deref(),
        Some("user:ana")
    );
    assert!(!later.assistant_after_first_message);
    assert_eq!(
        later.version, 1,
        "the personal conversation does not change hands"
    );
    assert!(conversation_events(store, org.id, conversation.id, "assignment.changed").is_empty());
}

#[test]
fn inactive_assistant_before_send_keeps_the_conversation_with_the_human() {
    let scenario = Scenario::new("inactive-assistant");
    let store = scenario.store();
    let (org, conversation) =
        org_and_conversation_on(store, "inactive-assistant", "whatsapp", "5511999990105");
    flag_after_first_message(store, org.id, conversation.id, None);
    let agent = store
        .agents()
        .get(org.id, conversation.agent_id)
        .expect("reads the agent");
    store
        .agents()
        .update(
            org.id,
            agent.id,
            agent.version,
            poph_store::AgentChange {
                status: Some(poph_store::Status::Inactive),
                ..Default::default()
            },
        )
        .expect("deactivates the assistant");

    write_message(
        store,
        org.id,
        conversation.id,
        "inactive-message",
        "the assistant was turned off",
        "user:ana",
    )
    .expect("records the human message");

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Transferred);
    assert_eq!(
        assignment_of(store, org.id, conversation.id).as_deref(),
        Some("user:ana")
    );
    assert!(!later.assistant_after_first_message);
    assert_eq!(
        later.version, 1,
        "the conversation does not return to an inactive assistant"
    );
    assert!(conversation_events(store, org.id, conversation.id, "assignment.changed").is_empty());
}

#[test]
fn matrix_human_response_returns_the_conversation_to_the_assistant() {
    let scenario = Scenario::new("matrix-return");
    let store = scenario.store();
    let (org, conversation) = org_and_conversation(store, "matrix-return");
    flag_after_first_message(store, org.id, conversation.id, None);

    let outcome = write(
        store,
        org.id,
        conversation.id,
        "$event-return",
        "first reply",
    )
    .expect("records the matrix response");
    assert!(matches!(outcome, HumanResponse::Stored(_)));

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, ConversationStatus::Open);
    assert_eq!(assignment_of(store, org.id, conversation.id), None);
    assert!(!later.assistant_after_first_message);
}
