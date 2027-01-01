use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::backup::{ImportTarget, OrgSnapshot};
use poph_store::backup_document::encode;
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Direction, HumanMessageOutcome, InboundReply, LIMIT_REPLY_PAGE_THUMBNAIL_BYTES,
    LIMIT_REPLY_TEXT_CHARS, LIMIT_REPLY_THUMBNAIL_BYTES, Message, MessageReply, NewAgent,
    NewAttachmentFile, NewChannelAttachment, NewConversation, NewDeviceMessage, NewHumanFile,
    NewHumanMessage, NewMessage, NewOrg, NewOutboxItem, Origin, REPLY_CONFLICT_ENTITY,
    REPLY_NOT_SUPPORTED_REASON, ReplyAuthorKind, ReplyDelivery, ReplyKind, ReplyScope,
    ReplyThumbnail, Role, Store, StoreError, file_version,
};
use poph_types::{ConversationId, DomainError, IntegrationId, MessageId, OrgId};
use rusqlite::{Connection, params};
use serde_json::{Map, Value, json};

const PEER: &str = "5511000000000";
const PEER_B: &str = "5511000000001";
const OTHER_PEER: &str = "5511999990000";

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str, now: i64) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-replies-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(now));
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

struct Ready {
    org: OrgId,
    agent: poph_types::AgentId,
    integration: IntegrationId,
}

fn prepare(store: &Store, slug: &str) -> Ready {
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
                slug: format!("agent-{slug}"),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
        .id;
    let admin = store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration");
    let integration: IntegrationId = admin.id.parse().expect("integration id");
    Ready {
        org,
        agent,
        integration,
    }
}

fn conversation(store: &Store, ready: &Ready, peer: &str) -> poph_store::Conversation {
    store
        .conversations()
        .create(
            ready.org,
            NewConversation {
                agent_id: ready.agent,
                integration_id: Some(ready.integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn connection(store: &Store) -> Connection {
    let conn = Connection::open(store.harness_path()).expect("opens the raw connection");
    conn.busy_timeout(std::time::Duration::from_millis(2_000))
        .expect("sets busy timeout");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("enables foreign keys");
    conn
}

fn scalar(conn: &Connection, sql: &str, parameters: &[String]) -> i64 {
    conn.query_row(sql, rusqlite::params_from_iter(parameters.iter()), |row| {
        row.get::<_, i64>(0)
    })
    .expect("counts rows")
}

fn count(store: &Store, sql: &str, parameters: &[String]) -> i64 {
    let conn = connection(store);
    scalar(&conn, sql, parameters)
}

fn event_count(store: &Store, org: OrgId, conversation: ConversationId, kind: &str) -> i64 {
    count(
        store,
        "SELECT count(*) FROM org_events
          WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3",
        &[org.to_string(), conversation.to_string(), kind.to_owned()],
    )
}

fn event_count_org(store: &Store, org: OrgId, kind: &str) -> i64 {
    count(
        store,
        "SELECT count(*) FROM org_events WHERE org_id = ?1 AND kind = ?2",
        &[org.to_string(), kind.to_owned()],
    )
}

fn message(store: &Store, org: OrgId, conversation: ConversationId, text: &str) -> Message {
    store
        .messages()
        .write(
            org,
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
            },
        )
        .expect("writes the message")
}

fn outbound_message(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
) -> (Message, poph_store::OutboxItem) {
    let turn = store
        .turns()
        .start(org, conversation, None)
        .expect("starts the turn");
    store
        .messages()
        .write_with_output(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
            },
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": text }).to_string(),
            },
        )
        .expect("writes the outbound message")
}

fn message_with_image(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
) -> Message {
    store
        .messages()
        .write_with_attachments(
            org,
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
            },
            &[NewChannelAttachment {
                name: "photo.png".to_owned(),
                mime: "image/png".to_owned(),
                size_bytes: 128,
                sha256: "c".repeat(64),
                blob_path: format!("{org}/{}", "c".repeat(64)),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(store.now()),
            }],
        )
        .expect("writes the image message")
}

#[allow(clippy::too_many_arguments)]
fn attachment_message(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
    name: &str,
    mime: &str,
) -> Message {
    store
        .messages()
        .write_with_attachments(
            org,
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
            },
            &[NewChannelAttachment {
                name: name.to_owned(),
                mime: mime.to_owned(),
                size_bytes: 64,
                sha256: "9".repeat(64),
                blob_path: format!("{org}/{}", "9".repeat(64)),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(store.now()),
            }],
        )
        .expect("writes the attachment message")
}

fn configure_attachment(
    store: &Store,
    org: OrgId,
    message: MessageId,
    kind: &str,
    media_state: &str,
    dangerous: bool,
    extraction_reason: Option<&str>,
) {
    let conn = connection(store);
    conn.execute(
        "UPDATE attachments
            SET kind = ?3, media_state = ?4, dangerous = ?5, extraction_reason = ?6
          WHERE org_id = ?1 AND message_id = ?2",
        params![
            org.to_string(),
            message.to_string(),
            kind,
            media_state,
            i64::from(dangerous),
            extraction_reason
        ],
    )
    .expect("configures the attachment");
}

#[allow(clippy::too_many_arguments)]
fn insert_ref(
    store: &Store,
    org: OrgId,
    integration: IntegrationId,
    chat_key: &str,
    external_id: &str,
    conversation: ConversationId,
    message: MessageId,
    remote_jid: Option<&str>,
    from_me: bool,
    participant: Option<&str>,
    created_at: i64,
) {
    let conn = connection(store);
    conn.execute(
        "INSERT INTO message_channel_refs
            (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id,
             message_id, remote_jid, from_me, participant, part_seq, created_at)
         VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)",
        params![
            org.to_string(),
            integration.to_string(),
            chat_key,
            external_id,
            conversation.to_string(),
            message.to_string(),
            remote_jid,
            i64::from(from_me),
            participant,
            created_at
        ],
    )
    .expect("inserts the channel reference");
}

fn human_text(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    client_id: &str,
    text: &str,
    reply: Option<MessageId>,
) -> poph_store::error::TransitionOutcome<HumanMessageOutcome> {
    let sent = format!("**[Ana]**: {text}");
    store.messages().register_response_human_message(
        org,
        conversation,
        NewHumanMessage {
            client_message_id: client_id,
            raw_text: text,
            sent_text: &sent,
            author_id: "user:ana",
            author_name: "Ana",
            attachment_ids: &[],
        },
        reply,
    )
}

fn human_file(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    client_id: &str,
    sha: &str,
    caption: &str,
    reply: Option<MessageId>,
) -> poph_store::error::TransitionOutcome<HumanMessageOutcome> {
    store.messages().record_human_file(
        org,
        conversation,
        NewHumanFile {
            client_message_id: client_id,
            author_id: "user:ana",
            author_name: "Ana",
            caption,
            file: NewAttachmentFile {
                name: "report.pdf",
                mime: "application/pdf",
                size_bytes: 12,
                sha256: sha,
                blob_path: "org/blob",
                extracted_text: None,
                extraction_status: "skipped",
            },
            stored_at: Some(store.now()),
        },
        reply,
    )
}

fn inbound(
    external_id: &str,
    text: &str,
    kind: ReplyKind,
    thumbnail: Option<ReplyThumbnail>,
) -> InboundReply {
    InboundReply {
        external_id: external_id.to_owned(),
        peer: None,
        from_account: false,
        author_address: Some(PEER.to_owned()),
        author_name: Some("Contact".to_owned()),
        kind,
        text: text.to_owned(),
        duration_ms: None,
        file_name: None,
        mime: None,
        thumbnail,
        protected: false,
    }
}

fn jpeg_thumbnail(size: usize) -> ReplyThumbnail {
    let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
    bytes.resize(size.max(4), 0);
    ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: encode(&bytes),
    }
}

fn png_bytes(payload: usize) -> Vec<u8> {
    let mut bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    bytes.resize(payload.max(8), 0);
    bytes
}

fn webp_bytes(payload: usize) -> Vec<u8> {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.resize(payload.max(12), 0);
    bytes
}

fn assert_target_not_found<T: std::fmt::Debug>(outcome: poph_store::error::TransitionOutcome<T>) {
    match outcome {
        Err(error) if error.is_not_found() => {}
        other => panic!("expected reply target not found, got {other:?}"),
    }
}

fn assert_reply_not_supported<T: std::fmt::Debug>(
    outcome: poph_store::error::TransitionOutcome<T>,
) {
    match outcome {
        Err(StoreError::Domain(DomainError::Conflict { entity, reason, .. })) => {
            assert_eq!(entity, REPLY_CONFLICT_ENTITY);
            assert_eq!(reason, REPLY_NOT_SUPPORTED_REASON);
        }
        other => panic!("expected reply not supported, got {other:?}"),
    }
}

fn load_reply(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    message: MessageId,
) -> MessageReply {
    store
        .replies()
        .load_for_messages(org, conversation, &[message])
        .expect("loads the reply")
        .remove(&message)
        .expect("reply row exists")
}

#[test]
fn i1_isolation_refuses_other_org_and_other_conversation_without_writing() {
    let scenario = Scenario::new("i1", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i1");
    let other = prepare(store, "i1-other");
    let chat = conversation(store, &ready, PEER);
    let other_chat = conversation(store, &other, PEER);
    let other_target = message(store, other.org, other_chat.id, "other org message");
    let second_chat = conversation(store, &ready, PEER_B);
    let second_target = message(
        store,
        ready.org,
        second_chat.id,
        "other conversation message",
    );

    let before = (
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1",
            &[ready.org.to_string()],
        ),
        event_count_org(store, ready.org, "message.created"),
    );

    assert_target_not_found(human_text(
        store,
        ready.org,
        chat.id,
        "cross-org",
        "should not be stored",
        Some(other_target.id),
    ));
    assert_target_not_found(human_text(
        store,
        ready.org,
        chat.id,
        "cross-conversation",
        "should not be stored",
        Some(second_target.id),
    ));
    assert_target_not_found(human_file(
        store,
        ready.org,
        chat.id,
        "cross-file",
        &"d".repeat(64),
        "caption",
        Some(other_target.id),
    ));

    let after = (
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1",
            &[ready.org.to_string()],
        ),
        event_count_org(store, ready.org, "message.created"),
    );
    assert_eq!(before, after, "a refused target writes nothing");

    let first_internal = store
        .internal_chat()
        .create(
            ready.org,
            poph_store::NewInternalConversation {
                title: Some("First"),
                created_by: "user:ana",
                participant_ids: &["user:bob".to_owned()],
            },
        )
        .expect("creates first internal conversation");
    let second_internal = store
        .internal_chat()
        .create(
            ready.org,
            poph_store::NewInternalConversation {
                title: Some("Second"),
                created_by: "user:ana",
                participant_ids: &["user:bob".to_owned(), "user:carol".to_owned()],
            },
        )
        .expect("creates second internal conversation");
    let internal_target = store
        .internal_chat()
        .post(
            ready.org,
            second_internal.id,
            "user:ana",
            "Ana",
            "internal target",
            None,
        )
        .expect("posts the internal target");
    assert_target_not_found(store.internal_chat().post(
        ready.org,
        first_internal.id,
        "user:ana",
        "Ana",
        "should not be stored",
        Some(internal_target.id),
    ));
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[first_internal.id.to_string()],
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[internal_target.id.to_string()],
        ),
        0
    );
}

#[test]
fn i2_one_reply_per_message_is_guaranteed_by_the_primary_key() {
    let scenario = Scenario::new("i2", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i2");
    let chat = conversation(store, &ready, PEER);
    let target = message(store, ready.org, chat.id, "target");
    let reply_message = message(store, ready.org, chat.id, "reply");
    let resolved = store
        .replies()
        .resolve_target(ready.org, chat.id, target.id)
        .expect("resolves the target");
    store
        .replies()
        .insert_outbound(
            ready.org,
            chat.id,
            reply_message.id,
            &resolved,
            Some(ReplyDelivery::Pending),
        )
        .expect("inserts the reply");
    assert!(
        store
            .replies()
            .insert_outbound(
                ready.org,
                chat.id,
                reply_message.id,
                &resolved,
                Some(ReplyDelivery::Pending),
            )
            .is_err()
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[reply_message.id.to_string()],
        ),
        1
    );

    let inbound_message = message(store, ready.org, chat.id, "inbound reply");
    let first = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            inbound_message.id,
            inbound("EXT-DUP", "text", ReplyKind::Text, None),
        )
        .expect("inserts inbound reply");
    assert!(first.is_some());
    let second = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            inbound_message.id,
            inbound("EXT-DUP", "changed", ReplyKind::Text, None),
        )
        .expect("repeats inbound reply");
    assert!(second.is_none());
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[inbound_message.id.to_string()],
        ),
        1
    );
}

#[test]
fn i3_message_reply_and_outbox_commit_or_roll_back_together() {
    let scenario = Scenario::new("i3", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i3");
    let chat = conversation(store, &ready, PEER);
    let target = message(store, ready.org, chat.id, "target");

    let outcome = human_text(
        store,
        ready.org,
        chat.id,
        "client-ok",
        "with citation",
        Some(target.id),
    )
    .expect("stores the human message");
    let HumanMessageOutcome::Stored(human) = outcome else {
        panic!("expected stored, got {outcome:?}");
    };
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies
              WHERE org_id = ?1 AND message_id = ?2 AND quoted_message_id = ?3",
            &[
                ready.org.to_string(),
                human.message.id.to_string(),
                target.id.to_string(),
            ],
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM outbox WHERE message_id = ?1",
            &[human.message.id.to_string()],
        ),
        1
    );

    {
        let conn = connection(store);
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS fail_message_replies;
             CREATE TRIGGER fail_message_replies
             BEFORE INSERT ON message_replies
             BEGIN SELECT RAISE(ABORT, 'forced reply failure'); END;",
        )
        .expect("creates the failure trigger");
    }
    let before = (
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1",
            &[ready.org.to_string()],
        ),
        event_count_org(store, ready.org, "message.created"),
    );
    let failed = human_text(
        store,
        ready.org,
        chat.id,
        "client-fail",
        "must roll back",
        Some(target.id),
    );
    assert!(failed.is_err(), "the citation failure fails the send");
    let after = (
        count(
            store,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1",
            &[ready.org.to_string()],
        ),
        event_count_org(store, ready.org, "message.created"),
    );
    assert_eq!(before, after, "nothing from the failed send remains");
    {
        let conn = connection(store);
        conn.execute_batch("DROP TRIGGER fail_message_replies;")
            .expect("drops the trigger");
    }
    assert!(matches!(
        human_text(
            store,
            ready.org,
            chat.id,
            "client-fail",
            "must roll back",
            Some(target.id),
        )
        .expect("succeeds after the trigger is gone"),
        HumanMessageOutcome::Stored(_)
    ));
}

#[test]
fn i4_inbound_reply_failure_rolls_back_only_the_reply() {
    let scenario = Scenario::new("i4", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i4");
    let chat = conversation(store, &ready, PEER);
    let received = message(store, ready.org, chat.id, "the customer message");
    {
        let conn = connection(store);
        conn.execute_batch(
            "CREATE TRIGGER fail_inbound_reply
             BEFORE INSERT ON message_replies
             BEGIN SELECT RAISE(ABORT, 'forced reply failure'); END;",
        )
        .expect("creates the failure trigger");
    }
    let failed = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            received.id,
            inbound("EXT-I4", "quoted text", ReplyKind::Text, None),
        )
        .expect("the failure is isolated");
    assert!(failed.is_none());
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[received.id.to_string()],
        ),
        1,
        "the received message survives"
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[received.id.to_string()],
        ),
        0
    );
    {
        let conn = connection(store);
        conn.execute_batch("DROP TRIGGER fail_inbound_reply;")
            .expect("drops the trigger");
    }
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            received.id,
            inbound("EXT-I4", "quoted text", ReplyKind::Text, None),
        )
        .expect("stores the reply");
    assert!(stored.is_some());
    let bogus = MessageId::generate();
    let invalid = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            bogus,
            inbound("EXT-I4-B", "quoted text", ReplyKind::Text, None),
        )
        .expect("a missing message is isolated");
    assert!(invalid.is_none());
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[received.id.to_string()],
        ),
        1
    );
}

#[test]
fn i5_local_record_wins_when_linked_with_split_agent_exception() {
    let scenario = Scenario::new("i5", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i5");
    let chat = conversation(store, &ready, PEER);

    let human_original = match human_text(
        store,
        ready.org,
        chat.id,
        "original-human",
        "local human answer",
        None,
    )
    .expect("writes the original")
    {
        HumanMessageOutcome::Stored(human) => human.message,
        other => panic!("expected stored, got {other:?}"),
    };
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-HUMAN",
        chat.id,
        human_original.id,
        None,
        true,
        None,
        1_000,
    );
    let reply_message = message(store, ready.org, chat.id, "reply to human");
    let mut received = inbound("EXT-HUMAN", "forged words", ReplyKind::Text, None);
    received.from_account = true;
    received.author_name = Some("Forged".to_owned());
    received.author_address = Some("forged-address".to_owned());
    let stored = store
        .replies()
        .insert_inbound(ready.org, chat.id, reply_message.id, received)
        .expect("inserts linked reply")
        .expect("linked reply exists");
    assert_eq!(stored.scope, ReplyScope::Conversation);
    assert_eq!(stored.quoted_message_id, Some(human_original.id));
    assert_eq!(stored.summary.author_kind, ReplyAuthorKind::Member);
    assert_eq!(stored.summary.author_id.as_deref(), Some("user:ana"));
    assert_eq!(stored.summary.author_name.as_deref(), Some("Ana"));
    assert_eq!(stored.summary.text, "local human answer");
    assert_eq!(stored.summary.kind, ReplyKind::Text);

    let image_original = message_with_image(store, ready.org, chat.id, "local caption");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-IMAGE",
        chat.id,
        image_original.id,
        None,
        true,
        None,
        1_001,
    );
    let image_reply_message = message(store, ready.org, chat.id, "reply to image");
    let mut image_received = inbound("EXT-IMAGE", "forged caption", ReplyKind::Text, None);
    image_received.author_name = Some("Someone".to_owned());
    image_received.duration_ms = Some(99_999);
    let image_stored = store
        .replies()
        .insert_inbound(ready.org, chat.id, image_reply_message.id, image_received)
        .expect("inserts linked image reply")
        .expect("linked image reply exists");
    assert_eq!(image_stored.summary.kind, ReplyKind::Image);
    assert_eq!(image_stored.summary.text, "local caption");
    assert_eq!(image_stored.summary.file_name.as_deref(), Some("photo.png"));
    assert_eq!(image_stored.summary.mime.as_deref(), Some("image/png"));
    assert_eq!(image_stored.summary.author_kind, ReplyAuthorKind::Agent);

    let turn = store
        .turns()
        .start(ready.org, chat.id, Some(ready.agent))
        .expect("starts the split turn");
    let (agent_original, _) = store
        .messages()
        .write_with_output(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "first part\nsecond part".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
            },
            NewOutboxItem {
                conversation_id: chat.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": "first part" }).to_string(),
            },
        )
        .expect("writes the split agent message");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-SPLIT",
        chat.id,
        agent_original.id,
        None,
        true,
        None,
        1_002,
    );
    let split_reply_message = message(store, ready.org, chat.id, "reply to split");
    let split_stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            split_reply_message.id,
            inbound("EXT-SPLIT", "second part", ReplyKind::Text, None),
        )
        .expect("inserts split reply")
        .expect("split reply exists");
    assert_eq!(split_stored.summary.text, "second part");
    assert_eq!(split_stored.summary.author_kind, ReplyAuthorKind::Agent);

    let not_contained_message = message(store, ready.org, chat.id, "reply to split other");
    let not_contained = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            not_contained_message.id,
            inbound("EXT-SPLIT", "not in local", ReplyKind::Text, None),
        )
        .expect("inserts linked split reply")
        .expect("linked split reply exists");
    assert_eq!(not_contained.summary.text, "first part\nsecond part");
}

#[test]
fn i6_other_conversation_of_the_same_contact_is_chat_scope_including_late_link() {
    let scenario = Scenario::new("i6", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i6");
    let first_chat = conversation(store, &ready, PEER);
    let second_chat = conversation(store, &ready, PEER);
    let original = message(store, ready.org, first_chat.id, "local first conversation");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-OTHER-CHAT",
        first_chat.id,
        original.id,
        None,
        true,
        None,
        1_000,
    );
    let reply_message = message(store, ready.org, second_chat.id, "reply in second");
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            second_chat.id,
            reply_message.id,
            inbound("EXT-OTHER-CHAT", "received snippet", ReplyKind::Text, None),
        )
        .expect("inserts reply")
        .expect("reply exists");
    assert_eq!(stored.scope, ReplyScope::Chat);
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.summary.text, "received snippet");

    let late_original_chat = conversation(store, &ready, PEER_B);
    let late_reply_chat = conversation(store, &ready, PEER_B);
    let late_original = message(
        store,
        ready.org,
        late_original_chat.id,
        "local late original",
    );
    let late_reply_message = message(store, ready.org, late_reply_chat.id, "late reply");
    let pending = store
        .replies()
        .insert_inbound(
            ready.org,
            late_reply_chat.id,
            late_reply_message.id,
            inbound(
                "EXT-LATE-CHAT",
                "late received snippet",
                ReplyKind::Text,
                None,
            ),
        )
        .expect("inserts pending reply")
        .expect("pending reply exists");
    assert_eq!(pending.scope, ReplyScope::Conversation);
    assert_eq!(pending.quoted_message_id, None);
    assert_eq!(pending.summary.text, "late received snippet");
    let before_link = load_reply(store, ready.org, late_reply_chat.id, late_reply_message.id);
    assert_eq!(before_link.summary.text, "late received snippet");
    assert_eq!(before_link.summary.thumbnail, None);
    store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            PEER_B,
            "EXT-LATE-CHAT",
            late_original_chat.id,
            late_original.id,
        )
        .expect("links pending replies");
    let after = load_reply(store, ready.org, late_reply_chat.id, late_reply_message.id);
    assert_eq!(after.scope, ReplyScope::Chat);
    assert_eq!(after.quoted_message_id, None);
    assert_eq!(after.summary.text, "late received snippet");
}

#[test]
fn i7_whatsapp_elsewhere_conversation_never_links() {
    let scenario = Scenario::new("i7", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i7");
    let chat = conversation(store, &ready, PEER);
    let other_chat = conversation(store, &ready, OTHER_PEER);
    let reply_message = message(store, ready.org, chat.id, "reply elsewhere");
    let mut received = inbound("EXT-ELSEWHERE", "status snippet", ReplyKind::Text, None);
    received.peer = Some("status@broadcast".to_owned());
    let stored = store
        .replies()
        .insert_inbound(ready.org, chat.id, reply_message.id, received)
        .expect("inserts reply")
        .expect("reply exists");
    assert_eq!(stored.scope, ReplyScope::Elsewhere);
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.summary.text, "status snippet");
    let original = message(store, ready.org, other_chat.id, "local elsewhere original");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        "status@broadcast",
        "EXT-ELSEWHERE",
        other_chat.id,
        original.id,
        None,
        false,
        None,
        1_000,
    );
    store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            "status@broadcast",
            "EXT-ELSEWHERE",
            other_chat.id,
            original.id,
        )
        .expect("runs late link");
    let after = load_reply(store, ready.org, chat.id, reply_message.id);
    assert_eq!(after.scope, ReplyScope::Elsewhere);
    assert_eq!(after.quoted_message_id, None);
    assert_eq!(after.summary.text, "status snippet");
}

#[test]
fn i8_late_link_links_once_and_publishes_only_the_identifier() {
    let scenario = Scenario::new("i8", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i8");
    let chat = conversation(store, &ready, PEER);
    let reply_message = message(store, ready.org, chat.id, "reply before original");
    let pending = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            reply_message.id,
            inbound("EXT-ARRIVING", "early snippet", ReplyKind::Text, None),
        )
        .expect("inserts pending reply")
        .expect("pending reply exists");
    assert_eq!(pending.quoted_message_id, None);
    assert_eq!(event_count(store, ready.org, chat.id, "message.updated"), 0);

    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                peer: PEER.to_owned(),
                external_id: "EXT-ARRIVING".to_owned(),
                text: "original arrived".to_owned(),
                media: None,
                occurred_at: 1_000,
            },
        )
        .expect("receives the original");
    let original_id = received.message.id;
    let linked = load_reply(store, ready.org, chat.id, reply_message.id);
    assert_eq!(linked.quoted_message_id, Some(original_id));
    assert_eq!(linked.scope, ReplyScope::Conversation);
    assert_eq!(linked.summary.text, "original arrived");

    let events = count(
        store,
        "SELECT count(*) FROM org_events
          WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'message.updated'",
        &[ready.org.to_string(), chat.id.to_string()],
    );
    assert_eq!(events, 1);
    let conn = connection(store);
    let payload: String = conn
        .query_row(
            "SELECT payload FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'message.updated'
              ORDER BY seq DESC LIMIT 1",
            params![ready.org.to_string(), chat.id.to_string()],
            |row| row.get(0),
        )
        .expect("reads message.updated");
    let parsed: serde_json::Value = serde_json::from_str(&payload).expect("parses payload");
    let object = parsed.as_object().expect("payload object");
    assert_eq!(object.len(), 1);
    assert_eq!(
        object.get("message_id").and_then(serde_json::Value::as_str),
        Some(reply_message.id.to_string().as_str())
    );

    let repeated = store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            PEER,
            "EXT-ARRIVING",
            chat.id,
            original_id,
        )
        .expect("repeats late link");
    assert!(repeated.is_empty());
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'message.updated'",
            &[ready.org.to_string(), chat.id.to_string()],
        ),
        1,
        "repeating the link does not publish again"
    );
}

#[test]
fn i9_repetition_returns_existing_and_conflicts_on_other_citation() {
    let scenario = Scenario::new("i9", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i9");
    let chat = conversation(store, &ready, PEER);
    let first_target = message(store, ready.org, chat.id, "first target");
    let second_target = message(store, ready.org, chat.id, "second target");

    let first = human_text(
        store,
        ready.org,
        chat.id,
        "client-message",
        "hello",
        Some(first_target.id),
    )
    .expect("stores the first message");
    let HumanMessageOutcome::Stored(first_human) = first else {
        panic!("expected stored, got {first:?}");
    };
    let repeated = human_text(
        store,
        ready.org,
        chat.id,
        "client-message",
        "hello",
        Some(first_target.id),
    )
    .expect("repeats the message");
    let HumanMessageOutcome::Repeated(repeated_human) = repeated else {
        panic!("expected repeated, got {repeated:?}");
    };
    assert_eq!(repeated_human.message.id, first_human.message.id);
    assert_eq!(
        human_text(
            store,
            ready.org,
            chat.id,
            "client-message",
            "hello",
            Some(second_target.id),
        )
        .expect("calls"),
        HumanMessageOutcome::Conflict
    );
    assert_eq!(
        human_text(store, ready.org, chat.id, "client-message", "hello", None).expect("calls"),
        HumanMessageOutcome::Conflict
    );

    let plain = human_text(store, ready.org, chat.id, "client-plain", "plain", None)
        .expect("stores the plain message");
    assert!(matches!(plain, HumanMessageOutcome::Stored(_)));
    assert_eq!(
        human_text(
            store,
            ready.org,
            chat.id,
            "client-plain",
            "plain",
            Some(first_target.id),
        )
        .expect("calls"),
        HumanMessageOutcome::Conflict
    );
    assert!(matches!(
        human_text(store, ready.org, chat.id, "client-plain", "plain", None).expect("repeats"),
        HumanMessageOutcome::Repeated(_)
    ));

    let sha = "e".repeat(64);
    let file_first = human_file(
        store,
        ready.org,
        chat.id,
        "client-file",
        &sha,
        "caption",
        Some(first_target.id),
    )
    .expect("stores the file");
    assert!(matches!(file_first, HumanMessageOutcome::Stored(_)));
    assert!(matches!(
        human_file(
            store,
            ready.org,
            chat.id,
            "client-file",
            &sha,
            "caption",
            Some(first_target.id),
        )
        .expect("repeats the file"),
        HumanMessageOutcome::Repeated(_)
    ));
    assert_eq!(
        human_file(
            store,
            ready.org,
            chat.id,
            "client-file",
            &sha,
            "caption",
            Some(second_target.id),
        )
        .expect("calls"),
        HumanMessageOutcome::Conflict
    );
    assert_eq!(
        human_file(
            store,
            ready.org,
            chat.id,
            "client-file",
            &sha,
            "caption",
            None,
        )
        .expect("calls"),
        HumanMessageOutcome::Conflict
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE external_id = 'client-message'",
            &[],
        ),
        1
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE external_id = 'client-file'",
            &[],
        ),
        1
    );
}

#[test]
fn i10_non_citable_messages_are_refused_and_queued_ones_are_accepted() {
    let scenario = Scenario::new("i10", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i10");
    let chat = conversation(store, &ready, PEER);

    let system_message = store
        .messages()
        .write(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: Direction::Inbound,
                role: Role::System,
                origin: Origin::Agent,
                author_name: None,
                text: "system event".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the system message");
    assert_reply_not_supported(human_text(
        store,
        ready.org,
        chat.id,
        "system-cite",
        "no",
        Some(system_message.id),
    ));
    let tool_message = store
        .messages()
        .write(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: Direction::Outbound,
                role: Role::Tool,
                origin: Origin::Agent,
                author_name: None,
                text: "tool result".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the tool message");
    assert_reply_not_supported(human_text(
        store,
        ready.org,
        chat.id,
        "tool-cite",
        "no",
        Some(tool_message.id),
    ));

    let queued_message = outbound_message(store, ready.org, chat.id, "still queued").0;
    assert!(matches!(
        human_text(
            store,
            ready.org,
            chat.id,
            "queued-cite",
            "yes",
            Some(queued_message.id),
        )
        .expect("cites the queued message"),
        HumanMessageOutcome::Stored(_)
    ));

    let (failed_message, failed_outbox) = outbound_message(store, ready.org, chat.id, "failed");
    store
        .outbox()
        .fail_send(ready.org, failed_outbox.id, "permanent failure", true)
        .expect("marks the send as failed");
    assert_reply_not_supported(human_text(
        store,
        ready.org,
        chat.id,
        "failed-cite",
        "no",
        Some(failed_message.id),
    ));
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE external_id = 'failed-cite'",
            &[],
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1 AND message_id IN
                (SELECT id FROM messages WHERE external_id IN ('system-cite', 'tool-cite', 'failed-cite'))",
            &[ready.org.to_string()],
        ),
        0
    );

    let internal = store
        .internal_chat()
        .create(
            ready.org,
            poph_store::NewInternalConversation {
                title: Some("Team"),
                created_by: "user:ana",
                participant_ids: &["user:bob".to_owned()],
            },
        )
        .expect("creates internal conversation");
    let internal_target = store
        .internal_chat()
        .post(
            ready.org,
            internal.id,
            "user:ana",
            "Ana",
            "internal message",
            None,
        )
        .expect("posts internal target");
    let internal_reply = store
        .internal_chat()
        .post(
            ready.org,
            internal.id,
            "user:bob",
            "Bob",
            "internal reply",
            Some(internal_target.id),
        )
        .expect("posts internal reply");
    let reply = load_reply(store, ready.org, internal.id, internal_reply.id);
    assert_eq!(reply.quoted_message_id, Some(internal_target.id));
    assert_eq!(reply.delivery, None);
    assert_eq!(reply.summary.author_kind, ReplyAuthorKind::Member);
}

#[test]
fn i11_retention_clears_quote_summary_thumbnail_and_cascades_reply() {
    let scenario = Scenario::new("i11", 10_000);
    let store = scenario.store();
    let ready = prepare(store, "i11");
    let chat = conversation(store, &ready, PEER);
    let original = message_with_image(store, ready.org, chat.id, "original caption");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-RETENTION",
        chat.id,
        original.id,
        None,
        true,
        None,
        10_000,
    );
    scenario.set_now(20_000);
    let reply_message = message(store, ready.org, chat.id, "reply that survives");
    let thumbnail = ReplyThumbnail {
        mime: "image/png".to_owned(),
        data: encode(&png_bytes(64)),
    };
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            reply_message.id,
            inbound(
                "EXT-RETENTION",
                "received caption",
                ReplyKind::Image,
                Some(thumbnail),
            ),
        )
        .expect("inserts reply")
        .expect("reply exists");
    assert_eq!(stored.quoted_message_id, Some(original.id));
    assert!(stored.summary.thumbnail.is_some());
    assert_eq!(stored.summary.text, "original caption");

    let scan = store
        .retention()
        .scan_table(ready.org, 15_000, false)
        .expect("runs retention on the original");
    assert_eq!(scan.messages, 1);
    assert_eq!(scan.reply_thumbnails, 1);
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[original.id.to_string()],
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            &[ready.org.to_string()],
        ),
        0
    );
    let kept = load_reply(store, ready.org, chat.id, reply_message.id);
    assert_eq!(kept.quoted_message_id, None);
    assert_eq!(kept.summary.text, "original caption");
    assert!(kept.summary.thumbnail.is_none());
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE thumb_mime IS NOT NULL OR thumb_data IS NOT NULL",
            &[],
        ),
        0
    );
    assert!(
        !store
            .replies()
            .set_thumbnail(
                ready.org,
                reply_message.id,
                Some(ReplyThumbnail {
                    mime: "image/png".to_owned(),
                    data: encode(&png_bytes(64)),
                }),
            )
            .expect("late thumbnail is refused")
    );
    let after_thumbnail = load_reply(store, ready.org, chat.id, reply_message.id);
    assert!(after_thumbnail.summary.thumbnail.is_none());
    assert_eq!(after_thumbnail.quoted_message_id, None);

    let second = store
        .retention()
        .scan_table(ready.org, 25_000, false)
        .expect("runs retention on the reply");
    assert_eq!(second.messages, 1);
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[reply_message.id.to_string()],
        ),
        0
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE org_id = ?1",
            &[ready.org.to_string()]
        ),
        0
    );
}

#[test]
fn i12_backup_round_trip_preserves_replies_and_old_backup_imports() {
    let scenario = Scenario::new("i12", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i12");
    let chat = conversation(store, &ready, PEER);
    let original = message(store, ready.org, chat.id, "original");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-BACKUP",
        chat.id,
        original.id,
        None,
        true,
        None,
        1_000,
    );
    let reply_message = message(store, ready.org, chat.id, "reply");
    let thumbnail = ReplyThumbnail {
        mime: "image/webp".to_owned(),
        data: encode(&webp_bytes(48)),
    };
    let received = inbound(
        "EXT-BACKUP",
        "backup caption",
        ReplyKind::Image,
        Some(thumbnail),
    );
    let stored = store
        .replies()
        .insert_inbound(ready.org, chat.id, reply_message.id, received)
        .expect("inserts reply")
        .expect("reply exists");
    let snapshot = store.org_snapshot(ready.org, true).expect("snapshots");
    assert!(
        snapshot
            .tables
            .get("message_replies")
            .is_some_and(|rows| rows.len() == 1)
    );

    let destination = Scenario::new("i12-destination", 1_000);
    destination
        .store()
        .import_snapshot(snapshot.clone(), ImportTarget::Origin)
        .expect("imports the snapshot");
    let restored = destination.store();
    let restored_reply = load_reply(restored, ready.org, chat.id, reply_message.id);
    assert_eq!(restored_reply, stored);

    let mut old_snapshot = snapshot;
    old_snapshot.tables.remove("message_replies");
    let legacy = Scenario::new("i12-legacy", 1_000);
    legacy
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("imports a backup without message_replies");
    assert_eq!(
        count(
            legacy.store(),
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &[chat.id.to_string()],
        ),
        2
    );
    assert_eq!(
        count(legacy.store(), "SELECT count(*) FROM message_replies", &[]),
        0
    );
    assert!(
        !store
            .org_snapshot(ready.org, false)
            .expect("snapshots without conversations")
            .tables
            .contains_key("message_replies")
    );
}

#[test]
fn i13_limits_truncate_text_and_discard_invalid_thumbnails() {
    let scenario = Scenario::new("i13", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i13");
    let chat = conversation(store, &ready, PEER);
    let source_chat = conversation(store, &ready, PEER);
    let source_message = message(store, ready.org, source_chat.id, "limits source");

    let long_text = "😀好".repeat(400);
    let long_message = message(store, ready.org, chat.id, "long text message");
    let large_thumb = ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: encode(&{
            let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
            bytes.resize(LIMIT_REPLY_THUMBNAIL_BYTES + 1, 0);
            bytes
        }),
    };
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-LONG",
        source_chat.id,
        source_message.id,
        None,
        true,
        None,
        1_000,
    );
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            long_message.id,
            inbound("EXT-LONG", &long_text, ReplyKind::Text, Some(large_thumb)),
        )
        .expect("inserts long reply")
        .expect("long reply exists");
    let truncated: String = long_text.chars().take(LIMIT_REPLY_TEXT_CHARS).collect();
    assert_eq!(stored.summary.text, truncated);
    assert_eq!(stored.summary.text.chars().count(), LIMIT_REPLY_TEXT_CHARS);
    assert!(stored.summary.thumbnail.is_none());
    assert_eq!(stored.summary.kind, ReplyKind::Text);

    let bad_signature_message = message(store, ready.org, chat.id, "bad signature message");
    let bad_thumb = ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: encode(b"GIF89a-not-allowed"),
    };
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-BAD-THUMB",
        source_chat.id,
        source_message.id,
        None,
        true,
        None,
        1_000,
    );
    let bad_stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            bad_signature_message.id,
            inbound(
                "EXT-BAD-THUMB",
                "keep this summary",
                ReplyKind::Document,
                Some(bad_thumb),
            ),
        )
        .expect("inserts bad thumb reply")
        .expect("bad thumb reply exists");
    assert!(bad_stored.summary.thumbnail.is_none());
    assert_eq!(bad_stored.summary.text, "keep this summary");
    assert_eq!(bad_stored.summary.kind, ReplyKind::Document);

    let good_thumb_bytes = png_bytes(64);
    let good_thumb_message = message(store, ready.org, chat.id, "good thumb message");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-GOOD-THUMB",
        source_chat.id,
        source_message.id,
        None,
        true,
        None,
        1_000,
    );
    let good_stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            good_thumb_message.id,
            inbound(
                "EXT-GOOD-THUMB",
                "with thumbnail",
                ReplyKind::Image,
                Some(ReplyThumbnail {
                    mime: "image/jpeg".to_owned(),
                    data: encode(&good_thumb_bytes),
                }),
            ),
        )
        .expect("inserts good thumb reply")
        .expect("good thumb reply exists");
    let thumbnail = good_stored
        .summary
        .thumbnail
        .expect("keeps valid thumbnail");
    assert_eq!(thumbnail.mime, "image/png");
    assert_eq!(thumbnail.data, encode(&good_thumb_bytes));

    let thumb_target = message(store, ready.org, chat.id, "thumb target");
    let HumanMessageOutcome::Stored(thumb_reply) = human_text(
        store,
        ready.org,
        chat.id,
        "client-thumb",
        "thumb reply",
        Some(thumb_target.id),
    )
    .expect("stores reply with target") else {
        panic!("expected stored");
    };
    assert!(
        store
            .replies()
            .set_thumbnail(
                ready.org,
                thumb_reply.message.id,
                Some(ReplyThumbnail {
                    mime: "image/jpeg".to_owned(),
                    data: encode(&webp_bytes(40)),
                }),
            )
            .expect("sets webp")
    );
    let webp = load_reply(store, ready.org, chat.id, thumb_reply.message.id);
    assert_eq!(
        webp.summary.thumbnail.expect("webp thumbnail").mime,
        "image/webp"
    );
    assert!(
        !store
            .replies()
            .set_thumbnail(
                ready.org,
                thumb_reply.message.id,
                Some(ReplyThumbnail {
                    mime: "image/png".to_owned(),
                    data: encode(b"not-an-image"),
                }),
            )
            .expect("refuses bad signature")
    );
    let after_bad = load_reply(store, ready.org, chat.id, thumb_reply.message.id);
    assert!(after_bad.summary.thumbnail.is_none());
    assert_eq!(after_bad.summary.text, "thumb target");
    assert_eq!(after_bad.summary.kind, ReplyKind::Text);

    let long_target = message(store, ready.org, chat.id, &"a".repeat(700));
    let outbound = human_text(
        store,
        ready.org,
        chat.id,
        "client-truncated",
        "reply",
        Some(long_target.id),
    )
    .expect("stores outbound reply");
    let HumanMessageOutcome::Stored(outbound) = outbound else {
        panic!("expected stored, got {outbound:?}");
    };
    let outbound_reply = load_reply(store, ready.org, chat.id, outbound.message.id);
    assert_eq!(
        outbound_reply.summary.text,
        "a".repeat(LIMIT_REPLY_TEXT_CHARS)
    );
}

#[test]
fn i14_migration_45_to_46_only_creates_table_and_indexes_and_preserves_counts() {
    let folder =
        std::env::temp_dir().join(format!("poph-replies-migration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the folder");
    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("opens the database");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("enables foreign keys");
    let up_to_45: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 45)
        .collect();
    migrate(&conn, "harness.db", &path, &up_to_45, 1).expect("migrates to 45");
    assert_eq!(file_version(&path).expect("version"), Some(45));
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-old', 'Org', 'org-old', 1, 1)",
        [],
    )
    .expect("org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES ('agent-old', 'org-old', 'Bia', 'bia', 'p', 'm', 1, 1)",
        [],
    )
    .expect("agent");
    conn.execute(
        "INSERT INTO integrations (id, org_id, agent_id, kind, status, created_at, updated_at)
         VALUES ('integ-old', 'org-old', 'agent-old', 'whatsapp', 'active', 1, 1)",
        [],
    )
    .expect("integration");
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status,
             created_at, updated_at)
         VALUES ('conv-old', 'org-old', 'agent-old', 'integ-old', 'whatsapp', '5511', 'open', 1, 1)",
        [],
    )
    .expect("conversation");
    conn.execute(
        "INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, created_at)
         VALUES ('msg-old', 'org-old', 'conv-old', 'in', 'user', 'hello', 1)",
        [],
    )
    .expect("message");

    let table_names = |conn: &Connection| -> Vec<String> {
        let mut statement = conn
            .prepare(
                "SELECT name FROM sqlite_master
                  WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
                    AND name <> 'schema_migrations'
                  ORDER BY name",
            )
            .expect("prepares table list");
        statement
            .query_map([], |row| row.get(0))
            .expect("lists tables")
            .collect::<rusqlite::Result<Vec<String>>>()
            .expect("collects tables")
    };
    let counts = |conn: &Connection, names: &[String]| -> Vec<(String, i64)> {
        names
            .iter()
            .map(|name| {
                let total = scalar(conn, &format!("SELECT count(*) FROM {name}"), &[]);
                (name.clone(), total)
            })
            .collect()
    };
    let schema_rows = |conn: &Connection| -> Vec<(String, String, Option<String>)> {
        let mut statement = conn
            .prepare(
                "SELECT type, name, sql FROM sqlite_master
                  WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
            )
            .expect("prepares schema list");
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("lists schema")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("collects schema")
    };
    let before_tables = table_names(&conn);
    let before_counts = counts(&conn, &before_tables);
    let before_schema = schema_rows(&conn);

    let up_to_46: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 46)
        .collect();
    let report = migrate(&conn, "harness.db", &path, &up_to_46, 2).expect("migrates");
    assert_eq!(report.version_before, 45);
    assert_eq!(report.version_after, 46);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].version, 46);
    assert_eq!(report.applied[0].name, "0046_message_replies");
    assert_eq!(file_version(&path).expect("version"), Some(46));

    let after_tables = table_names(&conn);
    let after_counts = counts(&conn, &after_tables);
    let after_existing: Vec<(String, i64)> = after_counts
        .iter()
        .filter(|(name, _)| before_tables.contains(name))
        .cloned()
        .collect();
    assert_eq!(before_counts, after_existing);
    let after_schema = schema_rows(&conn);
    let new_objects: Vec<&(String, String, Option<String>)> = after_schema
        .iter()
        .filter(|row| !before_schema.contains(row))
        .collect();
    let mut new_names: Vec<String> = new_objects
        .iter()
        .map(|(kind, name, _)| format!("{kind}:{name}"))
        .collect();
    new_names.sort();
    assert_eq!(
        new_names,
        vec![
            "index:ix_message_replies_pending".to_owned(),
            "index:ix_message_replies_quoted".to_owned(),
            "table:message_replies".to_owned(),
        ]
    );
    assert_eq!(
        scalar(&conn, "SELECT count(*) FROM message_replies", &[]),
        0
    );
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    drop(conn);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn load_for_messages_limits_thumbnails_to_one_mebibyte_from_newest_to_oldest() {
    let scenario = Scenario::new("page-thumbnails", 100_000);
    let store = scenario.store();
    let ready = prepare(store, "page-thumbnails");
    let chat = conversation(store, &ready, PEER);
    let source_chat = conversation(store, &ready, PEER);
    let source_message = message(store, ready.org, source_chat.id, "source target");
    let thumbnail = jpeg_thumbnail(LIMIT_REPLY_THUMBNAIL_BYTES);
    let encoded_size = thumbnail.data.len();
    let fitting = LIMIT_REPLY_PAGE_THUMBNAIL_BYTES / encoded_size;
    let total_messages = fitting + 7;
    let mut ids = Vec::with_capacity(total_messages);
    for index in 0..total_messages {
        scenario.set_now(100_000 + index as i64);
        let external = format!("EXT-PAGE-{index}");
        insert_ref(
            store,
            ready.org,
            ready.integration,
            PEER,
            &external,
            source_chat.id,
            source_message.id,
            None,
            true,
            None,
            100_000 + index as i64,
        );
        let message_id = message(store, ready.org, chat.id, "reply message").id;
        store
            .replies()
            .insert_inbound(
                ready.org,
                chat.id,
                message_id,
                inbound(
                    &external,
                    "quoted text",
                    ReplyKind::Image,
                    Some(thumbnail.clone()),
                ),
            )
            .expect("inserts reply")
            .expect("reply exists");
        ids.push(message_id);
    }
    let replies = store
        .replies()
        .load_for_messages(ready.org, chat.id, &ids)
        .expect("loads the page");
    assert_eq!(replies.len(), total_messages);
    let newest_with_thumbnail = ids
        .iter()
        .rev()
        .take(fitting)
        .filter(|id| {
            replies
                .get(*id)
                .is_some_and(|reply| reply.summary.thumbnail.is_some())
        })
        .count();
    assert_eq!(newest_with_thumbnail, fitting);
    let older_without_thumbnail = ids
        .iter()
        .take(total_messages - fitting)
        .filter(|id| {
            replies
                .get(*id)
                .is_some_and(|reply| reply.summary.thumbnail.is_none())
        })
        .count();
    assert_eq!(older_without_thumbnail, total_messages - fitting);
}

#[test]
fn mark_delivery_updates_and_publishes_message_updated_once() {
    let scenario = Scenario::new("mark-delivery", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "mark-delivery");
    let chat = conversation(store, &ready, PEER);
    let target = message(store, ready.org, chat.id, "target");
    let HumanMessageOutcome::Stored(human) = human_text(
        store,
        ready.org,
        chat.id,
        "client-delivery",
        "reply",
        Some(target.id),
    )
    .expect("stores the reply") else {
        panic!("expected stored");
    };
    let before = event_count(store, ready.org, chat.id, "message.updated");
    assert!(
        store
            .replies()
            .mark_delivery(ready.org, human.message.id, ReplyDelivery::Sent)
            .expect("marks sent")
    );
    assert_eq!(
        load_reply(store, ready.org, chat.id, human.message.id).delivery,
        Some(ReplyDelivery::Sent)
    );
    assert_eq!(
        event_count(store, ready.org, chat.id, "message.updated"),
        before + 1
    );
    assert!(
        !store
            .replies()
            .mark_delivery(ready.org, human.message.id, ReplyDelivery::Sent)
            .expect("repeats sent")
    );
    assert_eq!(
        event_count(store, ready.org, chat.id, "message.updated"),
        before + 1
    );
    assert!(
        store
            .replies()
            .mark_delivery(ready.org, human.message.id, ReplyDelivery::Skipped)
            .expect("marks skipped")
    );
    assert_eq!(
        event_count(store, ready.org, chat.id, "message.updated"),
        before + 2
    );
}

#[test]
fn outbound_reference_resolves_address_and_sent_text_at_send_time() {
    let scenario = Scenario::new("outbound-ref", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "outbound-ref");
    let chat = conversation(store, &ready, PEER);
    let customer_target = message(store, ready.org, chat.id, "customer original");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-CUSTOMER",
        chat.id,
        customer_target.id,
        Some("5511000000000@s.whatsapp.net"),
        false,
        None,
        1_000,
    );
    let HumanMessageOutcome::Stored(human_reply) = human_text(
        store,
        ready.org,
        chat.id,
        "reply-customer",
        "answer",
        Some(customer_target.id),
    )
    .expect("stores reply") else {
        panic!("expected stored");
    };
    let reference = store
        .replies()
        .outbound_reference(ready.org, human_reply.message.id)
        .expect("resolves reference")
        .expect("reference exists");
    assert_eq!(reference.quoted_message_id, customer_target.id);
    assert_eq!(reference.external_id, "EXT-CUSTOMER");
    assert_eq!(reference.chat_address, "5511000000000@s.whatsapp.net");
    assert_eq!(reference.author_address.as_deref(), Some(PEER));
    assert!(!reference.from_account);
    assert_eq!(reference.summary.text, "customer original");

    let HumanMessageOutcome::Stored(human_original) = human_text(
        store,
        ready.org,
        chat.id,
        "original-human",
        "sent answer",
        None,
    )
    .expect("stores original") else {
        panic!("expected stored");
    };
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-HUMAN-REF",
        chat.id,
        human_original.message.id,
        None,
        true,
        None,
        1_001,
    );
    let HumanMessageOutcome::Stored(human_reply_two) = human_text(
        store,
        ready.org,
        chat.id,
        "reply-human",
        "answer two",
        Some(human_original.message.id),
    )
    .expect("stores reply two") else {
        panic!("expected stored");
    };
    let human_reference = store
        .replies()
        .outbound_reference(ready.org, human_reply_two.message.id)
        .expect("resolves reference")
        .expect("reference exists");
    assert!(human_reference.from_account);
    assert!(human_reference.author_address.is_none());
    assert_eq!(human_reference.summary.text, "**[Ana]**: sent answer");

    let pending_target = outbound_message(store, ready.org, chat.id, "not sent yet").0;
    let HumanMessageOutcome::Stored(pending_reply) = human_text(
        store,
        ready.org,
        chat.id,
        "reply-pending",
        "waiting",
        Some(pending_target.id),
    )
    .expect("stores reply to pending") else {
        panic!("expected stored");
    };
    assert!(
        store
            .replies()
            .outbound_reference(ready.org, pending_reply.message.id)
            .expect("checks reference")
            .is_none()
    );
}

#[test]
fn i4_late_link_failure_preserves_received_original_and_reference() {
    let scenario = Scenario::new("i4-late-link", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i4-late-link");
    let chat = conversation(store, &ready, PEER);
    let reply_message = message(store, ready.org, chat.id, "reply waiting");
    let pending = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            reply_message.id,
            inbound("EXT-LATE-I4", "early snippet", ReplyKind::Text, None),
        )
        .expect("inserts pending reply")
        .expect("pending reply exists");
    assert_eq!(pending.quoted_message_id, None);
    {
        let conn = connection(store);
        conn.execute_batch(
            "CREATE TRIGGER fail_late_link
             BEFORE UPDATE ON message_replies
             BEGIN SELECT RAISE(ABORT, 'forced late link failure'); END;",
        )
        .expect("creates the failure trigger");
    }
    let received = store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                peer: PEER.to_owned(),
                external_id: "EXT-LATE-I4".to_owned(),
                text: "original survives".to_owned(),
                media: None,
                occurred_at: 1_000,
            },
        )
        .expect("receives the original");
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[received.message.id.to_string()],
        ),
        1,
        "the received original stays"
    );
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'EXT-LATE-I4'",
            &[],
        ),
        1,
        "the received reference stays"
    );
    let after_failure = load_reply(store, ready.org, chat.id, reply_message.id);
    assert_eq!(after_failure.quoted_message_id, None);
    assert_eq!(
        event_count(store, ready.org, chat.id, "message.updated"),
        0,
        "the rolled back late link publishes nothing"
    );
    {
        let conn = connection(store);
        conn.execute_batch("DROP TRIGGER fail_late_link;")
            .expect("drops the failure trigger");
    }
    let linked = store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            PEER,
            "EXT-LATE-I4",
            chat.id,
            received.message.id,
        )
        .expect("links after the failure is gone");
    assert_eq!(linked, vec![reply_message.id]);
    let after_link = load_reply(store, ready.org, chat.id, reply_message.id);
    assert_eq!(after_link.quoted_message_id, Some(received.message.id));
    assert_eq!(event_count(store, ready.org, chat.id, "message.updated"), 1);
}

#[test]
fn i5_linked_summary_applies_local_effective_kind_protection_and_preview_rules() {
    struct MediaCase {
        suffix: &'static str,
        name: &'static str,
        mime: &'static str,
        stored_kind: &'static str,
        media_state: &'static str,
        dangerous: bool,
        extraction_reason: Option<&'static str>,
        kind: ReplyKind,
        protected: bool,
        thumbnail: bool,
    }
    let cases = [
        MediaCase {
            suffix: "document-image",
            name: "photo.jpg",
            mime: "image/jpeg",
            stored_kind: "document",
            media_state: "ready",
            dangerous: false,
            extraction_reason: None,
            kind: ReplyKind::Image,
            protected: false,
            thumbnail: true,
        },
        MediaCase {
            suffix: "password-pdf",
            name: "secret.pdf",
            mime: "application/pdf",
            stored_kind: "document",
            media_state: "ready",
            dangerous: false,
            extraction_reason: Some("password"),
            kind: ReplyKind::Document,
            protected: true,
            thumbnail: false,
        },
        MediaCase {
            suffix: "failed-image",
            name: "failed.jpg",
            mime: "image/jpeg",
            stored_kind: "image",
            media_state: "failed",
            dangerous: false,
            extraction_reason: None,
            kind: ReplyKind::Image,
            protected: false,
            thumbnail: false,
        },
        MediaCase {
            suffix: "pending-image",
            name: "pending.jpg",
            mime: "image/jpeg",
            stored_kind: "image",
            media_state: "pending",
            dangerous: false,
            extraction_reason: None,
            kind: ReplyKind::Image,
            protected: false,
            thumbnail: false,
        },
        MediaCase {
            suffix: "dangerous-image",
            name: "dangerous.jpg",
            mime: "image/jpeg",
            stored_kind: "image",
            media_state: "ready",
            dangerous: true,
            extraction_reason: None,
            kind: ReplyKind::Image,
            protected: false,
            thumbnail: false,
        },
        MediaCase {
            suffix: "dangerous-reason-image",
            name: "dangerous-reason.jpg",
            mime: "image/jpeg",
            stored_kind: "image",
            media_state: "ready",
            dangerous: false,
            extraction_reason: Some("dangerous"),
            kind: ReplyKind::Image,
            protected: false,
            thumbnail: false,
        },
    ];
    let scenario = Scenario::new("i5-media", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i5-media");
    let chat = conversation(store, &ready, PEER);
    for case in cases {
        let immediate_external = format!("EXT-IMM-{}", case.suffix);
        let immediate_original = attachment_message(
            store,
            ready.org,
            chat.id,
            "local caption",
            case.name,
            case.mime,
        );
        configure_attachment(
            store,
            ready.org,
            immediate_original.id,
            case.stored_kind,
            case.media_state,
            case.dangerous,
            case.extraction_reason,
        );
        insert_ref(
            store,
            ready.org,
            ready.integration,
            PEER,
            &immediate_external,
            chat.id,
            immediate_original.id,
            None,
            true,
            None,
            1_000,
        );
        let immediate_reply = message(store, ready.org, chat.id, "reply to media");
        let stored = store
            .replies()
            .insert_inbound(
                ready.org,
                chat.id,
                immediate_reply.id,
                inbound(
                    &immediate_external,
                    "forged caption",
                    ReplyKind::Text,
                    Some(jpeg_thumbnail(256)),
                ),
            )
            .expect("inserts linked reply")
            .expect("linked reply exists");
        assert_eq!(
            stored.summary.kind, case.kind,
            "immediate kind {}",
            case.suffix
        );
        assert_eq!(
            stored.summary.protected, case.protected,
            "immediate protection {}",
            case.suffix
        );
        assert_eq!(
            stored.summary.thumbnail.is_some(),
            case.thumbnail,
            "immediate thumbnail {}",
            case.suffix
        );

        let late_external = format!("EXT-LATE-{}", case.suffix);
        let late_reply = message(store, ready.org, chat.id, "late reply to media");
        let pending = store
            .replies()
            .insert_inbound(
                ready.org,
                chat.id,
                late_reply.id,
                inbound(
                    &late_external,
                    "late forged caption",
                    ReplyKind::Text,
                    Some(jpeg_thumbnail(256)),
                ),
            )
            .expect("inserts pending reply")
            .expect("pending reply exists");
        assert_eq!(pending.quoted_message_id, None);
        let late_original = attachment_message(
            store,
            ready.org,
            chat.id,
            "late local caption",
            case.name,
            case.mime,
        );
        configure_attachment(
            store,
            ready.org,
            late_original.id,
            case.stored_kind,
            case.media_state,
            case.dangerous,
            case.extraction_reason,
        );
        store
            .replies()
            .link_pending(
                ready.org,
                ready.integration,
                PEER,
                &late_external,
                chat.id,
                late_original.id,
            )
            .expect("links late media reply");
        let linked = load_reply(store, ready.org, chat.id, late_reply.id);
        assert_eq!(linked.summary.kind, case.kind, "late kind {}", case.suffix);
        assert_eq!(
            linked.summary.protected, case.protected,
            "late protection {}",
            case.suffix
        );
        assert_eq!(
            linked.summary.thumbnail.is_some(),
            case.thumbnail,
            "late thumbnail {}",
            case.suffix
        );
        assert_eq!(linked.quoted_message_id, Some(late_original.id));
    }
}

#[test]
fn i9_repetition_compares_existing_rows_before_eligibility_and_distinguishes_null_target() {
    let scenario = Scenario::new("i9-eligibility", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i9-eligibility");
    let chat = conversation(store, &ready, PEER);
    let (queued_text, queued_text_outbox) =
        outbound_message(store, ready.org, chat.id, "queued text");
    let HumanMessageOutcome::Stored(stored_text) = human_text(
        store,
        ready.org,
        chat.id,
        "repeat-text-eligible",
        "same text",
        Some(queued_text.id),
    )
    .expect("stores the text reply") else {
        panic!("expected stored");
    };
    store
        .outbox()
        .fail_send(ready.org, queued_text_outbox.id, "permanent failure", true)
        .expect("fails the queued target");
    let repeated_text = human_text(
        store,
        ready.org,
        chat.id,
        "repeat-text-eligible",
        "same text",
        Some(queued_text.id),
    )
    .expect("repeats before eligibility");
    let HumanMessageOutcome::Repeated(repeated_text) = repeated_text else {
        panic!("expected repeated text, got {repeated_text:?}");
    };
    assert_eq!(repeated_text.message.id, stored_text.message.id);

    let (queued_file, queued_file_outbox) =
        outbound_message(store, ready.org, chat.id, "queued file");
    let file_sha = "b".repeat(64);
    let HumanMessageOutcome::Stored(stored_file) = human_file(
        store,
        ready.org,
        chat.id,
        "repeat-file-eligible",
        &file_sha,
        "caption",
        Some(queued_file.id),
    )
    .expect("stores the file reply") else {
        panic!("expected stored file");
    };
    store
        .outbox()
        .fail_send(ready.org, queued_file_outbox.id, "permanent failure", true)
        .expect("fails the queued file target");
    let repeated_file = human_file(
        store,
        ready.org,
        chat.id,
        "repeat-file-eligible",
        &file_sha,
        "caption",
        Some(queued_file.id),
    )
    .expect("repeats the file before eligibility");
    let HumanMessageOutcome::Repeated(repeated_file) = repeated_file else {
        panic!("expected repeated file, got {repeated_file:?}");
    };
    assert_eq!(repeated_file.message.id, stored_file.message.id);

    let text_scenario = Scenario::new("i9-retention-text", 10_000);
    let text_store = text_scenario.store();
    let ready_text = prepare(text_store, "i9-retention-text");
    let text_chat = conversation(text_store, &ready_text, PEER);
    let old_text_target = message(text_store, ready_text.org, text_chat.id, "old text target");
    text_scenario.set_now(20_000);
    let HumanMessageOutcome::Stored(retained_text) = human_text(
        text_store,
        ready_text.org,
        text_chat.id,
        "retained-text",
        "stored answer",
        Some(old_text_target.id),
    )
    .expect("stores the retained text reply") else {
        panic!("expected stored retained text");
    };
    let text_scan = text_store
        .retention()
        .scan_table(ready_text.org, 15_000, false)
        .expect("runs retention on the text target");
    assert_eq!(text_scan.messages, 1);
    let kept_text = load_reply(
        text_store,
        ready_text.org,
        text_chat.id,
        retained_text.message.id,
    );
    assert_eq!(kept_text.quoted_message_id, None);
    assert_eq!(
        human_text(
            text_store,
            ready_text.org,
            text_chat.id,
            "retained-text",
            "stored answer",
            None,
        )
        .expect("calls after retention"),
        HumanMessageOutcome::Conflict
    );
    assert_eq!(
        human_text(
            text_store,
            ready_text.org,
            text_chat.id,
            "retained-text",
            "stored answer",
            Some(old_text_target.id),
        )
        .expect("calls after retention with target"),
        HumanMessageOutcome::Conflict
    );

    let file_scenario = Scenario::new("i9-retention-file", 10_000);
    let file_store = file_scenario.store();
    let ready_file = prepare(file_store, "i9-retention-file");
    let file_chat = conversation(file_store, &ready_file, PEER);
    let old_file_target = message(file_store, ready_file.org, file_chat.id, "old file target");
    file_scenario.set_now(20_000);
    let retained_sha = "c".repeat(64);
    let HumanMessageOutcome::Stored(retained_file) = human_file(
        file_store,
        ready_file.org,
        file_chat.id,
        "retained-file",
        &retained_sha,
        "retained caption",
        Some(old_file_target.id),
    )
    .expect("stores the retained file reply") else {
        panic!("expected stored retained file");
    };
    let file_scan = file_store
        .retention()
        .scan_table(ready_file.org, 15_000, false)
        .expect("runs retention on the file target");
    assert_eq!(file_scan.messages, 1);
    let kept_file = load_reply(
        file_store,
        ready_file.org,
        file_chat.id,
        retained_file.message.id,
    );
    assert_eq!(kept_file.quoted_message_id, None);
    assert_eq!(
        human_file(
            file_store,
            ready_file.org,
            file_chat.id,
            "retained-file",
            &retained_sha,
            "retained caption",
            None,
        )
        .expect("calls file after retention"),
        HumanMessageOutcome::Conflict
    );
    assert_eq!(
        human_file(
            file_store,
            ready_file.org,
            file_chat.id,
            "retained-file",
            &retained_sha,
            "retained caption",
            Some(old_file_target.id),
        )
        .expect("calls file after retention with target"),
        HumanMessageOutcome::Conflict
    );
}

#[test]
fn i10_standalone_insert_outbound_revalidates_target_summary_and_eligibility() {
    let scenario = Scenario::new("i10-standalone", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i10-standalone");
    let chat = conversation(store, &ready, PEER);
    let target = message(store, ready.org, chat.id, "local source");
    let mut resolved = store
        .replies()
        .resolve_target(ready.org, chat.id, target.id)
        .expect("resolves the target");
    resolved.summary.text = "tampered text".to_owned();
    resolved.summary.kind = ReplyKind::Document;
    resolved.summary.author_name = Some("Forged".to_owned());
    let reply_holder = message(store, ready.org, chat.id, "reply holder");
    let stored = store
        .replies()
        .insert_outbound(
            ready.org,
            chat.id,
            reply_holder.id,
            &resolved,
            Some(ReplyDelivery::Pending),
        )
        .expect("inserts the outbound reply");
    assert_eq!(stored.summary.text, "local source");
    assert_eq!(stored.summary.kind, ReplyKind::Text);
    assert_eq!(stored.summary.author_kind, ReplyAuthorKind::Contact);
    assert_eq!(stored.summary.author_name, None);
    assert_eq!(stored.quoted_message_id, Some(target.id));

    let (queued, queued_outbox) = outbound_message(store, ready.org, chat.id, "queued target");
    let resolved_pending = store
        .replies()
        .resolve_target(ready.org, chat.id, queued.id)
        .expect("resolves the queued target");
    store
        .outbox()
        .fail_send(ready.org, queued_outbox.id, "permanent failure", true)
        .expect("fails the queued target");
    let second_holder = message(store, ready.org, chat.id, "second reply holder");
    assert_reply_not_supported(store.replies().insert_outbound(
        ready.org,
        chat.id,
        second_holder.id,
        &resolved_pending,
        Some(ReplyDelivery::Pending),
    ));
    assert_eq!(
        count(
            store,
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[second_holder.id.to_string()],
        ),
        0
    );
}

#[test]
fn backup_import_validates_reply_ownership_scope_and_limits_and_rolls_back() {
    let scenario = Scenario::new("backup-validation", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "backup-validation");
    let chat = conversation(store, &ready, PEER);
    let other_chat = conversation(store, &ready, PEER_B);
    let target = message(store, ready.org, chat.id, "target");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-BACKUP-VALID",
        chat.id,
        target.id,
        None,
        true,
        None,
        1_000,
    );
    let reply_message = message(store, ready.org, chat.id, "reply");
    let other_message = message(store, ready.org, other_chat.id, "other conversation");
    let thumbnail = ReplyThumbnail {
        mime: "image/png".to_owned(),
        data: encode(&png_bytes(32)),
    };
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            chat.id,
            reply_message.id,
            inbound(
                "EXT-BACKUP-VALID",
                "snippet",
                ReplyKind::Image,
                Some(thumbnail),
            ),
        )
        .expect("inserts reply")
        .expect("reply exists");
    assert_eq!(stored.quoted_message_id, Some(target.id));
    let snapshot = store.org_snapshot(ready.org, true).expect("snapshots");
    fn reply_row_mut(snapshot: &mut OrgSnapshot) -> &mut Map<String, Value> {
        snapshot
            .tables
            .get_mut("message_replies")
            .expect("reply table")
            .first_mut()
            .expect("reply row")
            .as_object_mut()
            .expect("reply object")
    }
    fn rejected(base: &OrgSnapshot, label: &str, mutate: impl FnOnce(&mut Map<String, Value>)) {
        let mut corrupted = base.clone();
        mutate(reply_row_mut(&mut corrupted));
        let destination = Scenario::new(label, 1_000);
        let outcome = destination
            .store()
            .import_snapshot(corrupted, ImportTarget::Origin);
        assert!(outcome.is_err(), "expected rejection for {label}");
        assert_eq!(
            count(destination.store(), "SELECT count(*) FROM orgs", &[]),
            0,
            "rollback keeps no org for {label}"
        );
        assert_eq!(
            count(destination.store(), "SELECT count(*) FROM messages", &[]),
            0,
            "rollback keeps no messages for {label}"
        );
        assert_eq!(
            count(
                destination.store(),
                "SELECT count(*) FROM message_replies",
                &[]
            ),
            0,
            "rollback keeps no replies for {label}"
        );
    }
    rejected(&snapshot, "quoted-other-conversation", |row| {
        row.insert(
            "quoted_message_id".to_owned(),
            Value::String(other_message.id.to_string()),
        );
    });
    rejected(&snapshot, "own-other-conversation", |row| {
        row.insert(
            "message_id".to_owned(),
            Value::String(other_message.id.to_string()),
        );
    });
    rejected(&snapshot, "chat-scope-with-target", |row| {
        row.insert("scope".to_owned(), Value::String("chat".to_owned()));
    });
    rejected(&snapshot, "elsewhere-scope-with-target", |row| {
        row.insert("scope".to_owned(), Value::String("elsewhere".to_owned()));
    });
    rejected(&snapshot, "reply-text-too-long", |row| {
        row.insert(
            "text".to_owned(),
            Value::String("a".repeat(LIMIT_REPLY_TEXT_CHARS + 1)),
        );
    });
    rejected(&snapshot, "bad-thumbnail-signature", |row| {
        row.insert(
            "thumb_mime".to_owned(),
            Value::String("image/jpeg".to_owned()),
        );
        row.insert(
            "thumb_data".to_owned(),
            Value::String(encode(b"GIF89a-not-allowed")),
        );
    });
    rejected(&snapshot, "oversized-thumbnail", |row| {
        let mut bytes = vec![0xFF, 0xD8, 0xFF, 0xE0];
        bytes.resize(LIMIT_REPLY_THUMBNAIL_BYTES + 1, 0);
        row.insert(
            "thumb_mime".to_owned(),
            Value::String("image/jpeg".to_owned()),
        );
        row.insert("thumb_data".to_owned(), Value::String(encode(&bytes)));
    });
    rejected(&snapshot, "incomplete-thumbnail", |row| {
        row.insert(
            "thumb_mime".to_owned(),
            Value::String("image/png".to_owned()),
        );
        row.insert("thumb_data".to_owned(), Value::Null);
    });
    rejected(&snapshot, "mismatched-thumbnail-mime", |row| {
        row.insert(
            "thumb_mime".to_owned(),
            Value::String("image/jpeg".to_owned()),
        );
    });
    rejected(&snapshot, "unknown-scope", |row| {
        row.insert("scope".to_owned(), Value::String("other".to_owned()));
    });
    rejected(&snapshot, "unknown-kind", |row| {
        row.insert("kind".to_owned(), Value::String("bogus".to_owned()));
    });
    rejected(&snapshot, "negative-duration", |row| {
        row.insert("duration_ms".to_owned(), json!(-1));
    });
    rejected(&snapshot, "invalid-protected", |row| {
        row.insert("protected".to_owned(), json!(2));
    });

    let destination = Scenario::new("backup-cross-org", 1_000);
    let destination_store = destination.store();
    let destination_ready = prepare(destination_store, "dest-b");
    let destination_chat = conversation(destination_store, &destination_ready, PEER);
    let foreign = message(
        destination_store,
        destination_ready.org,
        destination_chat.id,
        "foreign message",
    );
    let mut corrupted = snapshot.clone();
    reply_row_mut(&mut corrupted).insert(
        "quoted_message_id".to_owned(),
        Value::String(foreign.id.to_string()),
    );
    assert!(
        destination_store
            .import_snapshot(corrupted, ImportTarget::Origin)
            .is_err()
    );
    assert_eq!(
        count(destination_store, "SELECT count(*) FROM orgs", &[]),
        1,
        "the failed cross-org import rolls back the created org"
    );
    assert_eq!(
        count(
            destination_store,
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[foreign.id.to_string()],
        ),
        1
    );
    assert_eq!(
        count(
            destination_store,
            "SELECT count(*) FROM message_replies",
            &[]
        ),
        0
    );
    let mut own_foreign = snapshot.clone();
    reply_row_mut(&mut own_foreign).insert(
        "message_id".to_owned(),
        Value::String(foreign.id.to_string()),
    );
    assert!(
        destination_store
            .import_snapshot(own_foreign, ImportTarget::Origin)
            .is_err()
    );
    assert_eq!(
        count(destination_store, "SELECT count(*) FROM orgs", &[]),
        1
    );
    assert_eq!(
        count(
            destination_store,
            "SELECT count(*) FROM message_replies",
            &[]
        ),
        0
    );

    let mut pending = snapshot;
    let pending_row = reply_row_mut(&mut pending);
    pending_row.insert("quoted_message_id".to_owned(), Value::Null);
    pending_row.insert("scope".to_owned(), Value::String("conversation".to_owned()));
    let pending_destination = Scenario::new("backup-pending-valid", 1_000);
    pending_destination
        .store()
        .import_snapshot(pending, ImportTarget::Origin)
        .expect("imports a valid pending conversation-scope reply");
    assert_eq!(
        count(
            pending_destination.store(),
            "SELECT count(*) FROM message_replies WHERE quoted_message_id IS NULL",
            &[]
        ),
        1
    );
}

fn snapshot_row_mut<'a>(
    snapshot: &'a mut OrgSnapshot,
    table: &str,
    id_column: &str,
    id: &str,
) -> &'a mut Map<String, Value> {
    snapshot
        .tables
        .get_mut(table)
        .expect("snapshot table")
        .iter_mut()
        .find(|row| row.get(id_column).and_then(Value::as_str) == Some(id))
        .expect("snapshot row")
        .as_object_mut()
        .expect("snapshot row object")
}

fn first_reply_row_mut(snapshot: &mut OrgSnapshot) -> &mut Map<String, Value> {
    snapshot
        .tables
        .get_mut("message_replies")
        .expect("reply table")
        .first_mut()
        .expect("reply row")
        .as_object_mut()
        .expect("reply row object")
}

fn linked_reply_snapshot() -> (
    Scenario,
    Ready,
    ConversationId,
    ConversationId,
    MessageId,
    MessageId,
) {
    let scenario = Scenario::new("round3-source", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "round3-source");
    let chat = conversation(store, &ready, PEER);
    let other_chat = conversation(store, &ready, PEER_B);
    let target = message(store, ready.org, chat.id, "quoted target");
    let HumanMessageOutcome::Stored(reply) = human_text(
        store,
        ready.org,
        chat.id,
        "round3-reply",
        "local reply",
        Some(target.id),
    )
    .expect("stores the linked reply") else {
        panic!("expected stored linked reply");
    };
    let thumbnail = ReplyThumbnail {
        mime: "image/png".to_owned(),
        data: encode(&png_bytes(48)),
    };
    assert!(
        store
            .replies()
            .set_thumbnail(ready.org, reply.message.id, Some(thumbnail))
            .expect("sets the thumbnail")
    );
    assert!(
        store
            .replies()
            .mark_delivery(ready.org, reply.message.id, ReplyDelivery::Sent)
            .expect("marks delivery sent")
    );
    (
        scenario,
        ready,
        chat.id,
        other_chat.id,
        target.id,
        reply.message.id,
    )
}

#[test]
fn round3_backup_reply_row_is_completed_and_revalidated_at_end_of_import() {
    let (source_scenario, ready, chat, other_chat, target, reply) = linked_reply_snapshot();
    let source_store = source_scenario.store();
    let base_snapshot = source_store
        .org_snapshot(ready.org, true)
        .expect("snapshots the source");

    let destination = Scenario::new("round3-update", 1_000);
    destination
        .store()
        .import_snapshot(base_snapshot.clone(), ImportTarget::Origin)
        .expect("imports the initial linked reply");
    let initial = load_reply(destination.store(), ready.org, chat, reply);
    assert_eq!(initial.quoted_message_id, Some(target));
    assert_eq!(initial.scope, ReplyScope::Conversation);
    assert!(initial.summary.thumbnail.is_some());
    assert_eq!(initial.delivery, Some(ReplyDelivery::Sent));

    let mut changed = base_snapshot.clone();
    {
        let row = first_reply_row_mut(&mut changed);
        row.insert("scope".to_owned(), Value::String("chat".to_owned()));
        for column in [
            "quoted_message_id",
            "integration_id",
            "chat_key",
            "quoted_external_id",
            "author_id",
            "author_name",
            "duration_ms",
            "file_name",
            "mime",
            "thumb_mime",
            "thumb_data",
            "delivery",
        ] {
            row.remove(column);
        }
    }
    destination
        .store()
        .import_snapshot(changed, ImportTarget::Origin)
        .expect("reimports the completed row");
    let updated = load_reply(destination.store(), ready.org, chat, reply);
    assert_eq!(updated.scope, ReplyScope::Chat);
    assert_eq!(updated.quoted_message_id, None);
    assert_eq!(updated.integration_id, None);
    assert_eq!(updated.chat_key, None);
    assert_eq!(updated.quoted_external_id, None);
    assert!(updated.summary.thumbnail.is_none());
    assert_eq!(updated.delivery, None);
    assert_eq!(updated.summary.text, "quoted target");
    assert_eq!(
        count(
            destination.store(),
            "SELECT count(*) FROM messages WHERE id = ?1",
            &[target.to_string()],
        ),
        1
    );

    let duplicate = Scenario::new("round3-duplicate", 1_000);
    let mut duplicated = base_snapshot.clone();
    let mut second_row = duplicated.tables["message_replies"][0].clone();
    {
        let row = second_row.as_object_mut().expect("second row object");
        row.insert("scope".to_owned(), Value::String("chat".to_owned()));
        row.remove("quoted_message_id");
        row.remove("thumb_mime");
        row.remove("thumb_data");
        row.remove("delivery");
    }
    duplicated
        .tables
        .get_mut("message_replies")
        .expect("reply table")
        .push(second_row);
    duplicate
        .store()
        .import_snapshot(duplicated, ImportTarget::Origin)
        .expect("imports a snapshot with a duplicate reply row");
    assert_eq!(
        count(
            duplicate.store(),
            "SELECT count(*) FROM message_replies WHERE message_id = ?1",
            &[reply.to_string()],
        ),
        1
    );
    let duplicated_reply = load_reply(duplicate.store(), ready.org, chat, reply);
    assert_eq!(duplicated_reply.scope, ReplyScope::Chat);
    assert_eq!(duplicated_reply.quoted_message_id, None);
    assert!(duplicated_reply.summary.thumbnail.is_none());
    assert_eq!(duplicated_reply.delivery, None);

    let mut missing_created_at = base_snapshot.clone();
    first_reply_row_mut(&mut missing_created_at).remove("created_at");
    let missing_destination = Scenario::new("round3-missing-created-at", 1_000);
    assert!(
        missing_destination
            .store()
            .import_snapshot(missing_created_at, ImportTarget::Origin)
            .is_err()
    );
    assert_eq!(
        count(
            missing_destination.store(),
            "SELECT count(*) FROM orgs",
            &[]
        ),
        0
    );
    assert_eq!(
        count(
            missing_destination.store(),
            "SELECT count(*) FROM message_replies",
            &[]
        ),
        0
    );

    let moved_conversation = Scenario::new("round3-move-conversation", 1_000);
    moved_conversation
        .store()
        .import_snapshot(base_snapshot.clone(), ImportTarget::Origin)
        .expect("imports before moving");
    let mut moved = base_snapshot.clone();
    {
        let message_row = snapshot_row_mut(&mut moved, "messages", "id", &reply.to_string());
        message_row.insert(
            "conversation_id".to_owned(),
            Value::String(other_chat.to_string()),
        );
        let reply_row = first_reply_row_mut(&mut moved);
        reply_row.insert(
            "conversation_id".to_owned(),
            Value::String(other_chat.to_string()),
        );
        reply_row.insert("scope".to_owned(), Value::String("conversation".to_owned()));
        reply_row.remove("quoted_message_id");
    }
    moved_conversation
        .store()
        .import_snapshot(moved, ImportTarget::Origin)
        .expect("moves reply and message with cleared quoted key");
    let moved_reply = load_reply(moved_conversation.store(), ready.org, other_chat, reply);
    assert_eq!(moved_reply.conversation_id, other_chat);
    assert_eq!(moved_reply.quoted_message_id, None);
    assert_eq!(moved_reply.scope, ReplyScope::Conversation);
    let moved_message: String = connection(moved_conversation.store())
        .query_row(
            "SELECT conversation_id FROM messages WHERE id = ?1",
            params![reply.to_string()],
            |row| row.get(0),
        )
        .expect("reads moved message");
    assert_eq!(moved_message, other_chat.to_string());

    let moved_org = Scenario::new("round3-move-org", 1_000);
    let destination_org = moved_org
        .store()
        .orgs()
        .create(NewOrg {
            name: "Destination org".to_owned(),
            slug: "round3-dest-org".to_owned(),
            config_json: String::new(),
        })
        .expect("creates destination org")
        .id;
    let mut org_snapshot = base_snapshot.clone();
    {
        let reply_row = first_reply_row_mut(&mut org_snapshot);
        reply_row.insert("scope".to_owned(), Value::String("conversation".to_owned()));
        reply_row.remove("quoted_message_id");
    }
    moved_org
        .store()
        .import_snapshot(org_snapshot, ImportTarget::Existing(destination_org))
        .expect("imports cleared reply under another org");
    let org_reply = load_reply(moved_org.store(), destination_org, chat, reply);
    assert_eq!(org_reply.quoted_message_id, None);
    assert_eq!(org_reply.scope, ReplyScope::Conversation);
}

#[test]
fn round3_backup_moved_message_without_reply_row_rolls_back_and_old_backup_imports() {
    let (source_scenario, ready, chat, other_chat, target, reply) = linked_reply_snapshot();
    let base_snapshot = source_scenario
        .store()
        .org_snapshot(ready.org, true)
        .expect("snapshots the source");
    let destination = Scenario::new("round3-moved-message", 1_000);
    destination
        .store()
        .import_snapshot(base_snapshot.clone(), ImportTarget::Origin)
        .expect("imports the base snapshot");
    let before = load_reply(destination.store(), ready.org, chat, reply);

    let mut moved_quoted = base_snapshot.clone();
    moved_quoted.tables.remove("message_replies");
    snapshot_row_mut(&mut moved_quoted, "messages", "id", &target.to_string()).insert(
        "conversation_id".to_owned(),
        Value::String(other_chat.to_string()),
    );
    snapshot_row_mut(
        &mut moved_quoted,
        "conversations",
        "id",
        &other_chat.to_string(),
    )
    .insert(
        "summary".to_owned(),
        Value::String("changed summary".to_owned()),
    );
    assert!(
        destination
            .store()
            .import_snapshot(moved_quoted, ImportTarget::Origin)
            .is_err()
    );
    let target_after: String = connection(destination.store())
        .query_row(
            "SELECT conversation_id FROM messages WHERE id = ?1",
            params![target.to_string()],
            |row| row.get(0),
        )
        .expect("reads target conversation");
    assert_eq!(
        target_after,
        chat.to_string(),
        "the moved target rolls back"
    );
    let summary_after: Option<String> = connection(destination.store())
        .query_row(
            "SELECT summary FROM conversations WHERE id = ?1",
            params![other_chat.to_string()],
            |row| row.get(0),
        )
        .expect("reads summary");
    assert_eq!(summary_after, None, "the whole import rolls back");
    assert_eq!(
        load_reply(destination.store(), ready.org, chat, reply),
        before
    );

    let mut moved_own = base_snapshot.clone();
    moved_own.tables.remove("message_replies");
    snapshot_row_mut(&mut moved_own, "messages", "id", &reply.to_string()).insert(
        "conversation_id".to_owned(),
        Value::String(other_chat.to_string()),
    );
    assert!(
        destination
            .store()
            .import_snapshot(moved_own, ImportTarget::Origin)
            .is_err()
    );
    let reply_after: String = connection(destination.store())
        .query_row(
            "SELECT conversation_id FROM messages WHERE id = ?1",
            params![reply.to_string()],
            |row| row.get(0),
        )
        .expect("reads reply message conversation");
    assert_eq!(
        reply_after,
        chat.to_string(),
        "the moved reply message rolls back"
    );
    assert_eq!(
        load_reply(destination.store(), ready.org, chat, reply),
        before
    );

    let legacy = Scenario::new("round3-legacy", 1_000);
    let mut legacy_snapshot = base_snapshot;
    legacy_snapshot.tables.remove("message_replies");
    legacy
        .store()
        .import_snapshot(legacy_snapshot, ImportTarget::Origin)
        .expect("imports a previous backup without the reply table");
    assert_eq!(
        count(legacy.store(), "SELECT count(*) FROM message_replies", &[]),
        0
    );
    assert_eq!(
        count(legacy.store(), "SELECT count(*) FROM messages", &[]),
        2
    );
}

#[test]
fn i15_personal_quote_in_another_conversation_omits_text_including_late_link() {
    let scenario = Scenario::new("i15", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i15");
    let personal_chat = conversation(store, &ready, PEER);
    connection(store)
        .execute(
            "UPDATE conversations SET personal_owner_id = 'user:ana'
              WHERE org_id = ?1 AND id = ?2",
            params![ready.org.to_string(), personal_chat.id.to_string()],
        )
        .expect("marks the conversation as personal");
    let company_chat = conversation(store, &ready, PEER);
    let original = message(store, ready.org, personal_chat.id, "personal secret");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        PEER,
        "EXT-PERSONAL-LINKED",
        personal_chat.id,
        original.id,
        None,
        true,
        None,
        1_000,
    );
    let same_chat_message = message(store, ready.org, personal_chat.id, "reply in personal");
    let same_chat = store
        .replies()
        .insert_inbound(
            ready.org,
            personal_chat.id,
            same_chat_message.id,
            inbound("EXT-PERSONAL-LINKED", "wire snippet", ReplyKind::Text, None),
        )
        .expect("inserts the same conversation reply")
        .expect("same conversation reply exists");
    assert_eq!(same_chat.summary.text, "personal secret");
    assert_eq!(same_chat.scope, ReplyScope::Conversation);

    let reply_message = message(store, ready.org, company_chat.id, "reply in company");
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            company_chat.id,
            reply_message.id,
            inbound(
                "EXT-PERSONAL-LINKED",
                "wire snippet from personal",
                ReplyKind::Text,
                None,
            ),
        )
        .expect("inserts the cross conversation reply")
        .expect("cross conversation reply exists");
    assert_eq!(stored.scope, ReplyScope::Chat);
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.summary.text, "");

    let late_original = message(store, ready.org, personal_chat.id, "late personal secret");
    let late_reply_message = message(store, ready.org, company_chat.id, "late reply");
    let pending = store
        .replies()
        .insert_inbound(
            ready.org,
            company_chat.id,
            late_reply_message.id,
            inbound(
                "EXT-PERSONAL-LATE",
                "late wire snippet",
                ReplyKind::Text,
                Some(jpeg_thumbnail(64)),
            ),
        )
        .expect("inserts the pending reply")
        .expect("pending reply exists");
    assert_eq!(pending.summary.text, "late wire snippet");
    assert!(pending.summary.thumbnail.is_some());
    let before_link = load_reply(store, ready.org, company_chat.id, late_reply_message.id);
    assert_eq!(before_link.summary.text, "late wire snippet");
    assert!(before_link.summary.thumbnail.is_some());
    store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            PEER,
            "EXT-PERSONAL-LATE",
            personal_chat.id,
            late_original.id,
        )
        .expect("links the pending reply");
    let after = load_reply(store, ready.org, company_chat.id, late_reply_message.id);
    assert_eq!(after.scope, ReplyScope::Chat);
    assert_eq!(after.quoted_message_id, None);
    assert_eq!(after.summary.text, "");
    assert_eq!(after.summary.thumbnail, None);
}

#[test]
fn i16_elsewhere_reply_clears_preview_when_target_turns_personal() {
    let scenario = Scenario::new("i16", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i16");
    let company_chat = conversation(store, &ready, PEER);
    let other_chat = conversation(store, &ready, OTHER_PEER);
    connection(store)
        .execute(
            "UPDATE conversations SET personal_owner_id = 'user:ana'
              WHERE org_id = ?1 AND id = ?2",
            params![ready.org.to_string(), other_chat.id.to_string()],
        )
        .expect("marks the other chat as personal");
    let reply_message = message(store, ready.org, company_chat.id, "reply elsewhere");
    let mut received = inbound(
        "EXT-ELSEWHERE-PERSONAL",
        "other chat snippet",
        ReplyKind::Text,
        Some(jpeg_thumbnail(64)),
    );
    received.peer = Some(OTHER_PEER.to_owned());
    let stored = store
        .replies()
        .insert_inbound(ready.org, company_chat.id, reply_message.id, received)
        .expect("inserts elsewhere reply")
        .expect("elsewhere reply exists");
    assert_eq!(stored.scope, ReplyScope::Elsewhere);
    assert_eq!(stored.summary.text, "other chat snippet");
    assert!(stored.summary.thumbnail.is_some());

    let original = message(store, ready.org, other_chat.id, "personal original");
    insert_ref(
        store,
        ready.org,
        ready.integration,
        OTHER_PEER,
        "EXT-ELSEWHERE-PERSONAL",
        other_chat.id,
        original.id,
        None,
        false,
        None,
        1_000,
    );
    store
        .replies()
        .link_pending(
            ready.org,
            ready.integration,
            OTHER_PEER,
            "EXT-ELSEWHERE-PERSONAL",
            other_chat.id,
            original.id,
        )
        .expect("runs elsewhere cleanup");
    let after = load_reply(store, ready.org, company_chat.id, reply_message.id);
    assert_eq!(after.scope, ReplyScope::Elsewhere);
    assert_eq!(after.quoted_message_id, None);
    assert_eq!(after.summary.text, "");
    assert_eq!(after.summary.thumbnail, None);
}

#[test]
fn i17_company_quote_without_local_ref_preserves_received_preview() {
    let scenario = Scenario::new("i17", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i17");
    let company_chat = conversation(store, &ready, PEER);
    let reply_message = message(store, ready.org, company_chat.id, "reply to unknown quote");
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            company_chat.id,
            reply_message.id,
            inbound(
                "EXT-COMPANY-NO-REF",
                "Do you have it in blue?",
                ReplyKind::Image,
                Some(jpeg_thumbnail(64)),
            ),
        )
        .expect("inserts unlinked company reply")
        .expect("unlinked company reply exists");
    assert_eq!(stored.scope, ReplyScope::Conversation);
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.summary.text, "Do you have it in blue?");
    assert!(stored.summary.thumbnail.is_some());
    let loaded = load_reply(store, ready.org, company_chat.id, reply_message.id);
    assert_eq!(loaded.summary.text, "Do you have it in blue?");
    assert!(loaded.summary.thumbnail.is_some());
}

#[test]
fn i18_personal_quote_without_local_ref_omits_received_preview() {
    let scenario = Scenario::new("i18", 1_000);
    let store = scenario.store();
    let ready = prepare(store, "i18");
    let personal_chat = conversation(store, &ready, PEER);
    connection(store)
        .execute(
            "UPDATE conversations SET personal_owner_id = 'user:ana'
              WHERE org_id = ?1 AND id = ?2",
            params![ready.org.to_string(), personal_chat.id.to_string()],
        )
        .expect("marks the conversation as personal");
    let reply_message = message(
        store,
        ready.org,
        personal_chat.id,
        "reply to unknown personal",
    );
    let stored = store
        .replies()
        .insert_inbound(
            ready.org,
            personal_chat.id,
            reply_message.id,
            inbound(
                "EXT-PERSONAL-NO-REF",
                "personal wire snippet",
                ReplyKind::Image,
                Some(jpeg_thumbnail(64)),
            ),
        )
        .expect("inserts unlinked personal reply")
        .expect("unlinked personal reply exists");
    assert_eq!(stored.scope, ReplyScope::Conversation);
    assert_eq!(stored.quoted_message_id, None);
    assert_eq!(stored.summary.text, "");
    assert_eq!(stored.summary.thumbnail, None);
    let loaded = load_reply(store, ready.org, personal_chat.id, reply_message.id);
    assert_eq!(loaded.summary.text, "");
    assert_eq!(loaded.summary.thumbnail, None);
}
