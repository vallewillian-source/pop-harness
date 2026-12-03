use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{
    Agente, Conversa, Departamento, Direction, HARNESS_MIGRATIONS, NewAgent, NewConversation,
    NewDepartment, NewMessage, NewOrg, Org, Origin, Role, SpaceOrigin, StateRoom, Store,
    StoreError, file_version,
};
use poph_types::{ConversationId, DomainError, MessageId, OrgId};

#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn new(initial: i64) -> Self {
        Self(Arc::new(AtomicI64::new(initial)))
    }

    fn define(&self, value: i64) {
        self.0.store(value, Ordering::SeqCst);
    }
}

struct Scenario {
    folder: PathBuf,
    clock: Clock,
    store: Option<Arc<Store>>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        Self::with_version(label, None)
    }

    fn with_version(label: &str, until: Option<usize>) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-matrix-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let harness = folder.join("harness.db");
        let rag = folder.join("rag.db");
        if let Some(until) = until {
            let conn = rusqlite::Connection::open(&harness).expect("opens the old database");
            migrate(
                &conn,
                "harness.db",
                &harness,
                &HARNESS_MIGRATIONS[..until],
                1,
            )
            .expect("migrates up to the old version");
        }
        let clock = Clock::new(1_000);
        let now = Arc::clone(&clock.0);
        let store = Store::open_at(&harness, &rag)
            .expect("opens the database")
            .with_clock(Arc::new(move || now.load(Ordering::SeqCst)));
        Self {
            folder,
            clock,
            store: Some(Arc::new(store)),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_deref().expect("live store")
    }

    fn path(&self) -> PathBuf {
        self.folder.join("harness.db")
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

fn create_agent(store: &Store, org: &Org, slug: &str) -> Agente {
    store
        .agents()
        .create(
            org.id,
            NewAgent {
                name: format!("Agent {slug}"),
                slug: slug.to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
}

fn create_conversation(store: &Store, org: &Org, agent: &Agente) -> Conversa {
    store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                canal: "cli".to_owned(),
                peer_externo: Some("test".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn create_department(store: &Store, org: &Org, nome: &str) -> Departamento {
    store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: nome.to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department")
}

fn write_message(store: &Store, org: &Org, conversation: &Conversa, texto: &str) -> MessageId {
    store
        .messages()
        .write(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Inbound,
                role: Role::User,
                texto: texto.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: Origin::Agente,
                author_name: None,
            },
        )
        .expect("records the message")
        .id
}

fn table_rows(path: &PathBuf, table: &str, org: OrgId) -> i64 {
    let conn = rusqlite::Connection::open(path).expect("opens to check");
    conn.query_row(
        &format!("SELECT count(*) FROM {table} WHERE org_id = ?1"),
        rusqlite::params![org.to_string()],
        |row| row.get(0),
    )
    .expect("counts the rows")
}

#[test]
fn migration_creates_five_tables_of_module() {
    let scenario = Scenario::new("schema");
    let store = scenario.store();

    let tabelas = store.tables().expect("lists tables");
    for expected in [
        "matrix_orgs",
        "matrix_rooms",
        "matrix_spaces",
        "matrix_state",
        "matrix_failures",
    ] {
        assert!(
            tabelas.iter().any(|table| table == expected),
            "table {expected} not created; existing: {tabelas:?}"
        );
    }
    assert_eq!(
        file_version(&scenario.path()).expect("reads version"),
        Some(poph_store::harness_target_version())
    );
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());
}

#[test]
fn migration_applies_to_database_that_already_had_data() {
    let scenario = Scenario::with_version("with-data", Some(4));
    let org_id = uuid::Uuid::now_v7();
    let agent_id = uuid::Uuid::now_v7();
    let conversation_id = uuid::Uuid::now_v7();
    let message_id = uuid::Uuid::now_v7();
    {
        let conn = rusqlite::Connection::open(scenario.path()).expect("opens the old database");
        conn.execute_batch(&format!(
            "INSERT INTO orgs (id, name, slug, created_at, updated_at)
                VALUES ('{org_id}', 'Old org', 'old-org', 1, 1);
             INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
                VALUES ('{agent_id}', '{org_id}', 'Agent', 'agent', 'antigravity2api',
                        'gemini', 1, 1);
             INSERT INTO conversations (id, org_id, agent_id, channel, created_at, updated_at)
                VALUES ('{conversation_id}', '{org_id}', '{agent_id}', 'cli', 1, 1);
             INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at)
                VALUES ('{message_id}', '{org_id}', '{conversation_id}', 'in', 'user',
                        'old message', 1);"
        ))
        .expect("writes data in the previous version");
    }

    let store = scenario.store();
    assert_eq!(
        file_version(&scenario.path()).expect("reads version"),
        Some(poph_store::harness_target_version())
    );
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());

    let org: OrgId = org_id.to_string().parse().expect("valid org");
    let conversation: ConversationId = conversation_id
        .to_string()
        .parse()
        .expect("valid conversation");
    store
        .conversations()
        .get(org, conversation)
        .expect("the old conversation remains in the database");

    let state = store.matrix().enable(org).expect("enables the module");
    assert!(state.linked);
    let room = store
        .matrix()
        .ensure_room(org, conversation, "!old:test", None)
        .expect("old conversation room");
    assert_eq!(room.state, StateRoom::Creating);
    assert_eq!(room.conversation, conversation);
}

#[test]
fn deleting_org_deletes_rows_of_five_tables() {
    let scenario = Scenario::new("cascade");
    let store = scenario.store();

    let mut orgs = Vec::new();
    for slug in ["org-a", "org-b"] {
        let org = create_org(store, slug);
        let agent = create_agent(store, &org, slug);
        let conversation = create_conversation(store, &org, &agent);
        let departamento = create_department(store, &org, "Sales");
        let mensagem = write_message(store, &org, &conversation, "oi");

        store.matrix().enable(org.id).expect("enables");
        store
            .matrix()
            .ensure_room(org.id, conversation.id, &format!("!{slug}:test"), None)
            .expect("room");
        store
            .matrix()
            .ensure_space(
                org.id,
                departamento.id,
                &format!("!space-{slug}:test"),
                &format!("#space-{slug}:test"),
                SpaceOrigin::Automatic,
            )
            .expect("space");
        store
            .matrix()
            .advance_messages(org.id, 10)
            .expect("message cursor");
        store
            .matrix()
            .register_failure(org.id, mensagem, "M_UNKNOWN", 1)
            .expect("failure");
        orgs.push(org);
    }

    let (org_a, org_b) = (&orgs[0], &orgs[1]);
    let path = scenario.path();
    for table in [
        "matrix_orgs",
        "matrix_rooms",
        "matrix_spaces",
        "matrix_state",
        "matrix_failures",
    ] {
        assert_eq!(
            table_rows(&path, table, org_a.id),
            1,
            "{table} of org A before the deletion"
        );
        assert_eq!(
            table_rows(&path, table, org_b.id),
            1,
            "{table} of org B before the deletion"
        );
    }

    store.orgs().delete_forced(org_b.id).expect("deletes org B");

    for table in [
        "matrix_orgs",
        "matrix_rooms",
        "matrix_spaces",
        "matrix_state",
        "matrix_failures",
    ] {
        assert_eq!(
            table_rows(&path, table, org_b.id),
            0,
            "{table} of the deleted org was left behind"
        );
        assert_eq!(
            table_rows(&path, table, org_a.id),
            1,
            "{table} of the other org could not be deleted"
        );
    }
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());
}

#[test]
fn org_isolation_in_all_tables_of_module() {
    let scenario = Scenario::new("isolation");
    let store = scenario.store();
    let org_a = create_org(store, "org-a");
    let org_b = create_org(store, "org-b");
    let agent_a = create_agent(store, &org_a, "agent-a");
    let conversation_a = create_conversation(store, &org_a, &agent_a);
    let department_a = create_department(store, &org_a, "Sales");
    let message_a = write_message(store, &org_a, &conversation_a, "oi");

    store.matrix().enable(org_a.id).expect("enables A");
    store
        .matrix()
        .ensure_room(org_a.id, conversation_a.id, "!room-a:test", None)
        .expect("room A");
    store
        .matrix()
        .ensure_space(
            org_a.id,
            department_a.id,
            "!space-a:test",
            "#space-a:test",
            SpaceOrigin::Automatic,
        )
        .expect("space A");
    store
        .matrix()
        .advance_messages(org_a.id, 7)
        .expect("cursor A");
    store
        .matrix()
        .advance_conversations(org_a.id, 500, &conversation_a.id.to_string())
        .expect("conversation cursor A");
    store
        .matrix()
        .register_failure(org_a.id, message_a, "M_UNKNOWN", 1)
        .expect("failure A");

    let state_b = store.matrix().state(org_b.id).expect("state B");
    assert!(!state_b.linked);
    assert_eq!(state_b.updated_at, 0);
    assert!(
        store
            .matrix()
            .linked_orgs()
            .expect("linked orgs")
            .iter()
            .all(|state| state.org_id != org_b.id)
    );

    assert!(
        store
            .matrix()
            .room(org_b.id, conversation_a.id)
            .expect("room B")
            .is_none(),
        "the room of org A cannot be read by org B"
    );
    assert!(
        store
            .matrix()
            .room_by_room_id(org_b.id, "!room-a:test")
            .expect("room by id B")
            .is_none(),
        "the room id of org A does not resolve in org B"
    );
    assert!(
        store
            .matrix()
            .space(org_b.id, department_a.id)
            .expect("space B")
            .is_none()
    );
    assert!(
        store
            .matrix()
            .list_spaces(org_b.id)
            .expect("spaces B")
            .is_empty()
    );
    let cursors_b = store.matrix().read_cursors(org_b.id).expect("cursors B");
    assert_eq!(cursors_b.messages, 0);
    assert_eq!(cursors_b.conversations.updated_at, 0);
    assert_eq!(cursors_b.version, 0);
    assert_eq!(
        store.matrix().count_failures(org_b.id).expect("failures B"),
        0
    );

    let error = store
        .matrix()
        .ensure_room(org_b.id, conversation_a.id, "!intruder-room:test", None)
        .expect_err("conversation from another org must be refused");
    assert!(
        matches!(
            error,
            StoreError::Domain(DomainError::Validation { .. })
                | StoreError::Domain(DomainError::NotFound { .. })
        ),
        "unexpected error: {error:?}"
    );

    let cursors_a = store.matrix().read_cursors(org_a.id).expect("cursors A");
    assert_eq!(cursors_a.messages, 7);
    assert_eq!(cursors_a.conversations.updated_at, 500);
    assert_eq!(
        store.matrix().count_failures(org_a.id).expect("failures A"),
        1
    );
}

#[test]
fn ensure_room_twice_is_idempotent_and_refuses_room_of_another_conversation() {
    let scenario = Scenario::new("idempotent-room");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let other = create_conversation(store, &org, &agent);

    let first = store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", Some("!space:test"))
        .expect("first");
    let second = store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", Some("!space:test"))
        .expect("second");
    assert_eq!(first, second, "the second call returns the same row");
    assert_eq!(table_rows(&scenario.path(), "matrix_rooms", org.id), 1);

    let third = store
        .matrix()
        .ensure_room(org.id, conversation.id, "!other-room:test", None)
        .expect("third");
    assert_eq!(third.room_id, "!room:test");
    assert_eq!(third.space.as_deref(), Some("!space:test"));

    let error = store
        .matrix()
        .ensure_room(org.id, other.id, "!room:test", None)
        .expect_err("room of another conversation must be refused");
    assert!(
        matches!(error, StoreError::Domain(DomainError::Conflict { .. })),
        "unexpected error: {error:?}"
    );
    assert_eq!(table_rows(&scenario.path(), "matrix_rooms", org.id), 1);
}

#[test]
fn mark_room_ready_is_idempotent() {
    let scenario = Scenario::new("ready");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let ghost = create_conversation(store, &org, &agent);

    let room = store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", None)
        .expect("room");
    assert_eq!(room.state, StateRoom::Creating);

    scenario.clock.define(2_000);
    let ready = store
        .matrix()
        .mark_room_ready(org.id, conversation.id)
        .expect("ready");
    assert_eq!(ready.state, StateRoom::Ready);
    assert_eq!(ready.updated_at, 2_000);

    scenario.clock.define(3_000);
    let from_new = store
        .matrix()
        .mark_room_ready(org.id, conversation.id)
        .expect("ready again");
    assert_eq!(from_new.state, StateRoom::Ready);
    assert_eq!(from_new.updated_at, 2_000, "already ready is not rewritten");

    let error = store
        .matrix()
        .mark_room_ready(org.id, ghost.id)
        .expect_err("conversation without a room");
    assert!(error.is_not_found(), "unexpected error: {error:?}");
}

#[test]
fn marking_room_ready_writes_customer_name_that_room_uses() {
    let scenario = Scenario::new("ready-with-name");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let without_name = create_conversation(store, &org, &agent);

    store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", None)
        .expect("room");
    let creating = store
        .matrix()
        .room(org.id, conversation.id)
        .expect("reads the room")
        .expect("room exists");
    assert_eq!(creating.name_client_mirrored, None, "born without a name");

    scenario.clock.define(2_000);
    let ready = store
        .matrix()
        .mark_room_ready_with_name(org.id, conversation.id, Some("Maria"))
        .expect("ready with name");
    assert_eq!(ready.state, StateRoom::Ready);
    assert_eq!(ready.name_client_mirrored.as_deref(), Some("Maria"));
    assert_eq!(ready.updated_at, 2_000);

    scenario.clock.define(3_000);
    let from_new = store
        .matrix()
        .mark_room_ready_with_name(org.id, conversation.id, Some("Other"))
        .expect("ready again");
    assert_eq!(from_new.name_client_mirrored.as_deref(), Some("Maria"));
    assert_eq!(from_new.updated_at, 2_000);

    store
        .matrix()
        .ensure_room(org.id, without_name.id, "!room-without-name:test", None)
        .expect("room without a name");
    let ready = store
        .matrix()
        .mark_room_ready(org.id, without_name.id)
        .expect("ready without name");
    assert_eq!(ready.name_client_mirrored, None);
}

#[test]
fn setting_mirrored_customer_name_is_idempotent_and_filtered_by_org() {
    let scenario = Scenario::new("mirrored-name");
    let store = scenario.store();
    let org = create_org(store, "org");
    let other_org = create_org(store, "other-org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", None)
        .expect("room");
    store
        .matrix()
        .mark_room_ready(org.id, conversation.id)
        .expect("ready");

    scenario.clock.define(2_000);
    let with_name = store
        .matrix()
        .set_mirrored_customer_name(org.id, conversation.id, "Ana")
        .expect("records the name");
    assert_eq!(with_name.name_client_mirrored.as_deref(), Some("Ana"));
    assert_eq!(with_name.updated_at, 2_000);

    scenario.clock.define(3_000);
    let from_new = store
        .matrix()
        .set_mirrored_customer_name(org.id, conversation.id, "Ana")
        .expect("records again");
    assert_eq!(from_new.updated_at, 2_000, "the same name does not rewrite");

    let swapped = store
        .matrix()
        .set_mirrored_customer_name(org.id, conversation.id, "Ana Maria")
        .expect("new name");
    assert_eq!(swapped.name_client_mirrored.as_deref(), Some("Ana Maria"));

    let error = store
        .matrix()
        .set_mirrored_customer_name(other_org.id, conversation.id, "Invasora")
        .expect_err("room of another org");
    assert!(error.is_not_found(), "unexpected error: {error:?}");
    assert!(
        store
            .matrix()
            .room(other_org.id, conversation.id)
            .expect("reads through the other org")
            .is_none()
    );

    let empty = store
        .matrix()
        .set_mirrored_customer_name(org.id, conversation.id, "   ")
        .expect_err("empty name");
    assert!(
        matches!(empty, StoreError::Domain(DomainError::Validation { .. })),
        "unexpected error: {empty:?}"
    );
}

#[test]
fn mirrored_name_migration_keeps_existing_room_with_empty_column() {
    let scenario = Scenario::with_version("old-mirrored-name", Some(9));
    let org_id = uuid::Uuid::now_v7();
    let agent_id = uuid::Uuid::now_v7();
    let conversation_id = uuid::Uuid::now_v7();
    {
        let conn = rusqlite::Connection::open(scenario.path()).expect("opens the old database");
        conn.execute_batch(&format!(
            "INSERT INTO orgs (id, name, slug, created_at, updated_at)
                VALUES ('{org_id}', 'Old org', 'old-org', 1, 1);
             INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
                VALUES ('{agent_id}', '{org_id}', 'Agent', 'agent', 'antigravity2api',
                        'gemini', 1, 1);
             INSERT INTO conversations (id, org_id, agent_id, channel, created_at, updated_at)
                VALUES ('{conversation_id}', '{org_id}', '{agent_id}', 'whatsapp', 1, 1);
             INSERT INTO matrix_rooms
                (conversation_id, org_id, room_id, state, created_at, updated_at)
                VALUES ('{conversation_id}', '{org_id}', '!old-room:test', 'ready', 1, 1);"
        ))
        .expect("writes the room in the previous version");
    }

    let store = scenario.store();
    assert_eq!(
        file_version(&scenario.path()).expect("reads version"),
        Some(poph_store::harness_target_version())
    );
    let org: OrgId = org_id.to_string().parse().expect("valid org");
    let conversation: ConversationId = conversation_id
        .to_string()
        .parse()
        .expect("valid conversation");
    let room = store
        .matrix()
        .room(org, conversation)
        .expect("reads the room")
        .expect("the old room remains in the database");
    assert_eq!(room.room_id, "!old-room:test");
    assert_eq!(room.state, StateRoom::Ready);
    assert_eq!(room.name_client_mirrored, None);
}

#[test]
fn setting_room_space_is_idempotent_and_accepts_removing_room_from_space() {
    let scenario = Scenario::new("room-space");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let other_org = create_org(store, "other-org");

    store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", None)
        .expect("room");

    scenario.clock.define(2_000);
    let posta = store
        .matrix()
        .set_space_of_room(org.id, conversation.id, Some("!space:test"))
        .expect("puts in the space");
    assert_eq!(posta.space.as_deref(), Some("!space:test"));
    assert_eq!(posta.updated_at, 2_000);

    scenario.clock.define(3_000);
    let from_new = store
        .matrix()
        .set_space_of_room(org.id, conversation.id, Some("!space:test"))
        .expect("puts again");
    assert_eq!(from_new.space.as_deref(), Some("!space:test"));
    assert_eq!(
        from_new.updated_at, 2_000,
        "the same space does not rewrite"
    );

    let moved = store
        .matrix()
        .set_space_of_room(org.id, conversation.id, Some("!other-space:test"))
        .expect("moves space");
    assert_eq!(moved.space.as_deref(), Some("!other-space:test"));
    assert_eq!(moved.updated_at, 3_000);

    let without_space = store
        .matrix()
        .set_space_of_room(org.id, conversation.id, None)
        .expect("removes from the space");
    assert_eq!(without_space.space, None);

    let error = store
        .matrix()
        .set_space_of_room(other_org.id, conversation.id, Some("!space:test"))
        .expect_err("room of another org");
    assert!(error.is_not_found(), "unexpected error: {error:?}");
    assert_eq!(
        store
            .matrix()
            .room(org.id, conversation.id)
            .expect("room")
            .expect("exists")
            .space,
        None,
        "the attempt from another org cannot touch the room"
    );
}

#[test]
fn linking_and_unlinking_are_idempotent_and_backfill_cutoff_follows_last_link() {
    let scenario = Scenario::new("org");
    let store = scenario.store();
    let org = create_org(store, "org");

    let initial = store.matrix().state(org.id).expect("initial state");
    assert!(!initial.linked);
    assert_eq!(initial.linked_at, None);
    assert_eq!(initial.updated_at, 0);

    scenario.clock.define(1_000);
    let linked = store.matrix().enable(org.id).expect("enables");
    assert!(linked.linked);
    assert_eq!(linked.linked_at, Some(1_000));
    assert_eq!(store.matrix().linked_orgs().expect("linked").len(), 1);

    scenario.clock.define(2_000);
    let repeated_item = store.matrix().enable(org.id).expect("enables again");
    assert_eq!(repeated_item, linked, "the second enablement is a no-op");

    scenario.clock.define(3_000);
    let disabled = store.matrix().disable(org.id).expect("disables");
    assert!(!disabled.linked);
    assert_eq!(disabled.linked_at, Some(1_000), "the cutoff is not erased");
    assert_eq!(disabled.updated_at, 3_000);

    scenario.clock.define(4_000);
    let disabled_again = store.matrix().disable(org.id).expect("disables again");
    assert_eq!(disabled_again, disabled);
    assert!(
        store.matrix().linked_orgs().expect("linked").is_empty(),
        "a disabled org does not appear to the loop"
    );

    scenario.clock.define(5_000);
    let religada = store.matrix().enable(org.id).expect("religa");
    assert!(religada.linked);
    assert_eq!(religada.linked_at, Some(5_000));
}

#[test]
fn cursors_only_advance() {
    let scenario = Scenario::new("cursors");
    let store = scenario.store();
    let org = create_org(store, "org");

    let zero = store.matrix().read_cursors(org.id).expect("cursors");
    assert_eq!(zero.messages, 0);
    assert_eq!(zero.version, 0);

    let andou = store.matrix().advance_messages(org.id, 10).expect("10");
    assert_eq!(andou.messages, 10);
    assert_eq!(andou.version, 1);

    let returned = store.matrix().advance_messages(org.id, 5).expect("5");
    assert_eq!(returned.messages, 10, "the cursor does not go back");
    assert_eq!(
        returned.version, 1,
        "nor does the version go up for nothing"
    );

    let same = store
        .matrix()
        .advance_messages(org.id, 10)
        .expect("10 again");
    assert_eq!(same, returned, "repeating the same batch is a no-op");

    let forward = store.matrix().advance_messages(org.id, 12).expect("12");
    assert_eq!(forward.messages, 12);
    assert_eq!(forward.version, 2);

    let conversations = store
        .matrix()
        .advance_conversations(org.id, 500, "conv-b")
        .expect("conversations");
    assert_eq!(conversations.conversations.updated_at, 500);
    assert_eq!(conversations.conversations.id, "conv-b");

    let atras = store
        .matrix()
        .advance_conversations(org.id, 500, "conv-a")
        .expect("conversations behind");
    assert_eq!(atras.conversations.id, "conv-b");
    assert_eq!(atras.conversations.updated_at, 500);

    let advanced = store
        .matrix()
        .advance_conversations(org.id, 501, "conv-a")
        .expect("conversations ahead");
    assert_eq!(advanced.conversations.updated_at, 501);
    assert_eq!(advanced.conversations.id, "conv-a");
}

#[test]
fn failure_of_same_message_updates_instead_of_duplicating() {
    let scenario = Scenario::new("failures");
    let store = scenario.store();
    let org = create_org(store, "org");
    let mensagem = MessageId::generate();

    scenario.clock.define(1_000);
    let first = store
        .matrix()
        .register_failure(org.id, mensagem, "M_UNKNOWN", 1)
        .expect("first failure");
    assert_eq!(first.motivo, "M_UNKNOWN");
    assert_eq!(first.attempts, 1);
    assert_eq!(first.created_at, 1_000);

    scenario.clock.define(2_000);
    let second = store
        .matrix()
        .register_failure(org.id, mensagem, "timeout", 3)
        .expect("second failure");
    assert_eq!(second.id, first.id, "it is the same row");
    assert_eq!(second.motivo, "timeout");
    assert_eq!(second.attempts, 3);
    assert_eq!(second.created_at, 1_000, "the creation stays");
    assert_eq!(second.updated_at, 2_000);
    assert_eq!(store.matrix().count_failures(org.id).expect("counts"), 1);

    let listed = store.matrix().list_failures(org.id, 50).expect("lists");
    assert_eq!(listed.len(), 1);

    assert!(
        store
            .matrix()
            .remove_failure(org.id, mensagem)
            .expect("remove")
    );
    assert!(
        !store
            .matrix()
            .remove_failure(org.id, mensagem)
            .expect("removes again")
    );
    assert_eq!(store.matrix().count_failures(org.id).expect("counts"), 0);

    let empty = store
        .matrix()
        .register_failure(org.id, mensagem, "  ", 1)
        .expect_err("empty reason");
    assert!(matches!(
        empty,
        StoreError::Domain(DomainError::Validation { .. })
    ));
    let long = store
        .matrix()
        .register_failure(org.id, mensagem, &"x".repeat(65), 1)
        .expect_err("long reason");
    assert!(matches!(
        long,
        StoreError::Domain(DomainError::Validation { .. })
    ));
}

#[test]
fn ensure_space_is_idempotent_per_department_and_refuses_space_of_another() {
    let scenario = Scenario::new("spaces");
    let store = scenario.store();
    let org = create_org(store, "org");
    let commercial = create_department(store, &org, "Sales");
    let support = create_department(store, &org, "Support");

    let first_value = store
        .matrix()
        .ensure_space(
            org.id,
            commercial.id,
            "!space:test",
            "#space:test",
            SpaceOrigin::Automatic,
        )
        .expect("first");
    let second_value = store
        .matrix()
        .ensure_space(
            org.id,
            commercial.id,
            "!space:test",
            "#space:test",
            SpaceOrigin::Linked,
        )
        .expect("second");
    assert_eq!(
        first_value, second_value,
        "the second call returns the same space"
    );
    assert_eq!(
        second_value.origin,
        SpaceOrigin::Automatic,
        "the first one wins"
    );
    assert_eq!(store.matrix().list_spaces(org.id).expect("lists").len(), 1);

    let error = store
        .matrix()
        .ensure_space(
            org.id,
            support.id,
            "!space:test",
            "#other-alias:test",
            SpaceOrigin::Linked,
        )
        .expect_err("space of another department");
    assert!(
        matches!(error, StoreError::Domain(DomainError::Conflict { .. })),
        "unexpected error: {error:?}"
    );

    let another = store
        .matrix()
        .ensure_space(
            org.id,
            support.id,
            "!support-space:test",
            "#support-space:test",
            SpaceOrigin::Linked,
        )
        .expect("support space");
    assert_eq!(another.departamento, support.id);
    assert_eq!(store.matrix().list_spaces(org.id).expect("lists").len(), 2);
}

#[test]
fn no_column_of_module_tables_stores_customer_text_phone_or_token() {
    let scenario = Scenario::new("columns");
    let store = scenario.store();

    let expected_value: [(&str, &[&str]); 5] = [
        (
            "matrix_orgs",
            &["org_id", "enabled", "enabled_at", "updated_at"],
        ),
        (
            "matrix_rooms",
            &[
                "conversation_id",
                "org_id",
                "room_id",
                "space_room_id",
                "last_status",
                "client_name_mirrored",
                "state",
                "created_at",
                "updated_at",
            ],
        ),
        (
            "matrix_spaces",
            &[
                "id",
                "org_id",
                "department_id",
                "space_room_id",
                "alias",
                "origin",
                "created_at",
                "updated_at",
            ],
        ),
        (
            "matrix_state",
            &[
                "org_id",
                "messages_cursor",
                "messages_cursor_id",
                "conversations_cursor_at",
                "conversations_cursor_id",
                "version",
                "updated_at",
            ],
        ),
        (
            "matrix_failures",
            &[
                "id",
                "org_id",
                "message_id",
                "reason",
                "attempts",
                "created_at",
                "updated_at",
            ],
        ),
    ];

    for (table, columns_expected) in expected_value {
        let columns = store.columns(table).expect("reads columns");
        let mut columns_sorted = columns.clone();
        columns_sorted.sort();
        let mut expected_sorted = columns_expected.to_vec();
        expected_sorted.sort();
        assert_eq!(
            columns_sorted, expected_sorted,
            "columns of {table} changed: apart from `client_name_mirrored` (MX-33), no column of the \
             module stores customer text"
        );
        assert!(
            columns.iter().any(|column| column == "org_id"),
            "table {table} without org_id"
        );
    }
}

#[test]
fn message_delay_counts_only_what_still_needs_mirroring() {
    let scenario = Scenario::new("delay");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let other_org = create_org(store, "other-org");
    let other_agent = create_agent(store, &other_org, "agent");
    let other_conversation = create_conversation(store, &other_org, &other_agent);

    assert_eq!(
        store.matrix().delay_of_messages(org.id, 0).expect("empty"),
        poph_store::DelayMatrix::default(),
        "with no message the delay is zero and there is no oldest one"
    );

    scenario.clock.define(5_000);
    let first = write_message(store, &org, &conversation, "first");
    scenario.clock.define(6_000);
    write_message(store, &org, &conversation, "second");
    store
        .messages()
        .write(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Tool,
                texto: "tool call".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: Origin::Agente,
                author_name: None,
            },
        )
        .expect("tool message");
    write_message(store, &other_org, &other_conversation, "from the other org");

    let delay = store
        .matrix()
        .delay_of_messages(org.id, 0)
        .expect("org delay");
    assert_eq!(delay.pending, 2, "only the two mirrorable messages");
    assert_eq!(delay.oldest_at, Some(5_000));

    let rowid = store
        .messages()
        .since(0, 10)
        .expect("reads the messages")
        .into_iter()
        .find(|mensagem| mensagem.id == first)
        .expect("first message in the incremental read")
        .rowid;
    let later = store
        .matrix()
        .delay_of_messages(org.id, rowid)
        .expect("delay after the cursor");
    assert_eq!(later.pending, 1);
    assert_eq!(later.oldest_at, Some(6_000));

    assert_eq!(
        store
            .matrix()
            .delay_of_messages(other_org.id, 0)
            .expect("delay of the other org")
            .pending,
        1
    );
}

#[test]
fn disabling_space_deletes_row_and_forgets_rooms_without_touching_rest() {
    let scenario = Scenario::new("disable-space");
    let store = scenario.store();
    let org = create_org(store, "org");
    let agent = create_agent(store, &org, "agent");
    let conversation = create_conversation(store, &org, &agent);
    let other_conversation = create_conversation(store, &org, &agent);
    let commercial = create_department(store, &org, "Sales");
    let support = create_department(store, &org, "Support");
    let other_org = create_org(store, "other-org");
    let other_agent = create_agent(store, &other_org, "agent");
    let conversation_of_other = create_conversation(store, &other_org, &other_agent);
    let department_of_other = create_department(store, &other_org, "Sales");

    store
        .matrix()
        .ensure_space(
            org.id,
            commercial.id,
            "!space:test",
            "#dep_sales:test",
            SpaceOrigin::Automatic,
        )
        .expect("sales space");
    store
        .matrix()
        .ensure_space(
            org.id,
            support.id,
            "!support:test",
            "#dep_support:test",
            SpaceOrigin::Linked,
        )
        .expect("support space");
    store
        .matrix()
        .ensure_room(org.id, conversation.id, "!room:test", Some("!space:test"))
        .expect("room in the space");
    store
        .matrix()
        .ensure_room(
            org.id,
            other_conversation.id,
            "!room-2:test",
            Some("!support:test"),
        )
        .expect("another room in the support space");
    store
        .matrix()
        .ensure_space(
            other_org.id,
            department_of_other.id,
            "!other-org-space:test",
            "#dep_other_org:test",
            SpaceOrigin::Automatic,
        )
        .expect("space of the other org");
    store
        .matrix()
        .ensure_room(
            other_org.id,
            conversation_of_other.id,
            "!other-org-room:test",
            Some("!other-org-space:test"),
        )
        .expect("room of the other org");

    scenario.clock.define(9_000);
    let switched_off = store
        .matrix()
        .disable_space(org.id, commercial.id)
        .expect("disables the space");
    assert!(switched_off.removed, "the space row is gone");
    assert_eq!(
        switched_off.rooms_forgotten, 1,
        "only the room of that space"
    );

    assert_eq!(
        store.matrix().space(org.id, commercial.id).expect("reads"),
        None,
        "the department is left without a recorded space"
    );
    assert_eq!(
        store
            .matrix()
            .room(org.id, conversation.id)
            .expect("room")
            .expect("exists")
            .space,
        None,
        "the room is no longer registered in the space"
    );
    assert_eq!(
        store
            .matrix()
            .room(org.id, other_conversation.id)
            .expect("support room")
            .expect("exists")
            .space
            .as_deref(),
        Some("!support:test"),
        "the other space was not touched"
    );
    assert!(
        store
            .matrix()
            .space(org.id, support.id)
            .expect("reads")
            .is_some(),
        "the support space remains recorded"
    );
    assert_eq!(
        store
            .matrix()
            .room(other_org.id, conversation_of_other.id)
            .expect("room of the other org")
            .expect("exists")
            .space
            .as_deref(),
        Some("!other-org-space:test"),
        "the other org is not affected"
    );
    assert_eq!(
        store
            .matrix()
            .room(org.id, conversation.id)
            .expect("room")
            .expect("exists")
            .state,
        StateRoom::Creating,
        "the room row remains there (the MX-08 one stays in `creating` until it is ready)"
    );

    let from_new = store
        .matrix()
        .disable_space(org.id, commercial.id)
        .expect("disables again");
    assert_eq!(
        from_new,
        poph_store::SpaceDisabled::default(),
        "without a recorded space, nothing happens"
    );
}
