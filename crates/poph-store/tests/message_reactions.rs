use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::backup::ImportTarget;
use poph_store::backup_document::{document, read_document};
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Conversation, IntegrationChange, MessageReactions, NewAgent, NewChannelInboxItem,
    NewConversation, NewDeviceMessage, NewHumanMessage, NewMessage, NewOrg, NewOutboxItem,
    NewReaction, Origin, REACTION_PENDING_TTL_MS, ReactionApply, ReactionApplyOutcome,
    ReactionChatScope, ReactionSource, ReactorKind, ReceivedFromDevice, Store, TimestampPrecision,
    file_version,
};
use poph_types::{AgentId, ConversationId, IntegrationId, MessageId, OrgId};

#[path = "../examples/seed_self_fixture.rs"]
mod seed;

const MIGRATION: &str = "0037_message_reactions";
const TARGET_VERSION: u32 = 40;
const PEER: &str = "5511000000000";
const OTHER_PEER: &str = "5511999990000";
const PHONE: &str = "5511000000000";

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
            std::env::temp_dir().join(format!("poph-reactions-{label}-{}-{n}", std::process::id()));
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

    fn harness(&self) -> PathBuf {
        self.folder.join("harness.db")
    }

    fn rag(&self) -> PathBuf {
        self.folder.join("rag.db")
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
    agent: AgentId,
    integration: IntegrationId,
}

fn prepare(store: &Store, slug: &str, phone: &str) -> Ready {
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
    store
        .update_integration(
            org,
            agent,
            integration,
            IntegrationChange {
                version: admin.version,
                status: None,
                state: Some("connected"),
                configuration: Some(&serde_json::json!({ "phone": phone })),
                secrets: None,
            },
        )
        .expect("connects the integration");
    Ready {
        org,
        agent,
        integration,
    }
}

fn conversation(store: &Store, ready: &Ready, peer: &str) -> Conversation {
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

fn device(store: &Store, ready: &Ready, peer: &str, external_id: &str) -> ReceivedFromDevice {
    store
        .inbox()
        .receive_from_device(
            ready.org,
            NewDeviceMessage {
                integration_id: ready.integration,
                agent_id: ready.agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "whatsapp".to_owned(),
                peer: peer.to_owned(),
                external_id: external_id.to_owned(),
                text: "hello".to_owned(),
            },
        )
        .expect("records the device message")
}

fn channel(
    store: &Store,
    ready: &Ready,
    peer: &str,
    external_id: &str,
    remote_jid: &str,
    from_me: bool,
    sender: Option<&str>,
) -> poph_store::ReceivedWithMessage {
    let event = serde_json::json!({
        "integration": ready.integration.to_string(),
        "external_id": external_id,
        "peer": peer,
        "sender": sender,
        "text": "hello",
        "attachments": [],
        "occurred_at": 1,
        "metadata": {
            "canal": "whatsapp",
            "remote_jid": remote_jid,
            "from_me": from_me,
            "grupo": sender.is_some(),
            "instance": "fixture",
        },
    });
    store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                agent_id: ready.agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "whatsapp".to_owned(),
                external_id: external_id.to_owned(),
                peer: peer.to_owned(),
                event_json: event.to_string(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("records the channel message")
}

struct React {
    integration: IntegrationId,
    chat: String,
    target: String,
    reactor: String,
    kind: ReactorKind,
    name: Option<String>,
    alias: Option<String>,
    emoji: String,
    ts: i64,
    precision: TimestampPrecision,
    event: String,
    source: ReactionSource,
    operator: Option<(String, String)>,
    requested: Option<i64>,
}

impl React {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ready: &Ready,
        chat: &str,
        target: &str,
        reactor: &str,
        kind: ReactorKind,
        emoji: &str,
        ts: i64,
        event: &str,
    ) -> Self {
        Self {
            integration: ready.integration,
            chat: chat.to_owned(),
            target: target.to_owned(),
            reactor: reactor.to_owned(),
            kind,
            name: None,
            alias: None,
            emoji: emoji.to_owned(),
            ts,
            precision: TimestampPrecision::Millisecond,
            event: event.to_owned(),
            source: ReactionSource::Webhook,
            operator: None,
            requested: None,
        }
    }

    fn name(mut self, name: &str) -> Self {
        self.name = Some(name.to_owned());
        self
    }

    fn alias(mut self, alias: &str) -> Self {
        self.alias = Some(alias.to_owned());
        self
    }

    fn integration(mut self, integration: IntegrationId) -> Self {
        self.integration = integration;
        self
    }

    fn seconds(mut self) -> Self {
        self.precision = TimestampPrecision::Second;
        self
    }

    fn console(mut self, actor: &str, name: &str, requested: i64) -> Self {
        self.source = ReactionSource::Console;
        self.operator = Some((actor.to_owned(), name.to_owned()));
        self.requested = Some(requested);
        self
    }

    fn reconciliation(mut self) -> Self {
        self.source = ReactionSource::Reconciliation;
        self
    }

    fn apply(&self, store: &Store, org: OrgId) -> ReactionApply {
        let actor = self.operator.as_ref().map(|value| value.0.as_str());
        let name = self.operator.as_ref().map(|value| value.1.as_str());
        store
            .reactions()
            .apply(
                org,
                NewReaction {
                    integration_id: self.integration,
                    chat_key: &self.chat,
                    chat_alias: self.alias.as_deref(),
                    target_external_id: &self.target,
                    reactor_key: &self.reactor,
                    reactor_kind: self.kind,
                    reactor_alias: None,
                    reactor_name: self.name.as_deref(),
                    emoji: &self.emoji,
                    source_ts_ms: self.ts,
                    source_ts_precision: self.precision,
                    source_event_id: &self.event,
                    operator_actor_id: actor,
                    operator_name: name,
                    source: self.source,
                    requested_at_ms: self.requested,
                },
            )
            .expect("applies the reaction")
    }
}

fn view(
    store: &Store,
    org: OrgId,
    conversation: ConversationId,
    message: MessageId,
) -> MessageReactions {
    store
        .reactions()
        .reactions_for(org, conversation, &[message])
        .expect("reads the reactions")
        .remove(&message)
        .expect("a view for the message")
}

fn connection(store: &Store) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(store.harness_path()).expect("opens for checks");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("enables foreign keys");
    conn
}

fn scalar(conn: &rusqlite::Connection, sql: &str, parameters: impl rusqlite::Params) -> i64 {
    conn.query_row(sql, parameters, |row| row.get(0))
        .expect("reads the count")
}

fn row_text(conn: &rusqlite::Connection, sql: &str, id: &str) -> String {
    conn.query_row(sql, [id], |row| {
        let mut values = Vec::new();
        for index in 0..row.as_ref().column_count() {
            let value = match row.get_ref(index)? {
                rusqlite::types::ValueRef::Null => "NULL".to_owned(),
                rusqlite::types::ValueRef::Integer(number) => number.to_string(),
                rusqlite::types::ValueRef::Real(number) => number.to_string(),
                rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
                rusqlite::types::ValueRef::Blob(_) => "<blob>".to_owned(),
            };
            values.push(value);
        }
        Ok(values.join("|"))
    })
    .expect("reads the row")
}

fn reaction_events(store: &Store, org: OrgId) -> Vec<poph_store::OrgEvent> {
    store
        .org_events()
        .list_since(org, None, 1000)
        .expect("lists events")
        .into_iter()
        .filter(|event| event.kind == "message.reactions")
        .collect()
}

fn totals(reactions: &MessageReactions) -> u64 {
    reactions.reactions.iter().map(|group| group.count).sum()
}

fn group(reactions: &MessageReactions, emoji: &str) -> Option<(u64, Vec<String>)> {
    reactions
        .reactions
        .iter()
        .find(|group| group.emoji == emoji)
        .map(|group| {
            (
                group.count,
                group
                    .reactors
                    .iter()
                    .map(|actor| {
                        actor
                            .name
                            .clone()
                            .unwrap_or_else(|| format!("{:?}", actor.kind))
                    })
                    .collect(),
            )
        })
}

#[test]
fn migration_backfill_and_fresh_schema_converge() {
    let scenario = Scenario::new("migration", 1_000);
    let store = scenario.store();
    let fresh = connection(store);
    let fresh_schema = schema(&fresh);
    drop(fresh);

    let ready = prepare(store, "migration", PHONE);
    let target = conversation(store, &ready, PEER);
    let baseline = device(store, &ready, PEER, "MSG-DEVICE");
    assert_eq!(baseline.conversation, target.id);
    assert_eq!(
        file_version(&scenario.harness()).expect("version"),
        Some(TARGET_VERSION)
    );
    assert_eq!(
        HARNESS_MIGRATIONS.last().expect("last").version,
        TARGET_VERSION
    );
    assert_eq!(
        HARNESS_MIGRATIONS
            .iter()
            .find(|migration| migration.name == MIGRATION)
            .expect("registered")
            .version,
        37
    );

    let old = old_database("backfill", 2_000);
    let old_conn = rusqlite::Connection::open(old.join("harness.db")).expect("opens");
    old_conn
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("pragmas");
    migrate(
        &old_conn,
        "harness.db",
        &old.join("harness.db"),
        HARNESS_MIGRATIONS,
        3_000,
    )
    .expect("migrates the old database");
    assert_eq!(
        file_version(&old.join("harness.db")).expect("version"),
        Some(TARGET_VERSION)
    );
    assert_eq!(schema(&old_conn), fresh_schema);
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-IN'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'client-in'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT from_me FROM message_channel_refs WHERE external_id = 'MSG-DEV'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-OUT'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id IN ('MSG-A', 'MSG-B')",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-HUM'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'client-out'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'SITE-1'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT from_me FROM message_channel_refs WHERE external_id = 'MSG-FROM-ME'",
            []
        ),
        1,
        "an inbound message accepted from the account keeps from_me = 1"
    );
    let unsent_id = "0192f4b0-0000-7000-8000-0000000000f4".to_owned();
    assert_eq!(
        scalar(
            &old_conn,
            "SELECT count(*) FROM outbox WHERE id = ?1 AND message_id = 'm-unsent'",
            [unsent_id.clone()]
        ),
        1,
        "the migration links an unambiguous unsent outbox row to its message"
    );
    let messages = {
        let mut statement = old_conn
            .prepare("SELECT external_id FROM message_channel_refs ORDER BY external_id")
            .expect("prepares");
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("queries")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("reads")
    };
    assert_eq!(
        messages,
        vec!["MSG-DEV", "MSG-FROM-ME", "MSG-HUM", "MSG-IN", "MSG-OUT"]
    );
    drop(old_conn);

    let store = Store::open_at(&old.join("harness.db"), &old.join("rag.db"))
        .expect("opens the migrated database");
    let org_id: OrgId = "0192f4b0-0000-7000-8000-0000000000aa"
        .parse()
        .expect("org id");
    let outbox_id: poph_types::OutboxId = unsent_id.parse().expect("outbox id");
    store
        .outbox()
        .confirm_send_with_id(org_id, outbox_id, Some("MSG-UNSENT"))
        .expect("confirms the row that predates the migration");
    let conn = connection(&store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs
              WHERE external_id = 'MSG-UNSENT' AND message_id = 'm-unsent'",
            []
        ),
        1,
        "the late confirmation records the WhatsApp id of the pre-upgrade row"
    );
}

fn schema(conn: &rusqlite::Connection) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT type, name, tbl_name, COALESCE(sql, '')
               FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'
              ORDER BY type, name",
        )
        .expect("prepares the schema query");
    statement
        .query_map([], |row| {
            Ok(format!(
                "{}|{}|{}|{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?
            ))
        })
        .expect("queries the schema")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("reads the schema")
}

fn old_database(label: &str, now: i64) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!(
        "poph-reactions-old-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the folder");
    let harness = folder.join("harness.db");
    let up_to = HARNESS_MIGRATIONS
        .iter()
        .position(|migration| migration.name == MIGRATION)
        .expect("the migration is registered");
    let conn = rusqlite::Connection::open(&harness).expect("opens the old database");
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .expect("pragmas");
    migrate(
        &conn,
        "harness.db",
        &harness,
        &HARNESS_MIGRATIONS[..up_to],
        now,
    )
    .expect("migrates up to the previous version");
    let org = "0192f4b0-0000-7000-8000-0000000000aa";
    let agent = "0192f4b0-0000-7000-8000-0000000000ab";
    let whatsapp = "0192f4b0-0000-7000-8000-0000000000ac";
    let site = "0192f4b0-0000-7000-8000-0000000000ad";
    let chat = "0192f4b0-0000-7000-8000-0000000000c1";
    let other = "0192f4b0-0000-7000-8000-0000000000c2";
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, 'Old', 'old', 1, 1)",
        [org],
    )
    .expect("org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, 'Bia', 'bia', 'p', 'm', 1, 1)",
        [agent, org],
    )
    .expect("agent");
    for (id, kind, created) in [(whatsapp, "whatsapp", 1), (site, "site", 1)] {
        conn.execute(
            "INSERT INTO integrations
                (id, org_id, agent_id, kind, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'active', ?5, ?5)",
            rusqlite::params![id, org, agent, kind, created],
        )
        .expect("integration");
    }
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status,
             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'whatsapp', '5511000000000', 'open', 1, 1)",
        [chat, org, agent, whatsapp],
    )
    .expect("conversation");
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, channel, external_peer, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'site', 'site-peer', 'open', 1, 1)",
        [other, org, agent],
    )
    .expect("site conversation");
    let turn_in = "0192f4b0-0000-7000-8000-0000000000e1";
    let turn_ambiguous = "0192f4b0-0000-7000-8000-0000000000e2";
    let turn_human = "0192f4b0-0000-7000-8000-0000000000e3";
    let turn_unsent = "0192f4b0-0000-7000-8000-0000000000e4";
    let rows = [
        ("m-in", "in", "agent", Some("MSG-IN"), None, 100),
        ("m-client-in", "in", "human", Some("client-in"), None, 105),
        ("m-dev", "out", "device", Some("MSG-DEV"), None, 110),
        ("m-agent", "out", "agent", None, Some(turn_in), 120),
        (
            "m-ambiguous",
            "out",
            "agent",
            None,
            Some(turn_ambiguous),
            130,
        ),
        (
            "m-human",
            "out",
            "human",
            Some("client-out"),
            Some(turn_human),
            140,
        ),
        ("m-site", "in", "agent", Some("SITE-1"), None, 150),
        ("m-from-me", "in", "agent", Some("MSG-FROM-ME"), None, 155),
        ("m-unsent", "out", "agent", None, Some(turn_unsent), 160),
    ];
    for (id, direction, origin, external, turn, created) in rows {
        let conversation_id = if id == "m-site" { other } else { chat };
        conn.execute(
            "INSERT INTO messages
                (id, org_id, conversation_id, direction, role, text, external_id, turn_id,
                 created_at, origin)
             VALUES (?1, ?2, ?3, ?4, 'user', 'x', ?5, ?6, ?7, ?8)",
            rusqlite::params![
                id,
                org,
                conversation_id,
                direction,
                external,
                turn,
                created,
                origin
            ],
        )
        .expect("message");
    }
    let payload = serde_json::json!({
        "conversation": chat,
        "message": "m-from-me",
        "channel": {
            "integration": whatsapp,
            "external_id": "MSG-FROM-ME",
            "peer": "5511000000000",
            "sender": null,
            "text": "x",
            "attachments": [],
            "occurred_at": 1,
            "metadata": {
                "canal": "whatsapp",
                "remote_jid": "5511000000000@s.whatsapp.net",
                "from_me": true,
                "grupo": false,
                "instance": "old",
            },
        },
    })
    .to_string();
    conn.execute(
        "INSERT INTO inbox
            (id, org_id, integration_id, external_message_id, payload_json, received_at,
             processed_at, attempts, last_error)
         VALUES ('i-from-me', ?1, ?2, 'MSG-FROM-ME', ?3, 1, 1, 1, NULL)",
        rusqlite::params![org, whatsapp, payload],
    )
    .expect("inbox");
    for (turn, seq, external) in [
        (turn_in, 0, Some("MSG-OUT")),
        (turn_ambiguous, 0, Some("MSG-A")),
        (turn_ambiguous, 1, Some("MSG-B")),
        (turn_human, 0, Some("MSG-HUM")),
        (turn_unsent, 0, None),
    ] {
        let id = if turn == turn_unsent {
            "0192f4b0-0000-7000-8000-0000000000f4".to_owned()
        } else {
            format!("{turn}-{seq}")
        };
        let state = if external.is_some() {
            "sent"
        } else {
            "pending"
        };
        conn.execute(
            "INSERT INTO outbox
                (id, org_id, conversation_id, turn_id, seq, kind, payload_json, state,
                 attempts, created_at, external_message_id)
             VALUES (?1, ?2, ?3, ?4, ?5, 'text', '{}', ?6, 1, 1, ?7)",
            rusqlite::params![id, org, chat, turn, seq, state, external],
        )
        .expect("outbox");
    }
    drop(conn);
    folder
}

#[test]
fn same_external_id_stays_separate_across_chats_integrations_and_orgs() {
    let scenario = Scenario::new("isolation", 10_000);
    let store = scenario.store();
    let ready = prepare(store, "isolation", PHONE);
    let chat_a = conversation(store, &ready, PEER);
    let chat_b = conversation(store, &ready, OTHER_PEER);
    let message_a = device(store, &ready, PEER, "MSG-SAME").message;
    let message_b = {
        let message = store
            .messages()
            .write(
                ready.org,
                NewMessage {
                    conversation_id: chat_b.id,
                    direction: poph_store::Direction::Outbound,
                    role: poph_store::Role::Assistant,
                    text: "same id, other chat".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: Origin::Device,
                    author_name: None,
                },
            )
            .expect("records the second message");
        let conn = connection(store);
        conn.execute(
            "INSERT INTO message_channel_refs
                (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id,
                 message_id, remote_jid, from_me, participant, part_seq, created_at)
             VALUES (?1, ?2, ?3, NULL, 'MSG-SAME', ?4, ?5, NULL, 1, NULL, 0, 1)",
            rusqlite::params![
                ready.org.to_string(),
                ready.integration.to_string(),
                OTHER_PEER,
                chat_b.id.to_string(),
                message.id.to_string()
            ],
        )
        .expect("inserts the second reference");
        message
    };
    assert_eq!(message_a.conversation_id, chat_a.id);
    React::new(
        &ready,
        PEER,
        "MSG-SAME",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-A",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        OTHER_PEER,
        "MSG-SAME",
        "account",
        ReactorKind::Account,
        "❤️",
        1_000,
        "EV-B",
    )
    .apply(store, ready.org);
    assert_eq!(
        group(&view(store, ready.org, chat_a.id, message_a.id), "👍").map(|g| g.0),
        Some(1)
    );
    assert_eq!(totals(&view(store, ready.org, chat_a.id, message_a.id)), 1);
    assert_eq!(
        group(&view(store, ready.org, chat_b.id, message_b.id), "❤️").map(|g| g.0),
        Some(1)
    );

    let second = store
        .create_integration(
            ready.org,
            ready.agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
        )
        .expect("creates the second integration");
    let second_integration: IntegrationId = second.id.parse().expect("second integration id");
    store
        .update_integration(
            ready.org,
            ready.agent,
            second_integration,
            IntegrationChange {
                version: second.version,
                status: None,
                state: Some("connected"),
                configuration: Some(&serde_json::json!({ "phone": PHONE })),
                secrets: None,
            },
        )
        .expect("connects the second integration");
    let same_org = device_with(
        store,
        ready.org,
        ready.agent,
        second_integration,
        PEER,
        "MSG-SAME",
    );
    React::new(
        &ready,
        PEER,
        "MSG-SAME",
        "account",
        ReactorKind::Account,
        "😂",
        1_000,
        "EV-C",
    )
    .integration(second_integration)
    .apply(store, ready.org);
    assert_eq!(
        group(
            &view(store, ready.org, same_org.conversation, same_org.message.id),
            "😂"
        )
        .map(|g| g.0),
        Some(1)
    );
    assert_eq!(totals(&view(store, ready.org, chat_a.id, message_a.id)), 1);

    let other_ready = prepare(store, "isolation-2", PHONE);
    let other_chat = conversation(store, &other_ready, PEER);
    let other_message = device(store, &other_ready, PEER, "MSG-SAME").message;
    React::new(
        &other_ready,
        PEER,
        "MSG-SAME",
        "account",
        ReactorKind::Account,
        "😮",
        1_000,
        "EV-D",
    )
    .apply(store, other_ready.org);
    assert_eq!(
        group(
            &view(store, other_ready.org, other_chat.id, other_message.id),
            "😮"
        )
        .map(|g| g.0),
        Some(1)
    );
    assert_eq!(totals(&view(store, ready.org, chat_a.id, message_a.id)), 1);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-SAME'",
            []
        ),
        4
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-SAME'",
            []
        ),
        4
    );
}

fn device_with(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    peer: &str,
    external_id: &str,
) -> ReceivedFromDevice {
    store
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                agent_id: agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "whatsapp".to_owned(),
                peer: peer.to_owned(),
                external_id: external_id.to_owned(),
                text: "hello".to_owned(),
            },
        )
        .expect("records the device message on the chosen integration")
}

#[test]
fn multi_reactor_counts_group_without_vs16() {
    let scenario = Scenario::new("aggregate", 20_000);
    let store = scenario.store();
    let ready = prepare(store, "aggregate", PHONE);
    let target = device(store, &ready, PEER, "MSG-AGG");
    let chat = target.conversation;
    let message = target.message.id;

    React::new(
        &ready,
        PEER,
        "MSG-AGG",
        "account",
        ReactorKind::Account,
        "❤",
        1_000,
        "EV-1",
    )
    .name("POP")
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-AGG",
        "contact",
        ReactorKind::Contact,
        "❤️",
        1_100,
        "EV-2",
    )
    .name("Ana")
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-AGG",
        "participant:1",
        ReactorKind::Participant,
        "👍",
        1_200,
        "EV-3",
    )
    .name("Bia")
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-AGG",
        "participant:2",
        ReactorKind::Participant,
        "👍",
        1_300,
        "EV-4",
    )
    .apply(store, ready.org);

    let reactions = view(store, ready.org, chat, message);
    assert_eq!(reactions.reactions.len(), 2);
    let heart = reactions
        .reactions
        .iter()
        .find(|group| group.emoji == "❤️")
        .expect("one heart group");
    assert_eq!(heart.count, 2);
    assert_eq!(heart.reactors.len(), 2);
    let thumbs = reactions
        .reactions
        .iter()
        .find(|group| group.emoji == "👍")
        .expect("one thumb group");
    assert_eq!(thumbs.count, 2);
    let unnamed = thumbs
        .reactors
        .iter()
        .find(|actor| actor.kind == ReactorKind::Participant && actor.name.is_none())
        .expect("the unnamed participant");
    assert_eq!(unnamed.participant_number, Some(2));
    assert_eq!(totals(&reactions), 4);
    assert_eq!(
        reactions
            .reactions
            .iter()
            .find(|group| group.emoji == "❤️")
            .expect("heart")
            .reactors
            .iter()
            .filter(|actor| actor.kind == ReactorKind::Account)
            .count(),
        1
    );
}

#[test]
fn every_delivery_order_converges_and_duplicates_are_noops() {
    let events = [
        ("EV-ADD", "👍", 1_000),
        ("EV-CHANGE", "❤️", 2_000),
        ("EV-REMOVE", "", 3_000),
    ];
    let permutations = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for (index, order) in permutations.into_iter().enumerate() {
        let scenario = Scenario::new(&format!("perm-{index}"), 30_000);
        let store = scenario.store();
        let ready = prepare(store, &format!("perm-{index}"), PHONE);
        let target = device(store, &ready, PEER, "MSG-PERM");
        for position in order {
            let (event, emoji, ts) = events[position];
            let reaction = React::new(
                &ready,
                PEER,
                "MSG-PERM",
                "account",
                ReactorKind::Account,
                emoji,
                ts,
                event,
            );
            reaction.apply(store, ready.org);
            reaction.apply(store, ready.org);
        }
        let reactions = view(store, ready.org, target.conversation, target.message.id);
        assert_eq!(totals(&reactions), 0, "order {order:?}");
        assert!(reactions.reactions.is_empty(), "order {order:?}");
        let conn = connection(store);
        assert_eq!(
            scalar(
                &conn,
                "SELECT count(*) FROM message_reaction_events WHERE target_external_id = 'MSG-PERM'",
                []
            ),
            3
        );
        assert_eq!(
            scalar(
                &conn,
                "SELECT count(*) FROM message_reactions
                  WHERE target_external_id = 'MSG-PERM' AND emoji = ''",
                []
            ),
            1
        );
    }
}

#[test]
fn same_second_and_equal_millisecond_are_deterministic() {
    let scenario = Scenario::new("precision", 40_000);
    let store = scenario.store();
    let ready = prepare(store, "precision", PHONE);
    let target = device(store, &ready, PEER, "MSG-PRECISION");
    let chat = target.conversation;
    let message = target.message.id;

    React::new(
        &ready,
        PEER,
        "MSG-PRECISION",
        "account",
        ReactorKind::Account,
        "👍",
        1_797_226_636_743,
        "EV-MS",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-PRECISION",
        "account",
        ReactorKind::Account,
        "❤️",
        1_797_226_636_000,
        "EV-SECOND",
    )
    .seconds()
    .apply(store, ready.org);
    let reactions = view(store, ready.org, chat, message);
    assert_eq!(group(&reactions, "👍").map(|group| group.0), Some(1));
    assert!(group(&reactions, "❤️").is_none());

    let target = device(store, &ready, PEER, "MSG-PRECISION-2");
    React::new(
        &ready,
        PEER,
        "MSG-PRECISION-2",
        "account",
        ReactorKind::Account,
        "👍",
        1_797_226_637_000,
        "EV-SECOND-2",
    )
    .seconds()
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-PRECISION-2",
        "account",
        ReactorKind::Account,
        "❤️",
        1_797_226_637_600,
        "EV-MS-2",
    )
    .apply(store, ready.org);
    let reactions = view(store, ready.org, target.conversation, target.message.id);
    assert_eq!(group(&reactions, "❤️").map(|group| group.0), Some(1));

    let target = device(store, &ready, PEER, "MSG-PRECISION-3");
    React::new(
        &ready,
        PEER,
        "MSG-PRECISION-3",
        "account",
        ReactorKind::Account,
        "❤️",
        1_797_226_638_000,
        "EV-BBB",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-PRECISION-3",
        "account",
        ReactorKind::Account,
        "👍",
        1_797_226_638_000,
        "EV-AAA",
    )
    .apply(store, ready.org);
    let reactions = view(store, ready.org, target.conversation, target.message.id);
    assert_eq!(
        reactions.reactions.len(),
        1,
        "the greater envelope id wins at equal milliseconds"
    );
    assert_eq!(group(&reactions, "❤️").map(|group| group.0), Some(1));
}

#[test]
fn console_ack_wins_over_a_predating_row_and_loses_to_a_later_one() {
    let scenario = Scenario::new("console", 50_000);
    let store = scenario.store();
    let ready = prepare(store, "console", PHONE);
    let target = device(store, &ready, PEER, "MSG-CONSOLE");
    let chat = target.conversation;
    let message = target.message.id;

    React::new(
        &ready,
        PEER,
        "MSG-CONSOLE",
        "account",
        ReactorKind::Account,
        "👍",
        5_000_000,
        "EV-WEB-1",
    )
    .apply(store, ready.org);
    let ack = React::new(
        &ready,
        PEER,
        "MSG-CONSOLE",
        "account",
        ReactorKind::Account,
        "❤️",
        4_000_000,
        "EV-ACK-1",
    )
    .console("operator-1", "Ana", 50_000);
    let applied = ack.apply(store, ready.org);
    assert_eq!(applied.outcome, ReactionApplyOutcome::Applied);
    assert!(applied.visible_changed);
    let reactions = view(store, ready.org, chat, message);
    assert_eq!(group(&reactions, "❤️").map(|group| group.0), Some(1));
    let actor = reactions.reactions[0].reactors[0].clone();
    assert_eq!(actor.operator_actor_id.as_deref(), Some("operator-1"));
    assert_eq!(actor.operator_name.as_deref(), Some("Ana"));

    scenario.set_now(50_100);
    React::new(
        &ready,
        PEER,
        "MSG-CONSOLE",
        "account",
        ReactorKind::Account,
        "😂",
        6_000_000,
        "EV-WEB-2",
    )
    .apply(store, ready.org);
    let late = React::new(
        &ready,
        PEER,
        "MSG-CONSOLE",
        "account",
        ReactorKind::Account,
        "😮",
        4_500_000,
        "EV-ACK-2",
    )
    .console("operator-1", "Ana", 50_000);
    let applied = late.apply(store, ready.org);
    assert_eq!(applied.outcome, ReactionApplyOutcome::Ignored);
    let reactions = view(store, ready.org, chat, message);
    assert_eq!(group(&reactions, "😂").map(|group| group.0), Some(1));
}

#[test]
fn tombstone_blocks_a_late_older_add() {
    let scenario = Scenario::new("tombstone", 60_000);
    let store = scenario.store();
    let ready = prepare(store, "tombstone", PHONE);
    let target = device(store, &ready, PEER, "MSG-TOMB");
    React::new(
        &ready,
        PEER,
        "MSG-TOMB",
        "account",
        ReactorKind::Account,
        "👍",
        2_000,
        "EV-ADD",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-TOMB",
        "account",
        ReactorKind::Account,
        "",
        3_000,
        "EV-REMOVE",
    )
    .apply(store, ready.org);
    let late = React::new(
        &ready,
        PEER,
        "MSG-TOMB",
        "account",
        ReactorKind::Account,
        "👍",
        2_500,
        "EV-LATE",
    );
    let applied = late.apply(store, ready.org);
    assert_eq!(applied.outcome, ReactionApplyOutcome::Ignored);
    let reactions = view(store, ready.org, target.conversation, target.message.id);
    assert!(reactions.reactions.is_empty());
    let conn = connection(store);
    let emoji: String = conn
        .query_row(
            "SELECT emoji FROM message_reactions WHERE target_external_id = 'MSG-TOMB'",
            [],
            |row| row.get(0),
        )
        .expect("the tombstone");
    assert_eq!(emoji, "");
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-TOMB'",
            []
        ),
        1
    );
}

#[test]
fn early_arrival_applies_within_the_hour_and_is_dropped_after_it() {
    let scenario = Scenario::new("pending", 70_000);
    let store = scenario.store();
    let ready = prepare(store, "pending", PHONE);
    let chat = conversation(store, &ready, PEER);

    let early = React::new(
        &ready,
        PEER,
        "MSG-EARLY",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-EARLY",
    );
    assert_eq!(
        early.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-EARLY'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-EARLY'",
            []
        ),
        0
    );
    drop(conn);

    scenario.set_now(70_000 + 61_000);
    let target = device(store, &ready, PEER, "MSG-EARLY");
    assert_eq!(target.conversation, chat.id);
    let reactions = view(store, ready.org, chat.id, target.message.id);
    assert_eq!(group(&reactions, "👍").map(|group| group.0), Some(1));
    assert!(reactions.can_react);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-EARLY'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-EARLY'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-EARLY'",
            []
        ),
        1,
        "an attached hold becomes an applied reaction and keeps its ledger row"
    );
    drop(conn);
    assert_eq!(reaction_events(store, ready.org).len(), 1);

    let late = React::new(
        &ready,
        PEER,
        "MSG-EXPIRED",
        "account",
        ReactorKind::Account,
        "❤️",
        2_000,
        "EV-EXPIRED",
    );
    assert_eq!(
        late.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-EXPIRED'",
            []
        ),
        1
    );
    drop(conn);
    scenario.set_now(70_000 + 61_000 + 3_600_000 + 1_000);
    let expired = device(store, &ready, PEER, "MSG-EXPIRED");
    let reactions = view(store, ready.org, expired.conversation, expired.message.id);
    assert!(reactions.reactions.is_empty());
    assert_eq!(reaction_events(store, ready.org).len(), 1);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-EXPIRED'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-EXPIRED'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-EXPIRED'",
            []
        ),
        0,
        "an expired hold leaves no ledger row behind"
    );
    drop(conn);
    let purged = store.reactions().purge(ready.org).expect("purges");
    assert_eq!(purged.pending, 0);
}

#[test]
fn pending_hold_ledger_expires_with_the_hold() {
    let start = 170_000;
    let scenario = Scenario::new("hold-ledger", start);
    let store = scenario.store();
    let ready = prepare(store, "hold-ledger", PHONE);
    let known = device(store, &ready, PEER, "MSG-KNOWN");
    React::new(
        &ready,
        PEER,
        "MSG-KNOWN",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-KNOWN",
    )
    .apply(store, ready.org);
    let held = React::new(
        &ready,
        PEER,
        "MSG-HOLD",
        "contact",
        ReactorKind::Contact,
        "❤️",
        1_000,
        "EV-HOLD-1",
    );
    assert_eq!(
        held.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending
              WHERE target_external_id = 'MSG-HOLD' AND source_event_id = 'EV-HOLD-1'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-1'",
            []
        ),
        1
    );
    drop(conn);

    let old = React::new(
        &ready,
        PEER,
        "MSG-HOLD",
        "contact",
        ReactorKind::Contact,
        "😂",
        500,
        "EV-HOLD-0",
    );
    assert_eq!(
        old.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Ignored
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-0'",
            []
        ),
        0,
        "a superseded hold writes no ledger row"
    );
    drop(conn);

    let newer = React::new(
        &ready,
        PEER,
        "MSG-HOLD",
        "contact",
        ReactorKind::Contact,
        "❤️",
        2_000,
        "EV-HOLD-2",
    );
    assert_eq!(
        newer.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending
              WHERE target_external_id = 'MSG-HOLD' AND source_event_id = 'EV-HOLD-2'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-1'",
            []
        ),
        0,
        "a replaced hold removes the previous hold's ledger row"
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-2'",
            []
        ),
        1
    );
    drop(conn);

    assert_eq!(
        newer.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Duplicate
    );

    scenario.set_now(start + REACTION_PENDING_TTL_MS + 1);
    let renewal = React::new(
        &ready,
        PEER,
        "MSG-HOLD",
        "contact",
        ReactorKind::Contact,
        "😮",
        3_000,
        "EV-HOLD-3",
    );
    assert_eq!(
        renewal.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending
              WHERE target_external_id = 'MSG-HOLD' AND source_event_id = 'EV-HOLD-2'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-2'",
            []
        ),
        0,
        "the expired hold's ledger row is purged with the hold"
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-3'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-KNOWN'",
            []
        ),
        1
    );
    drop(conn);

    scenario.set_now(start + 2 * REACTION_PENDING_TTL_MS + 2);
    let purged = store
        .reactions()
        .purge(ready.org)
        .expect("purges the expiry");
    assert!(purged.pending >= 1);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-HOLD'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-HOLD-3'",
            []
        ),
        0,
        "the hold and its ledger row expire together"
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-KNOWN'",
            []
        ),
        1,
        "the applied reaction's ledger row keeps its 30 day retention"
    );
    drop(conn);
    let reactions = view(store, ready.org, known.conversation, known.message.id);
    assert_eq!(group(&reactions, "👍").map(|group| group.0), Some(1));

    scenario.set_now(start + 31 * 24 * 60 * 60 * 1000);
    store
        .reactions()
        .purge(ready.org)
        .expect("purges the aged ledger");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE source_event_id = 'EV-KNOWN'",
            []
        ),
        0,
        "the applied ledger still ages out at 30 days"
    );
}

#[test]
fn unknown_targets_are_dropped_outside_a_known_chat_or_by_reconciliation() {
    let scenario = Scenario::new("unknown", 80_000);
    let store = scenario.store();
    let ready = prepare(store, "unknown", PHONE);

    let outside = React::new(
        &ready,
        PEER,
        "MSG-UNKNOWN",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-OUTSIDE",
    );
    assert_eq!(
        outside.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Dropped
    );
    let conn = connection(store);
    for table in [
        "message_channel_refs",
        "message_reactions",
        "message_reaction_events",
        "message_reaction_pending",
        "message_reaction_dirty_chats",
    ] {
        assert_eq!(
            scalar(&conn, &format!("SELECT count(*) FROM {table}"), []),
            0,
            "a dropped delivery left a row in {table}"
        );
    }
    drop(conn);

    conversation(store, &ready, PEER);
    let retried = outside.apply(store, ready.org);
    assert_eq!(
        retried.outcome,
        ReactionApplyOutcome::Pending,
        "a dropped delivery is not sticky and can be held once the chat exists"
    );
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-UNKNOWN'",
            []
        ),
        1
    );
    drop(conn);

    let reconciliation = React::new(
        &ready,
        PEER,
        "MSG-RECON",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-RECON",
    )
    .reconciliation();
    assert_eq!(
        reconciliation.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Dropped
    );
    let conn = connection(store);
    for table in ["message_reactions", "message_reaction_events"] {
        assert_eq!(
            scalar(
                &conn,
                &format!("SELECT count(*) FROM {table} WHERE target_external_id = 'MSG-RECON'"),
                []
            ),
            0,
            "reconciliation stored a row for an unknown target in {table}"
        );
    }
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE target_external_id = 'MSG-RECON'",
            []
        ),
        0
    );
}

#[test]
fn chat_alias_is_persisted_on_refs_and_pending_and_used_by_the_chat_lookup() {
    let scenario = Scenario::new("alias", 85_000);
    let store = scenario.store();
    let ready = prepare(store, "alias", PHONE);
    let target = device(store, &ready, PEER, "MSG-ALIAS");
    let alias = "100000000000001@lid";
    let reaction = React::new(
        &ready,
        PEER,
        "MSG-ALIAS",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-ALIAS",
    )
    .alias(alias);
    assert_eq!(
        reaction.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Applied
    );
    let conn = connection(store);
    let stored: Option<String> = conn
        .query_row(
            "SELECT chat_alias FROM message_channel_refs WHERE external_id = 'MSG-ALIAS'",
            [],
            |row| row.get(0),
        )
        .expect("the ref");
    assert_eq!(stored.as_deref(), Some(alias));
    drop(conn);

    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects the chats");
    let chat = chats
        .iter()
        .find(|chat| chat.conversation_id == target.conversation)
        .expect("the chat is selected");
    assert_eq!(chat.chat_alias.as_deref(), Some(alias));

    let pending = React::new(
        &ready,
        PEER,
        "MSG-ALIAS-LATE",
        "contact",
        ReactorKind::Contact,
        "❤️",
        1_000,
        "EV-ALIAS-LATE",
    )
    .alias(alias);
    assert_eq!(
        pending.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Pending
    );
    let conn = connection(store);
    let stored: Option<String> = conn
        .query_row(
            "SELECT chat_alias FROM message_reaction_pending
              WHERE target_external_id = 'MSG-ALIAS-LATE'",
            [],
            |row| row.get(0),
        )
        .expect("the pending row");
    assert_eq!(stored.as_deref(), Some(alias));
    drop(conn);

    let late = device(store, &ready, PEER, "MSG-ALIAS-LATE");
    let reactions = view(store, ready.org, late.conversation, late.message.id);
    assert_eq!(group(&reactions, "❤️").map(|group| group.0), Some(1));
    let conn = connection(store);
    let stored: Option<String> = conn
        .query_row(
            "SELECT chat_alias FROM message_channel_refs
              WHERE external_id = 'MSG-ALIAS-LATE'",
            [],
            |row| row.get(0),
        )
        .expect("the late ref");
    assert_eq!(stored.as_deref(), Some(alias));
}

#[test]
fn cascade_and_retention_remove_refs_and_reactions_and_purge_the_ledger() {
    let scenario = Scenario::new("retention", 90_000_000_000);
    let store = scenario.store();
    let ready = prepare(store, "retention", PHONE);
    let chat = conversation(store, &ready, PEER);
    let target = device(store, &ready, PEER, "MSG-RETENTION");
    React::new(
        &ready,
        PEER,
        "MSG-RETENTION",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-RETENTION",
    )
    .apply(store, ready.org);
    let early = React::new(
        &ready,
        PEER,
        "MSG-PENDING-RETENTION",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-PENDING-RETENTION",
    );
    early.apply(store, ready.org);
    store
        .reactions()
        .mark_dirty(ready.org, ready.integration, PEER)
        .expect("marks the chat dirty");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE message_id = ?1",
            [target.message.id.to_string()]
        ),
        1
    );
    drop(conn);

    let now = 90_000_000_000 + 31 * 24 * 60 * 60 * 1000;
    scenario.set_now(now);
    let scan = store
        .retention()
        .scan_table(ready.org, now, false)
        .expect("retention runs");
    assert_eq!(scan.messages, 1);
    assert_eq!(scan.conversations, 1);
    assert_eq!(scan.reaction_events, 2);
    assert_eq!(scan.reaction_pending, 1);
    assert_eq!(scan.reaction_dirty_chats, 1);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            [chat.id.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM conversations WHERE id = ?1",
            [chat.id.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE message_id = ?1",
            [target.message.id.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-RETENTION'",
            []
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE org_id = ?1",
            [ready.org.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_pending WHERE org_id = ?1",
            [ready.org.to_string()]
        ),
        0
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE org_id = ?1",
            [ready.org.to_string()]
        ),
        0,
        "retention purges dirty marks whose conversation is gone"
    );
}

#[test]
fn backup_document_round_trip_carries_the_new_tables() {
    let scenario = Scenario::new("backup", 100_000);
    let store = scenario.store();
    let ready = prepare(store, "backup", PHONE);
    let target = device(store, &ready, PEER, "MSG-BACKUP");
    React::new(
        &ready,
        PEER,
        "MSG-BACKUP",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-BACKUP",
    )
    .apply(store, ready.org);
    store
        .reactions()
        .mark_dirty(ready.org, ready.integration, PEER)
        .expect("marks dirty");
    let snapshot = store.org_snapshot(ready.org, true).expect("snapshots");
    for table in [
        "message_channel_refs",
        "message_reactions",
        "message_reaction_events",
        "message_reaction_dirty_chats",
    ] {
        assert!(
            snapshot
                .tables
                .get(table)
                .is_some_and(|rows| !rows.is_empty()),
            "table {table} is missing from the backup"
        );
    }
    assert!(
        snapshot
            .tables
            .get("message_reaction_pending")
            .is_some_and(Vec::is_empty),
        "an empty table is exported"
    );

    let blobs = BTreeMap::new();
    let bytes = document(&snapshot, true, 1, &blobs, &|_| None).to_string();
    let read = read_document(bytes.as_bytes()).expect("reads the backup");
    let destination = Scenario::new("backup-restore", 100_000);
    destination
        .store()
        .import_snapshot(read.snapshot, ImportTarget::Origin)
        .expect("imports the backup");
    let restored = destination.store();
    let reactions = view(restored, ready.org, target.conversation, target.message.id);
    assert_eq!(group(&reactions, "👍").map(|group| group.0), Some(1));
    let conn = connection(restored);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-BACKUP'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_dirty_chats WHERE chat_key = ?1",
            [PEER]
        ),
        1
    );
}

#[test]
fn reaction_events_carry_three_fields_and_only_fire_on_visible_change() {
    let scenario = Scenario::new("events", 110_000);
    let store = scenario.store();
    let ready = prepare(store, "events", PHONE);
    let target = device(store, &ready, PEER, "MSG-EVENTS");
    let chat = target.conversation;
    let message = target.message.id;

    let add = React::new(
        &ready,
        PEER,
        "MSG-EVENTS",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-ADD",
    );
    let applied = add.apply(store, ready.org);
    assert!(applied.visible_changed);
    let events = reaction_events(store, ready.org);
    assert_eq!(events.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&events[0].payload).expect("json");
    let mut keys: Vec<String> = payload
        .as_object()
        .expect("object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["conversation_id", "message_id", "revision"]);
    assert_eq!(payload["conversation_id"], chat.to_string());
    assert_eq!(payload["message_id"], message.to_string());
    assert!(events[0].conversation_id.is_some());
    let revision = view(store, ready.org, chat, message).reactions_revision;
    assert_eq!(payload["revision"], revision);
    assert_eq!(revision, 1);

    assert_eq!(
        add.apply(store, ready.org).outcome,
        ReactionApplyOutcome::Duplicate
    );
    assert_eq!(reaction_events(store, ready.org).len(), 1);
    let stalled = React::new(
        &ready,
        PEER,
        "MSG-EVENTS",
        "account",
        ReactorKind::Account,
        "👍",
        1_500,
        "EV-EQUIVALENT",
    );
    let applied = stalled.apply(store, ready.org);
    assert!(!applied.visible_changed);
    assert_eq!(reaction_events(store, ready.org).len(), 1);
    assert_eq!(view(store, ready.org, chat, message).reactions_revision, 1);

    let removed = React::new(
        &ready,
        PEER,
        "MSG-EVENTS",
        "account",
        ReactorKind::Account,
        "",
        2_000,
        "EV-REMOVE",
    );
    let applied = removed.apply(store, ready.org);
    assert!(applied.visible_changed, "a removal is a visible change");
    assert_eq!(applied.revision, Some(2));
    let events = reaction_events(store, ready.org);
    assert_eq!(events.len(), 2);
    let payload: serde_json::Value = serde_json::from_str(&events[1].payload).expect("json");
    assert_eq!(
        payload
            .as_object()
            .expect("object")
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        ["conversation_id", "message_id", "revision"]
            .into_iter()
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
    );
    assert_eq!(payload["revision"], 2);
    assert_eq!(view(store, ready.org, chat, message).reactions_revision, 2);

    let removed_again = React::new(
        &ready,
        PEER,
        "MSG-EVENTS",
        "account",
        ReactorKind::Account,
        "",
        3_000,
        "EV-REMOVE-2",
    );
    let applied = removed_again.apply(store, ready.org);
    assert!(
        !applied.visible_changed,
        "a tombstone over a tombstone is invisible"
    );
    assert_eq!(reaction_events(store, ready.org).len(), 2);
    assert_eq!(view(store, ready.org, chat, message).reactions_revision, 2);

    let old_add = React::new(
        &ready,
        PEER,
        "MSG-EVENTS",
        "account",
        ReactorKind::Account,
        "👍",
        2_500,
        "EV-OLD-ADD",
    );
    let applied = old_add.apply(store, ready.org);
    assert_eq!(applied.outcome, ReactionApplyOutcome::Ignored);
    assert_eq!(reaction_events(store, ready.org).len(), 2);
    assert_eq!(view(store, ready.org, chat, message).reactions_revision, 2);
}

#[test]
fn applying_a_reaction_leaves_conversation_and_counters_untouched() {
    let scenario = Scenario::new("no-side-effects", 120_000);
    let store = scenario.store();
    let ready = prepare(store, "no-side-effects", PHONE);
    let target = device(store, &ready, PEER, "MSG-SIDE");
    let chat = target.conversation;
    let conn = connection(store);
    let conversation_before = row_text(
        &conn,
        "SELECT * FROM conversations WHERE id = ?1",
        &chat.to_string(),
    );
    let counts_before = [
        scalar(&conn, "SELECT count(*) FROM messages", []),
        scalar(&conn, "SELECT count(*) FROM turns", []),
        scalar(&conn, "SELECT count(*) FROM inbox", []),
        scalar(&conn, "SELECT count(*) FROM outbox", []),
        scalar(&conn, "SELECT count(*) FROM conversation_reads", []),
        scalar(&conn, "SELECT count(*) FROM conversation_participants", []),
        scalar(&conn, "SELECT count(*) FROM audit_log", []),
        scalar(&conn, "SELECT count(*) FROM push_subscriptions", []),
    ];
    drop(conn);

    React::new(
        &ready,
        PEER,
        "MSG-SIDE",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-SIDE",
    )
    .apply(store, ready.org);

    let conn = connection(store);
    let conversation_after = row_text(
        &conn,
        "SELECT * FROM conversations WHERE id = ?1",
        &chat.to_string(),
    );
    assert_eq!(conversation_before, conversation_after);
    let counts_after = [
        scalar(&conn, "SELECT count(*) FROM messages", []),
        scalar(&conn, "SELECT count(*) FROM turns", []),
        scalar(&conn, "SELECT count(*) FROM inbox", []),
        scalar(&conn, "SELECT count(*) FROM outbox", []),
        scalar(&conn, "SELECT count(*) FROM conversation_reads", []),
        scalar(&conn, "SELECT count(*) FROM conversation_participants", []),
        scalar(&conn, "SELECT count(*) FROM audit_log", []),
        scalar(&conn, "SELECT count(*) FROM push_subscriptions", []),
    ];
    assert_eq!(counts_before, counts_after);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM messages WHERE conversation_id = ?1 AND text = ''",
            [chat.to_string()]
        ),
        0
    );
}

#[test]
fn refs_are_recorded_on_every_path_that_knows_a_whatsapp_id() {
    let scenario = Scenario::new("refs", 130_000);
    let store = scenario.store();
    let ready = prepare(store, "refs", PHONE);
    let inbound = channel(
        store,
        &ready,
        PEER,
        "MSG-INBOUND",
        PEER_JID,
        false,
        Some("5511999990001@s.whatsapp.net"),
    );
    let conn = connection(store);
    let (message, chat_key, from_me, participant) = conn
        .query_row(
            "SELECT message_id, chat_key, from_me, participant FROM message_channel_refs
              WHERE external_id = 'MSG-INBOUND'",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .expect("the inbound reference");
    assert_eq!(message, inbound.message.id.to_string());
    assert_eq!(chat_key, PEER);
    assert_eq!(from_me, 0);
    assert_eq!(participant.as_deref(), Some("5511999990001@s.whatsapp.net"));
    drop(conn);

    let lid = channel(
        store,
        &ready,
        OTHER_PEER,
        "MSG-LID",
        "100000000000001@lid",
        false,
        None,
    );
    let conn = connection(store);
    let (alias, remote) = conn
        .query_row(
            "SELECT chat_alias, remote_jid FROM message_channel_refs
              WHERE external_id = 'MSG-LID'",
            [],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .expect("the lid reference");
    assert_eq!(alias.as_deref(), Some("100000000000001@lid"));
    assert_eq!(remote.as_deref(), Some("100000000000001@lid"));
    drop(conn);
    assert_eq!(lid.message.external_id.as_deref(), Some("MSG-LID"));

    store
        .inbox()
        .receive_from_channel(
            ready.org,
            NewChannelInboxItem {
                integration_id: ready.integration,
                agent_id: ready.agent,
                routing: poph_store::InboundRouting::Assistant,
                channel: "cli".to_owned(),
                external_id: "MSG-SITE".to_owned(),
                peer: "site-peer".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("records the non-WhatsApp message");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-SITE'",
            []
        ),
        0,
        "a non-WhatsApp receive writes no channel reference"
    );
    drop(conn);

    let device_target = device(store, &ready, PEER, "MSG-DEVICE-REF");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT from_me FROM message_channel_refs WHERE external_id = 'MSG-DEVICE-REF'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE message_id = ?1",
            [device_target.message.id.to_string()]
        ),
        1
    );
    drop(conn);

    let chat = conversation(store, &ready, "5511888880000");
    let turn = store
        .turns()
        .start(ready.org, chat.id, None)
        .expect("starts the turn")
        .id;
    let (_, file_item) = store
        .outbox()
        .enqueue(
            ready.org,
            NewOutboxItem {
                conversation_id: chat.id,
                turn_id: turn,
                seq: 5,
                kind: "file".to_owned(),
                content_json: "{}".to_owned(),
            },
        )
        .expect("queues the file");
    store
        .outbox()
        .confirm_send_with_id(ready.org, file_item.id, Some("MSG-FILE"))
        .expect("confirms the file before the message exists");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-FILE'",
            []
        ),
        0,
        "a file without a message cannot be referenced yet"
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM outbox WHERE id = ?1 AND message_id IS NULL",
            [file_item.id.to_string()]
        ),
        1
    );
    drop(conn);

    let (reply, reply_item) = store
        .messages()
        .write_with_output(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                text: "here it is".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
                origin: Origin::Agent,
                author_name: None,
            },
            NewOutboxItem {
                conversation_id: chat.id,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"here it is\"}".to_owned(),
            },
        )
        .expect("writes the reply");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM outbox WHERE turn_id = ?1 AND message_id IS NULL",
            [turn.to_string()]
        ),
        0
    );
    let file_message: String = conn
        .query_row(
            "SELECT message_id FROM message_channel_refs WHERE external_id = 'MSG-FILE'",
            [],
            |row| row.get(0),
        )
        .expect("the file reference is attached");
    assert_eq!(file_message, reply.id.to_string());
    let file_outbox_message: String = conn
        .query_row(
            "SELECT message_id FROM outbox WHERE id = ?1",
            [file_item.id.to_string()],
            |row| row.get(0),
        )
        .expect("the file outbox row carries the message");
    assert_eq!(file_outbox_message, reply.id.to_string());
    let reply_outbox_message: String = conn
        .query_row(
            "SELECT message_id FROM outbox WHERE id = ?1",
            [reply_item.id.to_string()],
            |row| row.get(0),
        )
        .expect("the reply outbox row carries the message");
    assert_eq!(reply_outbox_message, reply.id.to_string());
    drop(conn);
    assert!(
        view(store, ready.org, chat.id, reply.id).can_react,
        "a message with a channel id can be reacted to"
    );

    store
        .outbox()
        .confirm_send_with_id(ready.org, reply_item.id, Some("MSG-REPLY"))
        .expect("confirms the reply");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-REPLY'",
            []
        ),
        1
    );
    drop(conn);

    let human = store
        .messages()
        .register_response_human_message(
            ready.org,
            chat.id,
            NewHumanMessage {
                client_message_id: "client-1",
                raw_text: "hello",
                sent_text: "hello",
                author_id: "operator-1",
                author_name: "Ana",
                attachment_ids: &[],
            },
        )
        .expect("records the human message");
    let poph_store::HumanMessageOutcome::Stored(human) = human else {
        panic!("the human message was not stored");
    };
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM outbox WHERE id = ?1 AND message_id = ?2",
            [human.outbox.id.to_string(), human.message.id.to_string()]
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'client-1'",
            []
        ),
        0,
        "a client message id is never a WhatsApp id"
    );
    drop(conn);
    store
        .outbox()
        .confirm_send_with_id(ready.org, human.outbox.id, Some("MSG-HUMAN"))
        .expect("confirms the human message");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_channel_refs WHERE external_id = 'MSG-HUMAN'",
            []
        ),
        1
    );
}

const PEER_JID: &str = "5511000000000@s.whatsapp.net";

#[test]
fn reconciliation_selects_recent_and_dirty_chats_only() {
    let now = 1_000_000_000_000;
    let scenario = Scenario::new("reconciliation", now);
    let store = scenario.store();
    let ready = prepare(store, "reconciliation", PHONE);
    let recent = device(store, &ready, PEER, "MSG-RECENT");
    let old_chat = conversation(store, &ready, OTHER_PEER);
    {
        let conn = connection(store);
        conn.execute(
            "UPDATE conversations SET last_message_at = 1, updated_at = 1 WHERE id = ?1",
            [old_chat.id.to_string()],
        )
        .expect("ages the old conversation");
    }

    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects chats");
    assert!(
        chats
            .iter()
            .any(|chat| chat.conversation_id == recent.conversation),
        "the recent chat must be selected"
    );
    assert!(
        !chats.iter().any(|chat| chat.conversation_id == old_chat.id),
        "an old, clean, idle chat is not selected"
    );
    assert_eq!(
        chats
            .iter()
            .find(|chat| chat.conversation_id == recent.conversation)
            .expect("the recent chat")
            .remote_jid,
        format!("{PEER}@s.whatsapp.net")
    );
    store
        .reactions()
        .mark_dirty(ready.org, ready.integration, OTHER_PEER)
        .expect("marks dirty");
    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects chats");
    assert!(
        chats.iter().any(|chat| chat.conversation_id == old_chat.id),
        "a dirty chat is selected"
    );
    store
        .reactions()
        .clear_dirty(ready.org, ready.integration, OTHER_PEER)
        .expect("clears dirty");
    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects chats");
    assert!(
        !chats.iter().any(|chat| chat.conversation_id == old_chat.id),
        "a clean chat is not selected"
    );
    let startup = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Startup)
        .expect("selects startup chats");
    assert!(
        startup
            .iter()
            .any(|chat| chat.conversation_id == recent.conversation)
    );
    assert!(startup.len() <= 200);

    let error = store
        .reactions()
        .mark_dirty(ready.org, ready.integration, "5511555550000")
        .expect_err("a chat without a conversation is not marked");
    assert!(error.to_string().contains("no conversation"), "{error}");

    let pending_chat = conversation(store, &ready, "5511777770000");
    {
        let conn = connection(store);
        conn.execute(
            "UPDATE conversations SET last_message_at = 1, updated_at = 1 WHERE id = ?1",
            [pending_chat.id.to_string()],
        )
        .expect("ages the pending conversation");
    }
    React::new(
        &ready,
        "5511777770000",
        "MSG-PENDING-WINDOW",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "EV-PENDING-WINDOW",
    )
    .apply(store, ready.org);
    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects chats");
    assert!(
        chats
            .iter()
            .any(|chat| chat.conversation_id == pending_chat.id),
        "a fresh pending arrival selects its chat"
    );
    scenario.set_now(now + 31 * 60 * 1000);
    let chats = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects chats");
    assert!(
        !chats
            .iter()
            .any(|chat| chat.conversation_id == pending_chat.id),
        "a pending arrival older than the 30 minute window no longer selects its chat"
    );
}

#[test]
fn reconciliation_caps_the_selection_at_two_hundred_chats() {
    let scenario = Scenario::new("reconciliation-cap", 1_000_000_000_000);
    let store = scenario.store();
    let ready = prepare(store, "reconciliation-cap", PHONE);
    let now = store.now();
    let conn = connection(store);
    for index in 0..205 {
        conn.execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 created_at, updated_at, last_message_at)
             VALUES (?1, ?2, ?3, ?4, 'whatsapp', ?5, 'open', ?6, ?6, ?6)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                ready.org.to_string(),
                ready.agent.to_string(),
                ready.integration.to_string(),
                format!("5511999{:07}", index),
                now
            ],
        )
        .expect("conversation");
    }
    drop(conn);
    let startup = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Startup)
        .expect("selects startup chats");
    assert_eq!(startup.len(), 200);
    let periodic = store
        .reactions()
        .reconciliation_chats(ready.org, ready.integration, ReactionChatScope::Periodic)
        .expect("selects periodic chats");
    assert_eq!(periodic.len(), 200);
}

#[test]
fn seed_self_fixture_refuses_a_foreign_peer_text_or_existing_content() {
    let scenario = Scenario::new("seed", 150_000);
    let store = scenario.store();
    let ready = prepare(store, "seed", PHONE);
    let org = ready.org.to_string();
    let integration = ready.integration.to_string();
    let paths = (scenario.harness(), scenario.rag());
    let nonce = "RX02TEST";
    let expected = format!("POP reactions test {nonce} - safe to ignore");

    let args = vec![
        org.clone(),
        integration.clone(),
        PEER.to_owned(),
        "MSG-SEED".to_owned(),
        nonce.to_owned(),
    ];
    seed::run_with(&args, paths.clone()).expect("seeds the fixture");
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM messages WHERE external_id = 'MSG-SEED'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM messages WHERE external_id = 'MSG-SEED' AND text = ?1",
            [expected.clone()]
        ),
        1
    );
    drop(conn);
    seed::run_with(&args, paths.clone()).expect("a second run is a duplicate, not a new message");
    let conn = connection(store);
    assert_eq!(scalar(&conn, "SELECT count(*) FROM messages", []), 1);
    drop(conn);

    let mut wrong_peer = args.clone();
    wrong_peer[2] = "5511999999999".to_owned();
    let error = seed::run_with(&wrong_peer, paths.clone()).expect_err("refuses another peer");
    assert!(error.contains("not the number"), "{error}");

    let mut wrong_text = args.clone();
    wrong_text[4] = "OTHERNONCE".to_owned();
    let error = seed::run_with(&wrong_text, paths.clone()).expect_err("refuses other content");
    assert!(error.contains("already holds other content"), "{error}");

    let other = prepare(store, "seed-other", PHONE);
    let other_org = other.org.to_string();
    let other_integration = other.integration.to_string();
    let other_conversation = conversation(store, &other, PEER);
    store
        .messages()
        .write(
            other.org,
            NewMessage {
                conversation_id: other_conversation.id,
                direction: poph_store::Direction::Inbound,
                role: poph_store::Role::User,
                text: "a different message".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: Some("MSG-OTHER".to_owned()),
                turn_id: None,
                origin: Origin::Agent,
                author_name: None,
            },
        )
        .expect("records other content");
    let other_args = vec![
        other_org,
        other_integration,
        PEER.to_owned(),
        "MSG-SEED-2".to_owned(),
        nonce.to_owned(),
    ];
    let error = seed::run_with(&other_args, paths.clone()).expect_err("refuses existing content");
    assert!(error.contains("already holds other content"), "{error}");

    let mut disconnected = args.clone();
    disconnected[1] = integration.clone();
    let admin = store
        .get_integration(ready.org, ready.agent, ready.integration)
        .expect("reads the integration");
    store
        .update_integration(
            ready.org,
            ready.agent,
            ready.integration,
            IntegrationChange {
                version: admin.version,
                status: None,
                state: Some("disconnected"),
                configuration: None,
                secrets: None,
            },
        )
        .expect("disconnects");
    let error = seed::run_with(&disconnected, paths).expect_err("refuses a disconnected channel");
    assert!(error.contains("not connected"), "{error}");
}

#[test]
fn cleanup_simulated_removes_only_the_prefixed_envelope_rows() {
    let scenario = Scenario::new("cleanup", 160_000);
    let store = scenario.store();
    let ready = prepare(store, "cleanup", PHONE);
    let target = device(store, &ready, PEER, "MSG-SIM");
    React::new(
        &ready,
        PEER,
        "MSG-SIM",
        "account",
        ReactorKind::Account,
        "👍",
        1_000,
        "SIM-RX02-1",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-SIM",
        "account",
        ReactorKind::Account,
        "❤️",
        2_000,
        "SIM-RX02-2",
    )
    .apply(store, ready.org);
    React::new(
        &ready,
        PEER,
        "MSG-SIM",
        "contact",
        ReactorKind::Contact,
        "😂",
        3_000,
        "REAL-1",
    )
    .apply(store, ready.org);
    let cleanup = store
        .reactions()
        .cleanup_simulated(ready.org, ready.integration, "MSG-SIM", "SIM-RX02-")
        .expect("cleans the simulation");
    assert_eq!(cleanup.events, 2);
    assert_eq!(cleanup.reactions, 1);
    let conn = connection(store);
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reaction_events WHERE target_external_id = 'MSG-SIM'",
            []
        ),
        1
    );
    assert_eq!(
        scalar(
            &conn,
            "SELECT count(*) FROM message_reactions WHERE target_external_id = 'MSG-SIM'",
            []
        ),
        1
    );
    let reactions = view(store, ready.org, target.conversation, target.message.id);
    assert_eq!(group(&reactions, "😂").map(|group| group.0), Some(1));
}

#[test]
fn target_for_returns_the_first_ref_on_every_path_and_none_without_one() {
    let scenario = Scenario::new("target", 171_000);
    let store = scenario.store();
    let ready = prepare(store, "target", PHONE);
    let inbound = channel(
        store,
        &ready,
        PEER,
        "MSG-TARGET-INBOUND",
        PEER_JID,
        false,
        Some("5511999990001@s.whatsapp.net"),
    );
    let target = store
        .reactions()
        .target_for(
            ready.org,
            inbound.message.conversation_id,
            inbound.message.id,
        )
        .expect("reads the inbound target")
        .expect("the inbound message has a target");
    assert_eq!(target.integration_id, ready.integration);
    assert_eq!(target.chat_key, PEER);
    assert_eq!(target.external_id, "MSG-TARGET-INBOUND");
    assert_eq!(target.remote_jid.as_deref(), Some(PEER_JID));
    assert!(!target.from_me);
    assert_eq!(
        target.participant.as_deref(),
        Some("5511999990001@s.whatsapp.net")
    );

    let device_target = device(store, &ready, PEER, "MSG-TARGET-DEVICE");
    let target = store
        .reactions()
        .target_for(
            ready.org,
            device_target.conversation,
            device_target.message.id,
        )
        .expect("reads the device target")
        .expect("the device message has a target");
    assert_eq!(target.external_id, "MSG-TARGET-DEVICE");
    assert!(target.from_me);

    let chat = conversation(store, &ready, "5511888880000");
    let turn = store
        .turns()
        .start(ready.org, chat.id, None)
        .expect("starts the turn")
        .id;
    let (reply, reply_item) = store
        .messages()
        .write_with_output(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::Assistant,
                text: "reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn),
                origin: Origin::Agent,
                author_name: None,
            },
            NewOutboxItem {
                conversation_id: chat.id,
                turn_id: turn,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"reply\"}".to_owned(),
            },
        )
        .expect("writes the reply");
    assert_eq!(
        store
            .reactions()
            .target_for(ready.org, chat.id, reply.id)
            .expect("reads the pending target"),
        None,
        "an unconfirmed outbound message has no target yet"
    );
    store
        .outbox()
        .confirm_send_with_id(ready.org, reply_item.id, Some("MSG-TARGET-REPLY"))
        .expect("confirms the reply");
    let target = store
        .reactions()
        .target_for(ready.org, chat.id, reply.id)
        .expect("reads the outbound target")
        .expect("the confirmed reply has a target");
    assert_eq!(target.external_id, "MSG-TARGET-REPLY");
    assert_eq!(target.chat_key, "5511888880000");
    assert!(target.from_me);

    let human = store
        .messages()
        .register_response_human_message(
            ready.org,
            chat.id,
            NewHumanMessage {
                client_message_id: "client-target",
                raw_text: "hello",
                sent_text: "hello",
                author_id: "operator-1",
                author_name: "Ana",
                attachment_ids: &[],
            },
        )
        .expect("records the human message");
    let poph_store::HumanMessageOutcome::Stored(human) = human else {
        panic!("the human message was not stored");
    };
    assert_eq!(
        store
            .reactions()
            .target_for(ready.org, chat.id, human.message.id)
            .expect("reads the human target before confirmation"),
        None,
        "the client message id is never a WhatsApp id"
    );
    store
        .outbox()
        .confirm_send_with_id(ready.org, human.outbox.id, Some("MSG-TARGET-HUMAN"))
        .expect("confirms the human message");
    let target = store
        .reactions()
        .target_for(ready.org, chat.id, human.message.id)
        .expect("reads the human target")
        .expect("the confirmed human message has a target");
    assert_eq!(target.external_id, "MSG-TARGET-HUMAN");
    assert!(target.from_me);

    let conn = connection(store);
    conn.execute(
        "INSERT INTO message_channel_refs
            (org_id, integration_id, chat_key, chat_alias, external_id, conversation_id,
             message_id, remote_jid, from_me, participant, part_seq, created_at)
         VALUES (?1, ?2, ?3, NULL, 'MSG-TARGET-SECOND', ?4, ?5, NULL, 1, NULL, 1, 1)",
        rusqlite::params![
            ready.org.to_string(),
            ready.integration.to_string(),
            "5511888880000",
            chat.id.to_string(),
            reply.id.to_string(),
        ],
    )
    .expect("adds a second ref with an earlier created_at");
    drop(conn);
    let target = store
        .reactions()
        .target_for(ready.org, chat.id, reply.id)
        .expect("reads the first of several refs")
        .expect("the reply keeps a target");
    assert_eq!(
        target.external_id, "MSG-TARGET-REPLY",
        "part_seq order wins over created_at"
    );

    let plain = store
        .messages()
        .write(
            ready.org,
            NewMessage {
                conversation_id: chat.id,
                direction: poph_store::Direction::Inbound,
                role: poph_store::Role::User,
                text: "plain".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: Origin::Agent,
                author_name: None,
            },
        )
        .expect("writes a message without a channel id");
    assert_eq!(
        store
            .reactions()
            .target_for(ready.org, chat.id, plain.id)
            .expect("reads the missing target"),
        None
    );
    assert_eq!(
        store
            .reactions()
            .target_for(ready.org, inbound.message.conversation_id, reply.id)
            .expect("reads a target in another conversation"),
        None,
        "a ref of another conversation never matches"
    );
}

#[test]
fn is_dirty_tracks_marks_and_clears_per_chat() {
    let scenario = Scenario::new("dirty", 171_000);
    let store = scenario.store();
    let ready = prepare(store, "dirty", PHONE);
    conversation(store, &ready, PEER);
    assert!(
        !store
            .reactions()
            .is_dirty(ready.org, ready.integration, PEER)
            .expect("reads the mark")
    );
    store
        .reactions()
        .mark_dirty(ready.org, ready.integration, PEER)
        .expect("marks the chat");
    assert!(
        store
            .reactions()
            .is_dirty(ready.org, ready.integration, PEER)
            .expect("reads the mark")
    );
    assert!(
        !store
            .reactions()
            .is_dirty(ready.org, ready.integration, "5511999999999")
            .expect("reads another chat")
    );
    store
        .reactions()
        .clear_dirty(ready.org, ready.integration, PEER)
        .expect("clears the mark");
    assert!(
        !store
            .reactions()
            .is_dirty(ready.org, ready.integration, PEER)
            .expect("reads the cleared mark")
    );
}
