use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{
    ActiveContactDestination, ActiveContactExistingChoice, ActiveContactOpenRequest,
    ActiveContactTarget, AddressBookName, Agent, ContactObservation, Conversation,
    HARNESS_MIGRATIONS, LIMIT_NAME_CLIENT, NewAgent, NewChannelInboxItem, NewConversation,
    NewDepartment, NewOrg, ObservationSource, Org, Received, Store, file_version,
    harness_target_version, normalise_name_client,
};
use poph_types::{ConversationId, IntegrationId, OrgId};

struct Database {
    folder: PathBuf,
    clock: Arc<AtomicI64>,
    store: Store,
}

impl Database {
    fn open(label: &str) -> Self {
        let folder = folder_new(label);
        let clock = Arc::new(AtomicI64::new(1_000));
        let now = Arc::clone(&clock);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || now.load(Ordering::SeqCst)));
        Self {
            folder,
            clock,
            store,
        }
    }

    fn define_clock(&self, value: i64) {
        self.clock.store(value, Ordering::SeqCst);
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn folder_new(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!(
        "poph-customer-name-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the test folder");
    folder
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

fn create_agent(store: &Store, org: OrgId) -> Agent {
    store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Attendant".to_owned(),
                slug: "attendant".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
}

fn create_conversation(store: &Store, org: OrgId, agent: &Agent) -> Conversation {
    store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990000".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

#[test]
fn normalization_cleans_spaces_controls_and_direction_marks() {
    assert_eq!(
        normalise_name_client("  Ana   Maria  ").as_deref(),
        Some("Ana Maria")
    );
    assert_eq!(
        normalise_name_client("Ana\u{200B}Maria").as_deref(),
        Some("AnaMaria")
    );
    assert_eq!(
        normalise_name_client("\u{202E}Ana\u{202C}").as_deref(),
        Some("Ana")
    );
    assert_eq!(
        normalise_name_client("\u{2066}Ana\u{2069}").as_deref(),
        Some("Ana")
    );
    assert_eq!(
        normalise_name_client("Ana\tSilva\nReis").as_deref(),
        Some("Ana Silva Reis")
    );
    assert_eq!(
        normalise_name_client("Ma\u{0007}ria").as_deref(),
        Some("Maria")
    );
}

#[test]
fn normalization_refuses_empty_name_and_cuts_at_hundred_characters() {
    assert_eq!(normalise_name_client(""), None);
    assert_eq!(normalise_name_client("   \n\t "), None);
    assert_eq!(normalise_name_client("\u{200B}\u{2066}\u{0007}"), None);

    let long = "a".repeat(150);
    let cut = normalise_name_client(&long).expect("name not empty");
    assert_eq!(cut.chars().count(), LIMIT_NAME_CLIENT);

    let acentuado = "is".repeat(120);
    let cut = normalise_name_client(&acentuado).expect("name not empty");
    assert_eq!(cut.chars().count(), LIMIT_NAME_CLIENT);

    let with_space = format!("{} b", "a".repeat(99));
    let cut = normalise_name_client(&with_space).expect("name not empty");
    assert_eq!(cut.chars().count(), 99);
    assert!(!cut.ends_with(' '));
}

#[test]
fn set_creates_name_and_last_arrival_wins() {
    let database = Database::open("last-wins");
    let store = &database.store;
    let org = create_org(store, "a");
    let agent = create_agent(store, org.id);
    let conversation = create_conversation(store, org.id, &agent);
    assert_eq!(conversation.customer_name, None);

    assert!(
        store
            .conversations()
            .set_customer_name(org.id, conversation.id, "Ana")
            .expect("records")
    );
    let read_row = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(read_row.customer_name.as_deref(), Some("Ana"));

    assert!(
        !store
            .conversations()
            .set_customer_name(org.id, conversation.id, "Ana")
            .expect("repete")
    );
    assert!(
        store
            .conversations()
            .set_customer_name(org.id, conversation.id, "Ana Maria")
            .expect("updates")
    );
    let read_row = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(read_row.customer_name.as_deref(), Some("Ana Maria"));
}

#[test]
fn writing_name_raises_updated_at_and_not_version_nor_last_message() {
    let database = Database::open("without-version");
    let store = &database.store;
    let org = create_org(store, "a");
    let agent = create_agent(store, org.id);
    let conversation = create_conversation(store, org.id, &agent);
    store
        .conversations()
        .touch(org.id, conversation.id, 2_000)
        .expect("marks the last message");
    let before = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(before.version, 1);
    assert_eq!(before.last_message_at, Some(2_000));

    database.define_clock(5_000);
    store
        .conversations()
        .set_customer_name(org.id, conversation.id, "Ana")
        .expect("records");

    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(later.updated_at, 5_000, "the mirror cursor sees the change");
    assert_eq!(
        later.version, 1,
        "does not generate an If-Match conflict in the Console"
    );
    assert_eq!(
        later.last_message_at,
        Some(2_000),
        "does not touch the last message"
    );
}

#[test]
fn empty_name_writes_nothing_and_same_name_does_not_write_again() {
    let database = Database::open("without-write");
    let store = &database.store;
    let org = create_org(store, "a");
    let agent = create_agent(store, org.id);
    let conversation = create_conversation(store, org.id, &agent);

    assert!(
        !store
            .conversations()
            .set_customer_name(org.id, conversation.id, "  \u{200B} ")
            .expect("empty name")
    );
    let after_empty = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(after_empty.customer_name, None);
    assert_eq!(after_empty.updated_at, 1_000, "empty writes nothing");

    database.define_clock(3_000);
    assert!(
        store
            .conversations()
            .set_customer_name(org.id, conversation.id, "Ana")
            .expect("first time")
    );
    database.define_clock(7_000);
    assert!(
        !store
            .conversations()
            .set_customer_name(org.id, conversation.id, "Ana")
            .expect("repetition")
    );
    let later = store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads");
    assert_eq!(
        later.updated_at, 3_000,
        "repeating the same name does not touch the row"
    );
}

#[test]
fn other_org_neither_reads_nor_changes_name() {
    let database = Database::open("isolation");
    let store = &database.store;
    let org_a = create_org(store, "a");
    let org_b = create_org(store, "b");
    let agent_a = create_agent(store, org_a.id);
    let conversation_a = create_conversation(store, org_a.id, &agent_a);
    store
        .conversations()
        .set_customer_name(org_a.id, conversation_a.id, "Ana")
        .expect("records in org A");

    let modify = store
        .conversations()
        .set_customer_name(org_b.id, conversation_a.id, "Intruso")
        .expect("attempt from org B");
    assert!(!modify, "org B does not reach the conversation of org A");
    assert!(
        store
            .conversations()
            .get(org_b.id, conversation_a.id)
            .is_err(),
        "org B does not read the conversation of org A"
    );
    let from_a = store
        .conversations()
        .get(org_a.id, conversation_a.id)
        .expect("reads");
    assert_eq!(from_a.customer_name.as_deref(), Some("Ana"));
}

#[test]
fn migration_applies_to_database_with_conversations_and_leaves_null() {
    let folder = folder_new("migration");
    let harness = folder.join("harness.db");
    let rag = folder.join("rag.db");
    let before = HARNESS_MIGRATIONS.len() - 1;
    let org_id = uuid::Uuid::now_v7();
    let agent_id = uuid::Uuid::now_v7();
    let conversation_id = uuid::Uuid::now_v7();
    {
        let conn = rusqlite::Connection::open(&harness).expect("opens the old database");
        migrate(
            &conn,
            "harness.db",
            &harness,
            &HARNESS_MIGRATIONS[..before],
            1,
        )
        .expect("migrates up to the previous version");
        conn.execute_batch(&format!(
            "INSERT INTO orgs (id, name, slug, created_at, updated_at)
                VALUES ('{org_id}', 'Old org', 'old-org', 1, 1);
             INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
                VALUES ('{agent_id}', '{org_id}', 'Agent', 'agent', 'antigravity2api',
                        'gemini', 1, 1);
             INSERT INTO conversations (id, org_id, agent_id, channel, created_at, updated_at)
                VALUES ('{conversation_id}', '{org_id}', '{agent_id}', 'whatsapp', 1, 1);"
        ))
        .expect("writes data in the previous version");
    }

    let store = Store::open_at(&harness, &rag).expect("opens and migrates");
    assert_eq!(
        file_version(&harness).expect("reads version"),
        Some(harness_target_version())
    );
    let org: OrgId = org_id.to_string().parse().expect("valid org");
    let conversation: ConversationId = conversation_id
        .to_string()
        .parse()
        .expect("valid conversation");
    let previous = store
        .conversations()
        .get(org, conversation)
        .expect("the old conversation remains in the database");
    assert_eq!(
        previous.customer_name, None,
        "the old conversation stays without a name"
    );

    assert!(
        store
            .conversations()
            .set_customer_name(org, conversation, "Ana")
            .expect("records over the old conversation")
    );
    let later = store.conversations().get(org, conversation).expect("reads");
    assert_eq!(later.customer_name.as_deref(), Some("Ana"));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn active_contact_uses_saved_name_and_inbound_fills_missing_names() {
    let database = Database::open("active-saved");
    let store = &database.store;
    let org = create_org(store, "active-saved");
    let agent = create_agent(store, org.id);
    let integration = create_integration(store, org.id, agent.id);
    store
        .set_integration_connection_state(org.id, integration, "connected")
        .expect("connects the integration");
    let department = store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department")
        .id;
    let phone = "5511999990101";
    store
        .contacts()
        .apply_observations(
            org.id,
            integration,
            &[ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Set("Saved Person".to_owned()),
                business_name: None,
                profile_name: None,
                details: None,
                source: ObservationSource::AddressBookEvent,
                line_phone: None,
                observed_at: 900,
            }],
        )
        .expect("applies the saved name");
    let opened = store
        .active_contact()
        .open(
            org.id,
            ActiveContactOpenRequest {
                actor_id: "user:ana".to_owned(),
                target: ActiveContactTarget::Phone(phone.to_owned()),
                integration_id: integration,
                destination: ActiveContactDestination::Department(department),
                existing: ActiveContactExistingChoice::Reopen,
                expected_version: None,
                with_assistant: false,
            },
        )
        .expect("opens the active contact");
    let conversation = store
        .conversations()
        .get(org.id, opened.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.customer_name, None);
    let contact_name = |store: &Store| -> String {
        let conn = rusqlite::Connection::open(store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT name FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
            rusqlite::params![org.id.to_string(), format!("phone:{phone}")],
            |row| row.get(0),
        )
        .expect("reads the org contact name")
    };
    assert_eq!(contact_name(store), "Saved Person");

    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "M-CTA16-1".to_owned(),
                peer: phone.to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: Some("Push Person".to_owned()),
            },
        )
        .expect("receives the reply");
    assert!(matches!(received.situation, Received::New));
    assert_eq!(received.message.conversation_id, opened.conversation_id);
    let conversation = store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.customer_name.as_deref(), Some("Push Person"));
    assert_eq!(contact_name(store), "Saved Person");

    store
        .contacts()
        .apply_observations(
            org.id,
            integration,
            &[ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: Some("Business Name".to_owned()),
                profile_name: Some("Profile Name".to_owned()),
                details: None,
                source: ObservationSource::Profile,
                line_phone: None,
                observed_at: 5_000,
            }],
        )
        .expect("applies the profile");
    assert_eq!(contact_name(store), "Saved Person");
    let conn = rusqlite::Connection::open(store.harness_path()).expect("opens db");
    let display: String = conn
        .query_row(
            "SELECT display_name FROM channel_contacts WHERE org_id = ?1 AND external_key = ?2",
            rusqlite::params![org.id.to_string(), phone],
            |row| row.get(0),
        )
        .expect("reads the channel display name");
    assert_eq!(display, "Saved Person");
    drop(conn);

    let second_phone = "5511999990102";
    let second_open = store
        .active_contact()
        .open(
            org.id,
            ActiveContactOpenRequest {
                actor_id: "user:ana".to_owned(),
                target: ActiveContactTarget::Phone(second_phone.to_owned()),
                integration_id: integration,
                destination: ActiveContactDestination::Department(department),
                existing: ActiveContactExistingChoice::Reopen,
                expected_version: None,
                with_assistant: false,
            },
        )
        .expect("opens the second active contact");
    let second_received = store
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "M-CTA16-2".to_owned(),
                peer: second_phone.to_owned(),
                event_json: "{}".to_owned(),
                text: "hello again".to_owned(),
                attachments: Vec::new(),
                customer_name: Some("Filled Person".to_owned()),
            },
        )
        .expect("receives the second reply");
    assert!(matches!(second_received.situation, Received::New));
    assert_eq!(
        second_received.message.conversation_id,
        second_open.conversation_id
    );
    let second_conversation = store
        .conversations()
        .get(org.id, second_open.conversation_id)
        .expect("reads the second conversation");
    assert_eq!(
        second_conversation.customer_name.as_deref(),
        Some("Filled Person")
    );
    let conn = rusqlite::Connection::open(store.harness_path()).expect("opens db");
    let second_name: String = conn
        .query_row(
            "SELECT name FROM org_contacts WHERE org_id = ?1 AND identity = ?2",
            rusqlite::params![org.id.to_string(), format!("phone:{second_phone}")],
            |row| row.get(0),
        )
        .expect("reads the filled org contact name");
    assert_eq!(second_name, "Filled Person");
}

fn create_integration(store: &Store, org: OrgId, agent: poph_types::AgentId) -> IntegrationId {
    store
        .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
        .expect("creates the integration")
        .id
        .parse()
        .expect("valid integration id")
}

fn entry_from_channel(
    integration: IntegrationId,
    _agent: &Agent,
    external_id: &str,
    name: Option<&str>,
) -> NewChannelInboxItem {
    NewChannelInboxItem {
        integration_id: integration,
        channel: "whatsapp".to_owned(),
        external_id: external_id.to_owned(),
        peer: "5511999990000".to_owned(),
        event_json: "{}".to_owned(),
        text: "oi".to_owned(),
        attachments: Vec::new(),
        customer_name: name.map(str::to_owned),
    }
}

#[test]
fn channel_delivery_writes_name_together_with_message() {
    let database = Database::open("name-delivery");
    let org = create_org(&database.store, "name-delivery");
    let agent = create_agent(&database.store, org.id);
    let integration = create_integration(&database.store, org.id, agent.id);

    let received = database
        .store
        .inbox()
        .receive_from_channel(
            org.id,
            entry_from_channel(integration, &agent, "M-NAME-1", Some("  Ana   Maria ")),
        )
        .expect("delivery");
    assert!(matches!(received.situation, Received::New));

    let conversation = database
        .store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("conversation");
    assert_eq!(conversation.customer_name.as_deref(), Some("Ana Maria"));
    assert_eq!(
        conversation.version, 1,
        "the name does not raise the version"
    );
}

#[test]
fn failure_writing_name_in_delivery_does_not_drop_message() {
    let database = Database::open("delivery-failure");
    let org = create_org(&database.store, "delivery-failure");
    let agent = create_agent(&database.store, org.id);
    let integration = create_integration(&database.store, org.id, agent.id);
    {
        let conn = rusqlite::Connection::open(database.store.harness_path()).expect("abre");
        conn.execute_batch(
            "CREATE TRIGGER failure_name BEFORE UPDATE OF client_name ON conversations
             BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )
        .expect("creates the trigger");
    }

    let received = database
        .store
        .inbox()
        .receive_from_channel(
            org.id,
            entry_from_channel(integration, &agent, "M-FAILURE-1", Some("Ana")),
        )
        .expect("the delivery cannot fail because of the name");
    assert!(matches!(received.situation, Received::New));
    assert_eq!(
        database
            .store
            .inbox()
            .count_pending(org.id)
            .expect("counts"),
        1
    );

    let conversation = database
        .store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("the conversation exists even without the name");
    assert_eq!(
        conversation.customer_name, None,
        "the name was left for the next message"
    );
}

#[test]
fn redelivery_of_same_event_does_not_rewrite_name() {
    let database = Database::open("delivery-redelivery");
    let org = create_org(&database.store, "delivery-redelivery");
    let agent = create_agent(&database.store, org.id);
    let integration = create_integration(&database.store, org.id, agent.id);
    let first = database
        .store
        .inbox()
        .receive_from_channel(
            org.id,
            entry_from_channel(integration, &agent, "M-RE-1", Some("Ana")),
        )
        .expect("first");
    let repeated_item = database
        .store
        .inbox()
        .receive_from_channel(
            org.id,
            entry_from_channel(integration, &agent, "M-RE-1", Some("Other")),
        )
        .expect("repeated");
    assert!(matches!(repeated_item.situation, Received::Duplicate));
    assert_eq!(repeated_item.message.id, first.message.id);

    let conversation = database
        .store
        .conversations()
        .get(org.id, first.message.conversation_id)
        .expect("conversation");
    assert_eq!(conversation.customer_name.as_deref(), Some("Ana"));
}
