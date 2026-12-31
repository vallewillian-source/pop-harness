use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use poph_store::backup::ImportTarget;
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    DeviceMedia, Direction, DownloadedMedia, EVENT_MESSAGE_UPDATED, HumanMessageOutcome,
    MediaWorkKind, Message, NewAgent, NewAttachmentFile, NewChannelAttachment, NewChannelInboxItem,
    NewConversation, NewDeviceMessage, NewHumanFile, NewInternalConversation, NewMessage, NewOrg,
    NewOutboxItem, Org, Origin, Page, ReadingOutcome, Received, Role, Store, StoreError,
    TranscriptionOutcome, file_version, harness_target_version,
};
use poph_types::{AgentId, AttachmentId, ConversationId, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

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
            "poph-media-processing-{label}-{}-{n}",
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

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn count(&self, sql: &str, org: OrgId) -> i64 {
        self.connection()
            .query_row(sql, [org.to_string()], |row| row.get(0))
            .expect("counts rows")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Ready {
    org: Org,
    agent: AgentId,
    integration: IntegrationId,
}

fn ready(scenario: &Scenario, slug: &str) -> Ready {
    let org = scenario
        .store()
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org");
    let agent = scenario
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
        .expect("creates the agent")
        .id;
    let integration: IntegrationId = scenario
        .store()
        .create_integration(org.id, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("integration id");
    Ready {
        org,
        agent,
        integration,
    }
}

fn new_conversation(store: &Store, org: OrgId, agent: AgentId, peer: &str) -> ConversationId {
    store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
        .id
}

fn pending_attachment(name: &str, mime: &str) -> NewChannelAttachment {
    NewChannelAttachment {
        name: name.to_owned(),
        mime: mime.to_owned(),
        size_bytes: 0,
        sha256: String::new(),
        blob_path: String::new(),
        extracted_text: None,
        extraction_status: "pending",
        stored_at: None,
    }
}

fn message_with_pending(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    external_id: &str,
    name: &str,
    mime: &str,
) -> Message {
    store
        .messages()
        .write_with_attachments(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "media".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some(external_id.to_owned()),
                turn_id: None,
            },
            &[pending_attachment(name, mime)],
        )
        .expect("writes the message with a pending attachment")
}

fn sha(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

fn updated_events(store: &Store, org: OrgId) -> Vec<poph_store::OrgEvent> {
    store
        .org_events()
        .list_since(org, None, 1000)
        .expect("lists events")
        .into_iter()
        .filter(|event| event.kind == EVENT_MESSAGE_UPDATED)
        .collect()
}

fn download(
    scenario: &Scenario,
    org: OrgId,
    attachment: AttachmentId,
    kind: &str,
    duration_ms: Option<i64>,
) -> poph_store::AttachmentRecord {
    let now = scenario.now();
    let lease = scenario
        .store()
        .media()
        .reserve(
            org,
            attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 60_000,
        )
        .expect("reserves download")
        .expect("download reserved");
    scenario
        .store()
        .media()
        .complete_download(
            &lease,
            DownloadedMedia {
                name: None,
                mime: "application/octet-stream".to_owned(),
                size_bytes: 128,
                sha256: sha(7),
                blob_path: format!("orgs/{org}/{}", sha(7)),
                kind: kind.to_owned(),
                voice: false,
                forwarded: false,
                dangerous: false,
                duration_ms,
                stored_at: Some(now),
            },
        )
        .expect("completes the download")
}

fn transcribe_audio(
    scenario: &Scenario,
    org: OrgId,
    conversation: ConversationId,
    external_id: &str,
) -> (Message, poph_store::AttachmentRecord) {
    let message = message_with_pending(
        scenario.store(),
        org,
        conversation,
        external_id,
        "voice.ogg",
        "audio/ogg",
    );
    let attachment_id = scenario
        .store()
        .messages()
        .attachments(org, message.id)
        .expect("reads attachments")[0]
        .id;
    download(scenario, org, attachment_id, "audio", Some(4_200));
    let lease = scenario
        .store()
        .media()
        .reserve(
            org,
            attachment_id,
            MediaWorkKind::Transcription,
            "transcriber",
            scenario.now() + 60_000,
        )
        .expect("reserves transcription")
        .expect("transcription reserved");
    scenario
        .store()
        .media()
        .complete_transcription(
            &lease,
            TranscriptionOutcome {
                status: "ok".to_owned(),
                text: Some("hello there".to_owned()),
                language: Some("en".to_owned()),
                model: Some("openai/whisper-large-v3-turbo".to_owned()),
                cost_micros: Some(1_250),
            },
        )
        .expect("completes transcription");
    let attachment = scenario
        .store()
        .media()
        .attachment(org, attachment_id)
        .expect("reads attachment")
        .expect("attachment exists");
    (message, attachment)
}

fn schema_columns(conn: &Connection, table: &str) -> Vec<String> {
    conn.prepare(&format!("PRAGMA table_info({table})"))
        .expect("table info")
        .query_map([], |row| {
            Ok(format!(
                "{}|{}|{}|{}|{}",
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                row.get::<_, i64>(5)?
            ))
        })
        .expect("maps columns")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collects columns")
}

#[test]
fn migration_42_to_43_preserves_rows_and_marks_old_attachments_ready() {
    let folder = std::env::temp_dir().join(format!("poph-media-migration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("migration folder");

    let old_path = folder.join("old.db");
    let old = Connection::open(&old_path).expect("opens old database");
    old.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let up_to_42: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 42)
        .collect();
    assert_eq!(up_to_42.last().map(|migration| migration.version), Some(42));
    migrate(&old, "harness.db", &old_path, &up_to_42, 1).expect("migrates to 42");
    old.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-old', 'Old Org', 'old-org', 1, 1)",
        [],
    )
    .expect("old org");
    old.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES ('agent-old', 'org-old', 'Agent', 'agent-old', 'antigravity2api', 'gemini', 1, 1)",
        [],
    )
    .expect("old agent");
    old.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, channel, external_peer, status, version, created_at, updated_at)
         VALUES ('conv-old', 'org-old', 'agent-old', 'whatsapp', '5511000000000', 'open', 1, 1, 1)",
        [],
    )
    .expect("old conversation");
    old.execute(
        "INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, attachments_json, external_id,
             created_at)
         VALUES ('msg-old', 'org-old', 'conv-old', 'in', 'user', 'old text', '[\"att-old\"]',
                 'MSG-OLD', 10)",
        [],
    )
    .expect("old message");
    old.execute(
        "INSERT INTO attachments
            (id, org_id, message_id, name, mime, size_bytes, sha256, blob_path, extracted_text,
             extraction_status, created_at, stored_at)
         VALUES ('att-old', 'org-old', 'msg-old', 'old.pdf', 'application/pdf', 2048, ?1,
                 'orgs/org-old/old', 'legacy text', 'ok', 10, 20)",
        [sha(3)],
    )
    .expect("old attachment");

    let before_messages: i64 = old
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .expect("counts messages");
    let before_attachments: i64 = old
        .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))
        .expect("counts attachments");
    let before: (
        String,
        String,
        String,
        i64,
        String,
        String,
        Option<String>,
        String,
        Option<i64>,
    ) = old
        .query_row(
            "SELECT id, name, mime, size_bytes, sha256, blob_path, extracted_text,
                    extraction_status, stored_at
               FROM attachments WHERE id = 'att-old'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .expect("reads old attachment");

    let upgrade =
        migrate(&old, "harness.db", &old_path, HARNESS_MIGRATIONS, 2).expect("migrates to 49");
    assert_eq!(upgrade.version_before, 42);
    assert_eq!(upgrade.version_after, 49);
    assert_eq!(harness_target_version(), 49);
    assert_eq!(upgrade.applied.len(), 7);
    assert_eq!(upgrade.applied[0].version, 43);
    assert_eq!(upgrade.applied[0].name, "0043_media_processing");
    assert_eq!(upgrade.applied[1].version, 44);
    assert_eq!(upgrade.applied[1].name, "0044_attachment_declared_size");
    assert_eq!(upgrade.applied[2].version, 45);
    assert_eq!(upgrade.applied[2].name, "0045_contacts");
    assert_eq!(upgrade.applied[3].version, 46);
    assert_eq!(upgrade.applied[3].name, "0046_message_replies");
    assert_eq!(upgrade.applied[4].version, 47);
    assert_eq!(upgrade.applied[4].name, "0047_document_templates");
    assert_eq!(upgrade.applied[5].version, 48);
    assert_eq!(upgrade.applied[5].name, "0048_active_contact");
    assert_eq!(upgrade.applied[6].version, 49);
    assert_eq!(upgrade.applied[6].name, "0049_push_subscription_person");
    assert_eq!(file_version(&old_path).expect("version"), Some(49));

    let after_messages: i64 = old
        .query_row("SELECT COUNT(*) FROM messages", [], |row| row.get(0))
        .expect("counts messages");
    let after_attachments: i64 = old
        .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))
        .expect("counts attachments");
    assert_eq!(after_messages, before_messages);
    assert_eq!(after_attachments, before_attachments);

    let after: (
        String,
        String,
        String,
        i64,
        String,
        String,
        Option<String>,
        String,
        Option<i64>,
    ) = old
        .query_row(
            "SELECT id, name, mime, size_bytes, sha256, blob_path, extracted_text,
                    extraction_status, stored_at
               FROM attachments WHERE id = 'att-old'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .expect("reads upgraded attachment");
    assert_eq!(after, before);

    let identity: (String, Option<String>, String) = old
        .query_row(
            "SELECT media_state, media_reason, kind FROM attachments WHERE id = 'att-old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads identity columns");
    assert_eq!(identity.0, "ready");
    assert_eq!(identity.1, None);
    assert_eq!(identity.2, "document");
    let flags: (i64, i64, i64, Option<i64>, Option<String>, i64) = old
        .query_row(
            "SELECT voice, forwarded, dangerous, duration_ms, extraction_reason,
                    extraction_truncated
               FROM attachments WHERE id = 'att-old'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .expect("reads flag columns");
    assert_eq!((flags.0, flags.1, flags.2), (0, 0, 0));
    assert_eq!(flags.3, None);
    assert_eq!(flags.4, None);
    assert_eq!(flags.5, 0);
    let transcription: (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<i64>,
    ) = old
        .query_row(
            "SELECT transcription_status, transcription_text, transcription_language,
                    transcription_model, transcription_cost_micros
               FROM attachments WHERE id = 'att-old'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .expect("reads transcription columns");
    assert_eq!(transcription.0, "none");
    assert_eq!(transcription.1, None);
    assert_eq!(transcription.2, None);
    assert_eq!(transcription.3, None);
    assert_eq!(transcription.4, None);
    let download: (Option<String>, i64, Option<i64>) = old
        .query_row(
            "SELECT download_origin, download_attempts, download_next_attempt_at
               FROM attachments WHERE id = 'att-old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads download columns");
    assert_eq!(download.0, None);
    assert_eq!(download.1, 0);
    assert_eq!(download.2, None);
    assert!(
        old.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'ix_attachments_media_state'",
            [],
            |row| row.get::<_, String>(0),
        )
        .is_ok(),
        "the pending media index exists"
    );

    let fresh_path = folder.join("fresh.db");
    let fresh = Connection::open(&fresh_path).expect("opens fresh database");
    migrate(&fresh, "harness.db", &fresh_path, HARNESS_MIGRATIONS, 1).expect("fresh migrate");
    assert_eq!(
        schema_columns(&old, "attachments"),
        schema_columns(&fresh, "attachments")
    );
    let integrity: String = old
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    let foreign_keys: i64 = old
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .expect("foreign keys");
    assert_eq!(foreign_keys, 0);
}

#[test]
fn pending_message_writes_keep_the_contract_fields_and_repeated_messages_do_not_duplicate() {
    let scenario = Scenario::new("pending-write");
    let store = scenario.store();
    let ready = ready(&scenario, "pending-write");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000010");
    let message = store
        .messages()
        .write_with_attachments(
            ready.org.id,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "voice note".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-PENDING-1".to_owned()),
                turn_id: None,
            },
            &[pending_attachment("voice.ogg", "audio/ogg")],
        )
        .expect("writes the pending message");
    let attachments = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1);
    let attachment = &attachments[0];
    assert_eq!(attachment.media_state, "pending");
    assert_eq!(attachment.media_reason, None);
    assert_eq!(attachment.kind, "audio");
    assert_eq!(attachment.sha256, "");
    assert_eq!(attachment.blob_path, "");
    assert_eq!(attachment.size_bytes, 0);
    assert_eq!(attachment.extraction_status, "pending");
    assert_eq!(attachment.transcription_status, "none");
    assert_eq!(attachment.stored_at, None);
    assert_eq!(attachment.download_origin.as_deref(), Some("MSG-PENDING-1"));
    assert_eq!(attachment.download_attempts, 0);
    assert_eq!(attachment.download_next_attempt_at, None);
    assert_eq!(attachment.lease_kind, None);

    let repeated = store
        .messages()
        .write_with_attachments(
            ready.org.id,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "voice note".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-PENDING-1".to_owned()),
                turn_id: None,
            },
            &[pending_attachment("voice.ogg", "audio/ogg")],
        )
        .expect("repeated message returns the original");
    assert_eq!(repeated.id, message.id);
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            ready.org.id
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM attachments WHERE org_id = ?1",
            ready.org.id
        ),
        1
    );
    assert!(
        store
            .messages()
            .pending_attachment_uploads(100)
            .expect("pending uploads")
            .is_empty(),
        "a pending attachment is not offered to the upload reconciler"
    );
    assert!(
        store
            .messages()
            .attachment_hashes(ready.org.id)
            .expect("hashes")
            .is_empty(),
        "a pending attachment has no content hash for the orphan sweep"
    );
}

#[test]
fn channel_repeated_message_does_not_create_a_second_attachment() {
    let scenario = Scenario::new("channel-duplicate");
    let store = scenario.store();
    let ready = ready(&scenario, "channel-duplicate");
    let entry = || NewChannelInboxItem {
        integration_id: ready.integration,
        channel: "whatsapp".to_owned(),
        external_id: "MSG-CHANNEL-1".to_owned(),
        peer: "5511000000020".to_owned(),
        event_json: "{}".to_owned(),
        text: "file".to_owned(),
        attachments: vec![pending_attachment("doc.pdf", "application/pdf")],
        customer_name: None,
    };
    let first = store
        .inbox()
        .receive_from_channel(ready.org.id, entry())
        .expect("records the first delivery");
    assert_eq!(first.situation, Received::New);
    let second = store
        .inbox()
        .receive_from_channel(ready.org.id, entry())
        .expect("answers the repeated delivery");
    assert_eq!(second.situation, Received::Duplicate);
    assert_eq!(second.message.id, first.message.id);
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            ready.org.id
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM attachments WHERE org_id = ?1",
            ready.org.id
        ),
        1
    );
    let attachments = store
        .messages()
        .attachments(ready.org.id, first.message.id)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].media_state, "pending");
    assert_eq!(
        attachments[0].download_origin.as_deref(),
        Some("MSG-CHANNEL-1")
    );
    assert_eq!(attachments[0].extraction_status, "pending");
}

#[test]
fn device_media_creates_a_pending_attachment_and_console_echo_creates_neither() {
    let scenario = Scenario::new("device-media");
    let store = scenario.store();
    let ready = ready(&scenario, "device-media");
    let inbound = store
        .inbox()
        .receive_from_channel(
            ready.org.id,
            NewChannelInboxItem {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-DEVICE-IN-1".to_owned(),
                peer: "5511000000030".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("customer message");
    let conversation = inbound.message.conversation_id.to_string();
    let outbox_id = poph_types::OutboxId::generate().to_string();
    scenario
        .connection()
        .execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, 'file', ?5, 'sending', 0, ?6)",
            rusqlite::params![
                &outbox_id,
                ready.org.id.to_string(),
                &conversation,
                format!("turn-{outbox_id}"),
                json!({
                    "blob_ref": "org/photo.png",
                    "name": "photo.png",
                    "mime": "image/png",
                    "size_bytes": 1234,
                    "caption": "**hello**"
                })
                .to_string(),
                T0
            ],
        )
        .expect("inserts the file outbox row");

    let echo = store
        .inbox()
        .receive_from_device(
            ready.org.id,
            NewDeviceMessage {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                peer: "5511000000030".to_owned(),
                external_id: "MSG-DEVICE-ECHO-1".to_owned(),
                text: "*hello*".to_owned(),
                media: Some(DeviceMedia {
                    mime: "image/jpeg".to_owned(),
                    caption: Some("*hello*".to_owned()),
                    name: None,
                    declared_size: Some(999),
                }),
                occurred_at: T0 + 10,
            },
        )
        .expect("answers the device echo");
    assert_eq!(echo.situation, Received::Duplicate);
    assert!(echo.echo);
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            ready.org.id
        ),
        1
    );
    assert_eq!(
        scenario.count(
            "SELECT COUNT(*) FROM attachments WHERE org_id = ?1",
            ready.org.id
        ),
        0
    );

    let genuine = store
        .inbox()
        .receive_from_device(
            ready.org.id,
            NewDeviceMessage {
                integration_id: ready.integration,
                channel: "whatsapp".to_owned(),
                peer: "5511000000030".to_owned(),
                external_id: "MSG-DEVICE-REAL-1".to_owned(),
                text: String::new(),
                media: Some(DeviceMedia {
                    mime: "audio/ogg".to_owned(),
                    caption: None,
                    name: None,
                    declared_size: Some(2048),
                }),
                occurred_at: T0 + 20,
            },
        )
        .expect("records the phone media");
    assert_eq!(genuine.situation, Received::New);
    assert!(!genuine.echo);
    let attachments = store
        .messages()
        .attachments(ready.org.id, genuine.message.id)
        .expect("lists attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].media_state, "pending");
    assert_eq!(attachments[0].kind, "audio");
    assert_eq!(attachments[0].transcription_status, "none");
    assert_eq!(attachments[0].size_bytes, 0);
    assert_eq!(attachments[0].sha256, "");
    assert_eq!(attachments[0].blob_path, "");
    assert_eq!(
        attachments[0].download_origin.as_deref(),
        Some("MSG-DEVICE-REAL-1")
    );
    assert_eq!(attachments[0].name, "media.ogg");
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&genuine.message.attachments_json)
            .expect("attachments json"),
        vec![attachments[0].id.to_string()]
    );
}

#[test]
fn two_workers_never_reserve_the_same_attachment_and_expired_leases_return_to_the_queue() {
    let scenario = Scenario::new("reserve");
    let store = scenario.store();
    let ready = ready(&scenario, "reserve");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000040");
    let message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-RESERVE-1",
        "photo.jpg",
        "image/jpeg",
    );
    let attachment = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists attachments")[0]
        .id;
    let barrier = Barrier::new(2);
    let now = scenario.now();
    let results: Vec<Option<poph_store::MediaLease>> = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            barrier.wait();
            store
                .media()
                .reserve(
                    ready.org.id,
                    attachment,
                    MediaWorkKind::Download,
                    "worker-a",
                    now + 10_000,
                )
                .expect("first reserve")
        });
        let second = scope.spawn(|| {
            barrier.wait();
            store
                .media()
                .reserve(
                    ready.org.id,
                    attachment,
                    MediaWorkKind::Download,
                    "worker-b",
                    now + 10_000,
                )
                .expect("second reserve")
        });
        vec![
            first.join().expect("first thread"),
            second.join().expect("second thread"),
        ]
    });
    assert_eq!(results.iter().filter(|lease| lease.is_some()).count(), 1);
    let lease = results
        .into_iter()
        .flatten()
        .next()
        .expect("one worker holds the lease");

    let held = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads attachment")
        .expect("exists");
    assert_eq!(held.lease_kind.as_deref(), Some("download"));
    assert_eq!(held.lease_owner.as_deref(), Some(lease.worker.as_str()));
    assert_eq!(held.lease_until, Some(now + 10_000));

    scenario.set_now(now + 5_000);
    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                attachment,
                MediaWorkKind::Download,
                "worker-c",
                now + 20_000,
            )
            .expect("reserve while held")
            .is_none(),
        "an active lease blocks another worker"
    );

    scenario.set_now(now + 10_000);
    let expired = store
        .media()
        .reclaim_expired(ready.org.id, now + 10_000)
        .expect("reclaims expired leases");
    assert_eq!(expired, 1);
    let reclaimed = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads attachment")
        .expect("exists");
    assert_eq!(reclaimed.lease_kind, None);
    assert_eq!(reclaimed.lease_owner, None);
    assert_eq!(reclaimed.lease_until, None);

    let stale_completion = store.media().complete_download(
        &lease,
        DownloadedMedia {
            name: None,
            mime: "image/jpeg".to_owned(),
            size_bytes: 10,
            sha256: sha(8),
            blob_path: "orgs/x/y".to_owned(),
            kind: "image".to_owned(),
            voice: false,
            forwarded: false,
            dangerous: false,
            duration_ms: None,
            stored_at: None,
        },
    );
    assert!(matches!(
        stale_completion,
        Err(StoreError::Domain(poph_types::DomainError::Conflict { .. }))
    ));

    let reclaimed_lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "worker-d",
            now + 30_000,
        )
        .expect("reserve after expiry")
        .expect("the expired lease returns to the queue");
    assert_eq!(reclaimed_lease.worker, "worker-d");

    scenario.set_now(now + 30_000);
    let retry_lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "worker-e",
            now + 50_000,
        )
        .expect("reserve expired lease without reclaim")
        .expect("an expired lease can be taken directly");
    assert_eq!(retry_lease.worker, "worker-e");
    assert_eq!(
        store
            .media()
            .reserve(
                ready.org.id,
                attachment,
                MediaWorkKind::Download,
                "worker-f",
                now + 50_000,
            )
            .expect("reserve again")
            .map(|lease| lease.worker),
        None
    );
}

#[test]
fn download_retry_completion_and_every_visible_change_publish_message_updated() {
    let scenario = Scenario::new("lifecycle");
    let store = scenario.store();
    let ready = ready(&scenario, "lifecycle");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000050");
    let message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-LIFECYCLE-1",
        "report.pdf",
        "application/pdf",
    );
    let attachment = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists attachments")[0]
        .id;
    assert!(updated_events(store, ready.org.id).is_empty());

    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "downloader-1",
            now + 5_000,
        )
        .expect("reserve")
        .expect("reserved");
    store
        .media()
        .fail_download(&lease, "download_failed", Some(now + 1_000))
        .expect("fails with a retry");
    let retried = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(retried.media_state, "pending");
    assert_eq!(retried.media_reason, None);
    assert_eq!(retried.download_attempts, 1);
    assert_eq!(retried.download_next_attempt_at, Some(now + 1_000));
    assert_eq!(retried.lease_kind, None);
    assert!(
        updated_events(store, ready.org.id).is_empty(),
        "a retry without a visible change publishes nothing"
    );
    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                attachment,
                MediaWorkKind::Download,
                "downloader-2",
                now + 5_000,
            )
            .expect("reserve before retry time")
            .is_none()
    );
    assert_eq!(
        store
            .media()
            .pending_downloads(ready.org.id, 10, now)
            .expect("pending downloads"),
        Vec::new()
    );
    assert_eq!(
        store
            .media()
            .pending_downloads(ready.org.id, 10, now + 1_000)
            .expect("pending downloads due"),
        vec![attachment]
    );

    scenario.set_now(now + 1_000);
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "downloader-2",
            now + 10_000,
        )
        .expect("reserve due retry")
        .expect("reserved after next attempt");
    let completed = store
        .media()
        .complete_download(
            &lease,
            DownloadedMedia {
                name: Some("report-final.pdf".to_owned()),
                mime: "application/pdf".to_owned(),
                size_bytes: 4096,
                sha256: sha(9),
                blob_path: "orgs/lifecycle/report".to_owned(),
                kind: "document".to_owned(),
                voice: false,
                forwarded: true,
                dangerous: false,
                duration_ms: None,
                stored_at: Some(now + 1_000),
            },
        )
        .expect("completes download");
    assert_eq!(completed.media_state, "ready");
    assert_eq!(completed.media_reason, None);
    assert_eq!(completed.name, "report-final.pdf");
    assert_eq!(completed.size_bytes, 4096);
    assert_eq!(completed.sha256, sha(9));
    assert_eq!(completed.blob_path, "orgs/lifecycle/report");
    assert!(completed.forwarded);
    assert!(!completed.dangerous);
    assert!(!completed.voice);
    assert_eq!(completed.lease_kind, None);
    let events = updated_events(store, ready.org.id);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].conversation_id, Some(conversation));
    let payload: Value = serde_json::from_str(&events[0].payload).expect("payload json");
    assert_eq!(payload, json!({ "message_id": message.id.to_string() }));
    assert_eq!(
        payload.as_object().expect("object").len(),
        1,
        "message.updated carries only message_id"
    );

    assert_eq!(
        store
            .media()
            .pending_readings(ready.org.id, 10, scenario.now())
            .expect("pending readings"),
        vec![attachment]
    );
    let reading = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Reading,
            "reader-1",
            scenario.now() + 5_000,
        )
        .expect("reserve reading")
        .expect("reading reserved");
    store
        .media()
        .complete_reading(
            &reading,
            ReadingOutcome {
                status: "ok".to_owned(),
                reason: None,
                truncated: true,
                text: Some("first page".to_owned()),
            },
        )
        .expect("completes reading");
    let read = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(read.extraction_status, "ok");
    assert_eq!(read.extraction_reason, None);
    assert!(read.extraction_truncated);
    assert_eq!(read.extracted_text.as_deref(), Some("first page"));
    let events = updated_events(store, ready.org.id);
    assert_eq!(events.len(), 2);
    assert_eq!(
        serde_json::from_str::<Value>(&events[1].payload).expect("payload"),
        json!({ "message_id": message.id.to_string() })
    );

    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                attachment,
                MediaWorkKind::Download,
                "downloader-3",
                now + 20_000,
            )
            .expect("reserve a ready row")
            .is_none(),
        "a ready row is not reserved for download again"
    );
}

#[test]
fn permanent_download_failure_marks_the_attachment_failed_with_its_reason() {
    let scenario = Scenario::new("failure");
    let store = scenario.store();
    let ready = ready(&scenario, "failure");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000060");
    let message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-FAIL-1",
        "big.mp4",
        "video/mp4",
    );
    let attachment = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists attachments")[0]
        .id;
    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 5_000,
        )
        .expect("reserve")
        .expect("reserved");
    assert!(matches!(
        store.media().fail_download(&lease, "unknown_reason", None),
        Err(StoreError::Domain(
            poph_types::DomainError::Validation { .. }
        ))
    ));
    store
        .media()
        .fail_download(&lease, "too_large", None)
        .expect("marks the permanent failure");
    let failed = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(failed.media_state, "failed");
    assert_eq!(failed.media_reason.as_deref(), Some("too_large"));
    assert_eq!(failed.download_attempts, 1);
    assert_eq!(failed.download_next_attempt_at, None);
    assert_eq!(failed.lease_kind, None);
    let events = updated_events(store, ready.org.id);
    assert_eq!(events.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&events[0].payload).expect("payload"),
        json!({ "message_id": message.id.to_string() })
    );
    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                attachment,
                MediaWorkKind::Download,
                "other",
                now + 10_000,
            )
            .expect("reserve failed row")
            .is_none()
    );
}

#[test]
fn audio_transcription_persists_result_cost_and_exposes_last_message_media() {
    let scenario = Scenario::new("transcription");
    let store = scenario.store();
    let ready = ready(&scenario, "transcription");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000070");
    let (message, attachment) =
        transcribe_audio(&scenario, ready.org.id, conversation, "MSG-AUDIO-1");
    assert_eq!(attachment.kind, "audio");
    assert_eq!(attachment.duration_ms, Some(4_200));
    assert_eq!(attachment.transcription_status, "ok");
    assert_eq!(
        attachment.transcription_text.as_deref(),
        Some("hello there")
    );
    assert_eq!(attachment.transcription_language.as_deref(), Some("en"));
    assert_eq!(
        attachment.transcription_model.as_deref(),
        Some("openai/whisper-large-v3-turbo")
    );
    assert_eq!(attachment.transcription_cost_micros, Some(1_250));
    assert_eq!(attachment.lease_kind, None);

    let (_, last_messages, _) = store
        .conversations()
        .assignments_and_last_messages(ready.org.id, &[conversation])
        .expect("reads last messages");
    let last = last_messages.get(&conversation).expect("last message");
    assert_eq!(last.text, "media");
    let media = last.media.as_ref().expect("last message carries media");
    assert_eq!(media.kind, "audio");
    assert_eq!(media.duration_ms, Some(4_200));
    assert_eq!(media.name, "voice.ogg");
    assert_eq!(media.transcription.as_deref(), Some("hello there"));

    let other = new_conversation(store, ready.org.id, ready.agent, "5511000000071");
    store
        .messages()
        .write(
            ready.org.id,
            NewMessage {
                conversation_id: other,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "only text".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-TEXT-1".to_owned()),
                turn_id: None,
            },
        )
        .expect("writes a text message");
    let (_, last_messages, _) = store
        .conversations()
        .assignments_and_last_messages(ready.org.id, &[other])
        .expect("reads last messages");
    assert!(
        last_messages
            .get(&other)
            .expect("last text message")
            .media
            .is_none()
    );

    assert_eq!(updated_events(store, ready.org.id).len(), 2);
    assert_eq!(message.id, attachment.message_id);

    let failing_lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment.id,
            MediaWorkKind::Transcription,
            "late-worker",
            scenario.now() + 60_000,
        )
        .expect("reserve completed transcription");
    assert!(failing_lease.is_none());
}

#[test]
fn backup_and_import_carry_the_new_columns_and_skip_pending_attachments() {
    let scenario = Scenario::new("backup");
    let store = scenario.store();
    let ready = ready(&scenario, "backup");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000080");
    let (message, attachment) =
        transcribe_audio(&scenario, ready.org.id, conversation, "MSG-BACKUP-1");
    let pending_message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-BACKUP-PENDING",
        "waiting.jpg",
        "image/jpeg",
    );
    let pending_attachment = store
        .messages()
        .attachments(ready.org.id, pending_message.id)
        .expect("lists attachments")[0]
        .id;

    let snapshot = store
        .org_snapshot(ready.org.id, true)
        .expect("exports the org snapshot");
    let rows = snapshot
        .tables
        .get("attachments")
        .expect("attachments table");
    assert_eq!(rows.len(), 1, "pending attachments are not exported");
    let row = &rows[0];
    assert_eq!(row["id"], json!(attachment.id.to_string()));
    assert_eq!(row["media_state"], json!("ready"));
    assert_eq!(row["kind"], json!("audio"));
    assert_eq!(row["duration_ms"], json!(4_200));
    assert_eq!(row["transcription_status"], json!("ok"));
    assert_eq!(row["transcription_text"], json!("hello there"));
    assert_eq!(row["transcription_language"], json!("en"));
    assert_eq!(
        row["transcription_model"],
        json!("openai/whisper-large-v3-turbo")
    );
    assert_eq!(row["transcription_cost_micros"], json!(1_250));
    assert_eq!(row["download_origin"], json!("MSG-BACKUP-1"));
    assert!(row.get("blob_path").is_none());

    let target = Scenario::new("backup-target");
    target
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the snapshot");
    let imported = target
        .store()
        .media()
        .attachment(ready.org.id, attachment.id)
        .expect("reads the imported attachment")
        .expect("the imported attachment exists");
    assert_eq!(imported.media_state, "ready");
    assert_eq!(imported.kind, "audio");
    assert_eq!(imported.duration_ms, Some(4_200));
    assert_eq!(imported.transcription_status, "ok");
    assert_eq!(imported.transcription_text.as_deref(), Some("hello there"));
    assert_eq!(imported.transcription_language.as_deref(), Some("en"));
    assert_eq!(
        imported.transcription_model.as_deref(),
        Some("openai/whisper-large-v3-turbo")
    );
    assert_eq!(imported.transcription_cost_micros, Some(1_250));
    assert_eq!(imported.download_origin.as_deref(), Some("MSG-BACKUP-1"));
    assert_eq!(imported.blob_path, format!("{}/{}", ready.org.id, sha(7)));
    assert!(
        target
            .store()
            .media()
            .attachment(ready.org.id, pending_attachment)
            .expect("reads pending attachment")
            .is_none()
    );
    let imported_messages = target
        .store()
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists imported attachments");
    assert_eq!(imported_messages.len(), 1);
    assert_eq!(
        imported_messages[0].transcription_text.as_deref(),
        Some("hello there")
    );

    let mut old_snapshot = store
        .org_snapshot(ready.org.id, true)
        .expect("exports the snapshot again");
    for row in old_snapshot
        .tables
        .get_mut("attachments")
        .expect("attachments")
    {
        let object = row.as_object_mut().expect("row object");
        for column in [
            "media_state",
            "media_reason",
            "kind",
            "voice",
            "forwarded",
            "dangerous",
            "duration_ms",
            "extraction_reason",
            "extraction_truncated",
            "transcription_status",
            "transcription_text",
            "transcription_language",
            "transcription_model",
            "transcription_cost_micros",
            "download_origin",
            "download_attempts",
            "download_next_attempt_at",
            "lease_kind",
            "lease_owner",
            "lease_until",
            "declared_size",
        ] {
            object.remove(column);
        }
    }
    let old_target = Scenario::new("backup-old");
    old_target
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("imports a backup without the new columns");
    let old_imported = old_target
        .store()
        .media()
        .attachment(ready.org.id, attachment.id)
        .expect("reads the old imported attachment")
        .expect("the old imported attachment exists");
    assert_eq!(old_imported.media_state, "ready");
    assert_eq!(old_imported.transcription_status, "none");
    assert_eq!(old_imported.download_attempts, 0);
}

#[test]
fn retention_keeps_pending_messages_until_terminal_and_deletes_transcription_when_purged() {
    let scenario = Scenario::new("retention");
    let store = scenario.store();
    let ready = ready(&scenario, "retention");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000090");
    let (old_message, old_attachment) =
        transcribe_audio(&scenario, ready.org.id, conversation, "MSG-RETENTION-OLD");
    let old_pending = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-RETENTION-PENDING",
        "pending.bin",
        "application/octet-stream",
    );
    let old_pending_attachment = store
        .messages()
        .attachments(ready.org.id, old_pending.id)
        .expect("lists old pending attachments")[0]
        .id;

    scenario.set_now(T0 + 100_000);
    let (new_message, new_attachment) =
        transcribe_audio(&scenario, ready.org.id, conversation, "MSG-RETENTION-NEW");
    let cutoff = T0 + 50_000;
    let first = store
        .retention()
        .scan_table(ready.org.id, cutoff, false)
        .expect("runs retention over terminal rows");
    assert_eq!(
        first.messages, 1,
        "only the terminal old message is deleted"
    );
    assert_eq!(
        first.attachments, 1,
        "only the terminal old attachment is deleted"
    );
    assert!(!first.hashes_referenciados.contains(&String::new()));
    assert!(first.hashes_referenciados.contains(&sha(7)));

    let conn = scenario.connection();
    let message_rows = |message_id: poph_types::MessageId| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![ready.org.id.to_string(), message_id.to_string()],
            |row| row.get(0),
        )
        .expect("counts messages")
    };
    assert_eq!(
        message_rows(old_message.id),
        0,
        "the terminal old message is purged"
    );
    assert_eq!(
        message_rows(old_pending.id),
        1,
        "the pending message survives retention"
    );
    assert!(
        store
            .media()
            .attachment(ready.org.id, old_attachment.id)
            .expect("reads")
            .is_none(),
        "the terminal attachment and its transcription are deleted"
    );
    let surviving_pending = store
        .media()
        .attachment(ready.org.id, old_pending_attachment)
        .expect("reads pending attachment")
        .expect("the pending attachment survives retention");
    assert_eq!(surviving_pending.media_state, "pending");
    let transcribed_left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM attachments WHERE transcription_text = 'hello there'",
            [],
            |row| row.get(0),
        )
        .expect("counts transcriptions");
    assert_eq!(transcribed_left, 1, "only the newer transcription survives");

    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            old_pending_attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 5_000,
        )
        .expect("reserves pending download")
        .expect("pending download reserved");
    store
        .media()
        .fail_download(&lease, "too_large", None)
        .expect("marks the old pending attachment as terminal");
    let second = store
        .retention()
        .scan_table(ready.org.id, cutoff, false)
        .expect("runs retention after the terminal state");
    assert_eq!(second.messages, 1, "the now terminal old message is purged");
    assert_eq!(
        second.attachments, 1,
        "the now terminal old attachment is purged"
    );
    assert_eq!(
        message_rows(old_pending.id),
        0,
        "the old pending message is discarded later"
    );
    assert!(
        store
            .media()
            .attachment(ready.org.id, old_pending_attachment)
            .expect("reads")
            .is_none()
    );
    let surviving = store
        .media()
        .attachment(ready.org.id, new_attachment.id)
        .expect("reads")
        .expect("newer attachment survives");
    assert_eq!(surviving.transcription_text.as_deref(), Some("hello there"));
    assert_eq!(
        store
            .messages()
            .attachments(ready.org.id, new_message.id)
            .expect("lists newer message attachments")
            .len(),
        1
    );
}

#[test]
fn internal_channels_do_not_publish_media_updates() {
    let scenario = Scenario::new("internal-events");
    let store = scenario.store();
    let ready = ready(&scenario, "internal-events");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000100");
    scenario
        .connection()
        .execute(
            "UPDATE conversations SET channel = 'internal' WHERE id = ?1",
            [conversation.to_string()],
        )
        .expect("marks the conversation as internal");
    let message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-INTERNAL-1",
        "doc.pdf",
        "application/pdf",
    );
    let attachment = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists")[0]
        .id;
    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 5_000,
        )
        .expect("reserve")
        .expect("reserved");
    store
        .media()
        .complete_download(
            &lease,
            DownloadedMedia {
                name: None,
                mime: "application/pdf".to_owned(),
                size_bytes: 10,
                sha256: sha(10),
                blob_path: "orgs/x/pdf".to_owned(),
                kind: "document".to_owned(),
                voice: false,
                forwarded: false,
                dangerous: false,
                duration_ms: None,
                stored_at: None,
            },
        )
        .expect("completes download");
    assert_eq!(updated_events(store, ready.org.id).len(), 0);
}

#[test]
fn backup_round_trips_a_failed_attachment_without_blob_and_prunes_pending_ids() {
    let scenario = Scenario::new("backup-failed");
    let store = scenario.store();
    let ready = ready(&scenario, "backup-failed");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000110");
    let ready_sha = sha(31);
    let ready_message = store
        .messages()
        .write_with_attachments(
            ready.org.id,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "photo".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-BACKUP-READY".to_owned()),
                turn_id: None,
            },
            &[NewChannelAttachment {
                name: "photo.jpg".to_owned(),
                mime: "image/jpeg".to_owned(),
                size_bytes: 512,
                sha256: ready_sha.clone(),
                blob_path: format!("orgs/{}/photo", ready.org.id),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(T0),
            }],
        )
        .expect("writes a ready attachment");
    let ready_attachment = store
        .messages()
        .attachments(ready.org.id, ready_message.id)
        .expect("lists ready attachments")[0]
        .id;

    let failed_message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-BACKUP-FAILED",
        "huge.mp4",
        "video/mp4",
    );
    let failed_attachment = store
        .messages()
        .attachments(ready.org.id, failed_message.id)
        .expect("lists failed attachments")[0]
        .id;
    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            failed_attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 5_000,
        )
        .expect("reserves failed download")
        .expect("download reserved");
    store
        .media()
        .fail_download(&lease, "too_large", None)
        .expect("fails the download permanently");

    let pending_message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-BACKUP-PENDING",
        "later.jpg",
        "image/jpeg",
    );
    let pending_attachment = store
        .messages()
        .attachments(ready.org.id, pending_message.id)
        .expect("lists pending attachments")[0]
        .id;

    let snapshot = store
        .org_snapshot(ready.org.id, true)
        .expect("exports the snapshot");
    let rows = snapshot.tables.get("attachments").expect("attachment rows");
    assert_eq!(rows.len(), 2, "pending attachments stay omitted");
    let failed_row = rows
        .iter()
        .find(|row| row["id"] == json!(failed_attachment.to_string()))
        .expect("failed attachment row");
    assert_eq!(failed_row["media_state"], json!("failed"));
    assert_eq!(failed_row["media_reason"], json!("too_large"));
    assert_eq!(failed_row["kind"], json!("video"));
    assert_eq!(failed_row["name"], json!("huge.mp4"));
    assert_eq!(failed_row["size_bytes"], json!(0));
    assert_eq!(failed_row["download_origin"], json!("MSG-BACKUP-FAILED"));
    assert_eq!(failed_row["download_attempts"], json!(1));
    assert!(
        failed_row.get("sha256").is_none(),
        "a blobless failure has no hash for the exporter to read"
    );
    assert!(failed_row.get("blob_path").is_none());
    let ready_row = rows
        .iter()
        .find(|row| row["id"] == json!(ready_attachment.to_string()))
        .expect("ready attachment row");
    assert_eq!(ready_row["kind"], json!("image"));
    assert_eq!(ready_row["sha256"], json!(ready_sha));

    let message_rows = snapshot.tables.get("messages").expect("message rows");
    let failed_message_row = message_rows
        .iter()
        .find(|row| row["id"] == json!(failed_message.id.to_string()))
        .expect("failed message row");
    assert_eq!(
        failed_message_row["attachments_json"],
        json!(json!([failed_attachment.to_string()]).to_string())
    );
    let pending_message_row = message_rows
        .iter()
        .find(|row| row["id"] == json!(pending_message.id.to_string()))
        .expect("pending message row");
    assert_eq!(
        pending_message_row["attachments_json"],
        json!("[]"),
        "the omitted pending attachment id is not left in the message"
    );

    let target = Scenario::new("backup-failed-target");
    target
        .store()
        .import_snapshot(snapshot.clone(), ImportTarget::Origin)
        .expect("imports the snapshot with a blobless failure");
    let imported = target
        .store()
        .media()
        .attachment(ready.org.id, failed_attachment)
        .expect("reads the imported failure")
        .expect("the imported failure exists");
    assert_eq!(imported.media_state, "failed");
    assert_eq!(imported.media_reason.as_deref(), Some("too_large"));
    assert_eq!(imported.kind, "video");
    assert_eq!(imported.name, "huge.mp4");
    assert_eq!(imported.size_bytes, 0);
    assert_eq!(imported.sha256, "");
    assert_eq!(imported.blob_path, "");
    assert_eq!(
        imported.download_origin.as_deref(),
        Some("MSG-BACKUP-FAILED")
    );
    assert_eq!(imported.download_attempts, 1);
    assert_eq!(imported.transcription_status, "none");
    assert!(
        target
            .store()
            .media()
            .attachment(ready.org.id, pending_attachment)
            .expect("reads pending attachment")
            .is_none()
    );
    let imported_failed_message = target
        .store()
        .messages()
        .get(ready.org.id, conversation, failed_message.id)
        .expect("reads the imported failed message");
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&imported_failed_message.attachments_json)
            .expect("attachments json"),
        vec![failed_attachment.to_string()]
    );
    let imported_pending_message = target
        .store()
        .messages()
        .get(ready.org.id, conversation, pending_message.id)
        .expect("reads the imported pending message");
    assert_eq!(imported_pending_message.attachments_json, "[]");
    let imported_ready = target
        .store()
        .media()
        .attachment(ready.org.id, ready_attachment)
        .expect("reads the imported ready attachment")
        .expect("the imported ready attachment exists");
    assert_eq!(
        imported_ready.blob_path,
        format!("{}/{}", ready.org.id, ready_sha)
    );

    let mut invalid = snapshot;
    let invalid_rows = invalid
        .tables
        .get_mut("attachments")
        .expect("attachment rows");
    let invalid_ready = invalid_rows
        .iter_mut()
        .find(|row| row["id"] == json!(ready_attachment.to_string()))
        .expect("ready row");
    invalid_ready
        .as_object_mut()
        .expect("row object")
        .remove("sha256");
    let invalid_target = Scenario::new("backup-invalid-ready");
    assert!(
        invalid_target
            .store()
            .import_snapshot(invalid, ImportTarget::Origin)
            .is_err(),
        "a ready attachment without a hash is still refused on restore"
    );
}

#[test]
fn kinds_are_persisted_for_all_writes_and_legacy_rows_fall_back_by_mime() {
    let scenario = Scenario::new("kinds");
    let store = scenario.store();
    let ready = ready(&scenario, "kinds");
    let participants = vec!["user:ana".to_owned(), "user:bia".to_owned()];
    let internal = store
        .internal_chat()
        .create(
            ready.org.id,
            NewInternalConversation {
                title: Some("Shift"),
                created_by: "user:ana",
                participant_ids: &participants,
            },
        )
        .expect("creates the internal conversation");
    let sha_image = sha(32);
    let sha_audio = sha(33);
    let image_post = store
        .internal_chat()
        .post_file(
            ready.org.id,
            internal.id,
            "user:ana",
            "Ana",
            "photo",
            NewAttachmentFile {
                name: "photo.jpg",
                mime: "image/jpeg",
                size_bytes: 128,
                sha256: &sha_image,
                blob_path: "orgs/internal/photo",
                extracted_text: None,
                extraction_status: "skipped",
            },
            None,
            None,
        )
        .expect("posts an internal image");
    let audio_post = store
        .internal_chat()
        .post_file(
            ready.org.id,
            internal.id,
            "user:ana",
            "Ana",
            "voice",
            NewAttachmentFile {
                name: "voice.ogg",
                mime: "audio/ogg",
                size_bytes: 256,
                sha256: &sha_audio,
                blob_path: "orgs/internal/voice",
                extracted_text: None,
                extraction_status: "skipped",
            },
            None,
            None,
        )
        .expect("posts an internal audio");
    let listed = store
        .internal_chat()
        .messages(ready.org.id, internal.id, "user:ana", Page::with_limit(50))
        .expect("reloads the internal messages");
    let reloaded_image = listed
        .iter()
        .find(|message| message.id == image_post.id)
        .expect("reloaded image message");
    assert_eq!(reloaded_image.attachments[0].kind, "image");
    let reloaded_audio = listed
        .iter()
        .find(|message| message.id == audio_post.id)
        .expect("reloaded audio message");
    assert_eq!(reloaded_audio.attachments[0].kind, "audio");
    let raw_image_kind: String = scenario
        .connection()
        .query_row(
            "SELECT kind FROM attachments WHERE id = ?1",
            [image_post.attachments[0].id.to_string()],
            |row| row.get(0),
        )
        .expect("reads raw kind");
    assert_eq!(raw_image_kind, "image");

    let image_conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000120");
    let image_message = store
        .messages()
        .write_with_attachments(
            ready.org.id,
            NewMessage {
                conversation_id: image_conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "photo".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-KIND-IMAGE".to_owned()),
                turn_id: None,
            },
            &[NewChannelAttachment {
                name: "photo.jpg".to_owned(),
                mime: "image/jpeg".to_owned(),
                size_bytes: 128,
                sha256: sha(34),
                blob_path: "orgs/photo".to_owned(),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(T0),
            }],
        )
        .expect("writes the image message");
    let image_attachment = store
        .messages()
        .attachments(ready.org.id, image_message.id)
        .expect("lists image attachments")[0]
        .id;
    let audio_conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000121");
    store
        .messages()
        .write_with_attachments(
            ready.org.id,
            NewMessage {
                conversation_id: audio_conversation,
                direction: Direction::Inbound,
                role: Role::User,
                origin: Origin::Agent,
                author_name: None,
                text: "voice".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-KIND-AUDIO".to_owned()),
                turn_id: None,
            },
            &[NewChannelAttachment {
                name: "voice.ogg".to_owned(),
                mime: "audio/ogg".to_owned(),
                size_bytes: 256,
                sha256: sha(35),
                blob_path: "orgs/voice".to_owned(),
                extracted_text: None,
                extraction_status: "skipped",
                stored_at: Some(T0),
            }],
        )
        .expect("writes the audio message");
    let (_, last_messages, _) = store
        .conversations()
        .assignments_and_last_messages(ready.org.id, &[image_conversation, audio_conversation])
        .expect("reads last messages");
    let image_media = last_messages
        .get(&image_conversation)
        .and_then(|message| message.media.as_ref())
        .expect("image last message media");
    assert_eq!(image_media.kind, "image");
    assert_eq!(image_media.name, "photo.jpg");
    let audio_media = last_messages
        .get(&audio_conversation)
        .and_then(|message| message.media.as_ref())
        .expect("audio last message media");
    assert_eq!(audio_media.kind, "audio");
    assert_eq!(audio_media.name, "voice.ogg");

    scenario
        .connection()
        .execute(
            "UPDATE attachments SET kind = 'document' WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![ready.org.id.to_string(), image_attachment.to_string()],
        )
        .expect("simulates a pre-43 row");
    let legacy = store
        .media()
        .attachment(ready.org.id, image_attachment)
        .expect("reads legacy attachment")
        .expect("legacy attachment exists");
    assert_eq!(legacy.kind, "image");
    let raw_legacy_kind: String = scenario
        .connection()
        .query_row(
            "SELECT kind FROM attachments WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![ready.org.id.to_string(), image_attachment.to_string()],
            |row| row.get(0),
        )
        .expect("reads raw legacy kind");
    assert_eq!(
        raw_legacy_kind, "document",
        "the fallback does not rewrite stored rows"
    );
    let (_, last_messages, _) = store
        .conversations()
        .assignments_and_last_messages(ready.org.id, &[image_conversation])
        .expect("reads legacy last messages");
    assert_eq!(
        last_messages
            .get(&image_conversation)
            .and_then(|message| message.media.as_ref())
            .expect("legacy media")
            .kind,
        "image"
    );

    let human_conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000122");
    let human = match store
        .messages()
        .record_human_file(
            ready.org.id,
            human_conversation,
            NewHumanFile {
                client_message_id: "human-image-1",
                author_id: "user:ana",
                author_name: "Ana",
                caption: "photo",
                file: NewAttachmentFile {
                    name: "photo.jpg",
                    mime: "image/jpeg",
                    size_bytes: 64,
                    sha256: &sha(36),
                    blob_path: "orgs/human/photo",
                    extracted_text: None,
                    extraction_status: "skipped",
                },
                stored_at: Some(T0),
            },
            None,
        )
        .expect("records the human file")
    {
        HumanMessageOutcome::Stored(recording) => recording.message,
        other => panic!("expected stored human file, got {other:?}"),
    };
    assert_eq!(
        store
            .messages()
            .attachments(ready.org.id, human.id)
            .expect("lists human attachments")[0]
            .kind,
        "image"
    );

    let outbox_conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000123");
    let turn = store
        .turns()
        .start(ready.org.id, outbox_conversation, Some(ready.agent))
        .expect("starts the outbox turn");
    let outbox_sha = sha(37);
    store
        .outbox()
        .enqueue(
            ready.org.id,
            NewOutboxItem {
                conversation_id: outbox_conversation,
                turn_id: turn.id,
                seq: 7,
                kind: "file".to_owned(),
                content_json: json!({
                    "blob_ref": format!("{}/photo", ready.org.id),
                    "file_id": "0190a1f6-a5cd-7000-8000-000000000011",
                    "name": "photo.jpg",
                    "mime": "image/jpeg",
                    "size_bytes": 96,
                    "sha256": outbox_sha
                })
                .to_string(),
            },
        )
        .expect("queues the file output");
    let (outbox_message, _) = store
        .messages()
        .write_with_output(
            ready.org.id,
            NewMessage {
                conversation_id: outbox_conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "sending".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-KIND-OUTBOX".to_owned()),
                turn_id: Some(turn.id),
            },
            NewOutboxItem {
                conversation_id: outbox_conversation,
                turn_id: turn.id,
                seq: 8,
                kind: "text".to_owned(),
                content_json: json!({ "text": "sending" }).to_string(),
            },
        )
        .expect("writes the reply linked to the outbox file");
    let linked = store
        .messages()
        .attachments(ready.org.id, outbox_message.id)
        .expect("lists outbox attachments");
    assert_eq!(linked.len(), 1);
    assert_eq!(linked[0].kind, "image");
}

#[test]
fn transcription_eligibility_follows_the_final_kind_and_clears_impossible_pending_states() {
    let scenario = Scenario::new("eligibility");
    let store = scenario.store();
    let ready = ready(&scenario, "eligibility");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000130");

    let declared_audio = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-DECLARED-AUDIO",
        "declared.ogg",
        "audio/ogg",
    );
    let declared_attachment = store
        .messages()
        .attachments(ready.org.id, declared_audio.id)
        .expect("lists")[0]
        .id;
    let initial = store
        .media()
        .attachment(ready.org.id, declared_attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(
        initial.transcription_status, "none",
        "pending rows wait for the final kind before scheduling transcription"
    );
    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            declared_attachment,
            MediaWorkKind::Download,
            "downloader",
            now + 5_000,
        )
        .expect("reserve declared audio")
        .expect("reserved");
    let reclassified = store
        .media()
        .complete_download(
            &lease,
            DownloadedMedia {
                name: None,
                mime: "image/png".to_owned(),
                size_bytes: 64,
                sha256: sha(38),
                blob_path: "orgs/declared".to_owned(),
                kind: "image".to_owned(),
                voice: false,
                forwarded: false,
                dangerous: false,
                duration_ms: None,
                stored_at: None,
            },
        )
        .expect("completes with a non-audio final kind");
    assert_eq!(reclassified.kind, "image");
    assert_eq!(reclassified.transcription_status, "none");
    assert!(
        store
            .media()
            .pending_transcriptions(ready.org.id, 10, scenario.now())
            .expect("pending transcriptions")
            .is_empty()
    );
    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                declared_attachment,
                MediaWorkKind::Transcription,
                "transcriber",
                scenario.now() + 5_000,
            )
            .expect("reserve non-audio transcription")
            .is_none()
    );

    let final_audio = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-FINAL-AUDIO",
        "real.ogg",
        "audio/ogg",
    );
    let final_attachment = store
        .messages()
        .attachments(ready.org.id, final_audio.id)
        .expect("lists")[0]
        .id;
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            final_attachment,
            MediaWorkKind::Download,
            "downloader",
            scenario.now() + 5_000,
        )
        .expect("reserve audio")
        .expect("reserved");
    let audio = store
        .media()
        .complete_download(
            &lease,
            DownloadedMedia {
                name: None,
                mime: "audio/ogg".to_owned(),
                size_bytes: 1024,
                sha256: sha(39),
                blob_path: "orgs/audio".to_owned(),
                kind: "audio".to_owned(),
                voice: true,
                forwarded: false,
                dangerous: false,
                duration_ms: Some(3_000),
                stored_at: None,
            },
        )
        .expect("completes an audio download");
    assert_eq!(audio.transcription_status, "pending");
    assert_eq!(
        store
            .media()
            .pending_transcriptions(ready.org.id, 10, scenario.now())
            .expect("pending transcriptions"),
        vec![final_attachment]
    );
    assert!(
        store
            .media()
            .reserve(
                ready.org.id,
                final_attachment,
                MediaWorkKind::Transcription,
                "transcriber",
                scenario.now() + 5_000,
            )
            .expect("reserve audio transcription")
            .is_some()
    );

    let legacy_pending = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-LEGACY-PENDING",
        "legacy.ogg",
        "audio/ogg",
    );
    let legacy_attachment = store
        .messages()
        .attachments(ready.org.id, legacy_pending.id)
        .expect("lists")[0]
        .id;
    scenario
        .connection()
        .execute(
            "UPDATE attachments SET transcription_status = 'pending' WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![ready.org.id.to_string(), legacy_attachment.to_string()],
        )
        .expect("simulates an impossible pending transcription before download failure");
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            legacy_attachment,
            MediaWorkKind::Download,
            "downloader",
            scenario.now() + 5_000,
        )
        .expect("reserve legacy row")
        .expect("reserved");
    store
        .media()
        .fail_download(&lease, "expired", None)
        .expect("fails permanently");
    let failed = store
        .media()
        .attachment(ready.org.id, legacy_attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(failed.media_state, "failed");
    assert_eq!(failed.media_reason.as_deref(), Some("expired"));
    assert_eq!(failed.transcription_status, "none");
}

#[test]
fn a_late_worker_cannot_write_after_its_lease_expires_without_reclaim() {
    let scenario = Scenario::new("late-lease");
    let store = scenario.store();
    let ready = ready(&scenario, "late-lease");
    let conversation = new_conversation(store, ready.org.id, ready.agent, "5511000000140");
    let message = message_with_pending(
        store,
        ready.org.id,
        conversation,
        "MSG-LATE-LEASE",
        "late.jpg",
        "image/jpeg",
    );
    let attachment = store
        .messages()
        .attachments(ready.org.id, message.id)
        .expect("lists")[0]
        .id;
    let now = scenario.now();
    let lease = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "worker-a",
            now + 1_000,
        )
        .expect("reserve")
        .expect("reserved");
    scenario.set_now(now + 1_000);
    let late_completion = store.media().complete_download(
        &lease,
        DownloadedMedia {
            name: None,
            mime: "image/jpeg".to_owned(),
            size_bytes: 10,
            sha256: sha(40),
            blob_path: "orgs/late".to_owned(),
            kind: "image".to_owned(),
            voice: false,
            forwarded: false,
            dangerous: false,
            duration_ms: None,
            stored_at: None,
        },
    );
    assert!(matches!(
        late_completion,
        Err(StoreError::Domain(poph_types::DomainError::Conflict { .. }))
    ));
    let late_failure = store
        .media()
        .fail_download(&lease, "download_failed", Some(now + 2_000));
    assert!(matches!(
        late_failure,
        Err(StoreError::Domain(poph_types::DomainError::Conflict { .. }))
    ));
    let unchanged = store
        .media()
        .attachment(ready.org.id, attachment)
        .expect("reads")
        .expect("exists");
    assert_eq!(unchanged.media_state, "pending");
    assert_eq!(unchanged.sha256, "");
    assert_eq!(unchanged.lease_until, Some(now + 1_000));
    let next = store
        .media()
        .reserve(
            ready.org.id,
            attachment,
            MediaWorkKind::Download,
            "worker-b",
            now + 3_000,
        )
        .expect("reserve expired lease")
        .expect("the expired lease is available without reclaim");
    assert_eq!(next.worker, "worker-b");
}
