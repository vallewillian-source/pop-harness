use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{HARNESS_MIGRATIONS, Store, file_version, harness_target_version};
use poph_types::{ClosedBy, EventActor, RecordEventKind, RecordId, RecordStatus};
use rusqlite::Connection;

const MIGRATION: &str = "0012_cases_and_events";

fn folder_new(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("poph-cases-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the test folder");
    folder
}

fn index_of_migration() -> usize {
    HARNESS_MIGRATIONS
        .iter()
        .position(|migration| migration.name == MIGRATION)
        .expect("the Case migration is registered in MIGRACOES_HARNESS")
}

fn connection(path: &std::path::Path) -> Connection {
    let conn = Connection::open(path).expect("opens the database to check");
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 2000;")
        .expect("pragmas");
    conn
}

fn seed_org_and_agent(conn: &Connection, label: &str) -> (String, String) {
    let org = uuid::Uuid::now_v7().to_string();
    let agent = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, ?2, ?3, 1, 1)",
        rusqlite::params![org, format!("Org {label}"), format!("org-{label}")],
    )
    .expect("org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'antigravity2api', 'gemini', 1, 1)",
        rusqlite::params![
            agent,
            org,
            format!("Agent {label}"),
            format!("agent-{label}")
        ],
    )
    .expect("agent");
    (org, agent)
}

fn seed_conversation(
    conn: &Connection,
    org: &str,
    agent: &str,
    status: &str,
    peer: Option<&str>,
    created_at: i64,
    updated_at: i64,
) -> String {
    let conversation = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO conversations
            (id, org_id, agent_id, channel, external_peer, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'whatsapp', ?4, ?5, ?6, ?7)",
        rusqlite::params![
            conversation,
            org,
            agent,
            peer,
            status,
            created_at,
            updated_at
        ],
    )
    .expect("conversation");
    conversation
}

fn seed_message(conn: &Connection, org: &str, conversation: &str, created_at: i64) {
    conn.execute(
        "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, created_at)
         VALUES (?1, ?2, ?3, 'in', 'user', 'hi', ?4)",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            org,
            conversation,
            created_at
        ],
    )
    .expect("message");
}

struct DatabaseOld {
    folder: PathBuf,
    conversations: Vec<(String, String, String)>,
}

impl DatabaseOld {
    fn build(label: &str) -> Self {
        let folder = folder_new(label);
        let harness = folder.join("harness.db");
        let before = index_of_migration();
        let mut conversations = Vec::new();
        {
            let conn = Connection::open(&harness).expect("opens the old database");
            migrate(
                &conn,
                "harness.db",
                &harness,
                &HARNESS_MIGRATIONS[..before],
                1,
            )
            .expect("migrates up to the previous version");
            conn.execute_batch("PRAGMA foreign_keys = ON;")
                .expect("pragma");

            let (org_a, agent_a) = seed_org_and_agent(&conn, "a");
            let (org_b, agent_b) = seed_org_and_agent(&conn, "b");

            let opened = seed_conversation(
                &conn,
                &org_a,
                &agent_a,
                "open",
                Some("5521900000001"),
                1_000,
                1_500,
            );
            seed_message(&conn, &org_a, &opened, 1_100);
            seed_message(&conn, &org_a, &opened, 1_500);

            let transferred = seed_conversation(
                &conn,
                &org_a,
                &agent_a,
                "transferred",
                Some("5521900000002"),
                2_000,
                2_200,
            );

            let closed = seed_conversation(
                &conn,
                &org_a,
                &agent_a,
                "closed",
                Some("5521900000003"),
                3_000,
                3_900,
            );
            seed_message(&conn, &org_a, &closed, 3_100);

            let closed_empty =
                seed_conversation(&conn, &org_a, &agent_a, "closed", None, 4_000, 4_050);

            let of_other_org = seed_conversation(
                &conn,
                &org_b,
                &agent_b,
                "open",
                Some("5521900000004"),
                5_000,
                5_000,
            );

            for (scenario, id, org) in [
                ("open", &opened, &org_a),
                ("transferred", &transferred, &org_a),
                ("closed", &closed, &org_a),
                ("closed-without-message", &closed_empty, &org_a),
                ("other-org", &of_other_org, &org_b),
            ] {
                conversations.push((scenario.to_owned(), id.clone(), org.clone()));
            }
        }
        Self {
            folder,
            conversations,
        }
    }

    fn harness(&self) -> PathBuf {
        self.folder.join("harness.db")
    }

    fn id(&self, scenario: &str) -> &str {
        &self
            .conversations
            .iter()
            .find(|(nome, _, _)| nome == scenario)
            .expect("seeded scenario")
            .1
    }
}

impl Drop for DatabaseOld {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct CaseStored {
    id: String,
    status: String,
    aberta_em: i64,
    fechada_em: Option<i64>,
    fechada_por: Option<String>,
    fechada_motivo: Option<String>,
    agent_id: String,
    canal: String,
    peer_externo: Option<String>,
    version: i64,
}

fn case_of_conversation(conn: &Connection, conversation: &str) -> CaseStored {
    conn.query_row(
        "SELECT id, status, opened_at, closed_at, closed_by, closed_reason, agent_id, channel,
                external_peer, version
           FROM cases WHERE conversation_id = ?1",
        [conversation],
        |row| {
            Ok(CaseStored {
                id: row.get(0)?,
                status: row.get(1)?,
                aberta_em: row.get(2)?,
                fechada_em: row.get(3)?,
                fechada_por: row.get(4)?,
                fechada_motivo: row.get(5)?,
                agent_id: row.get(6)?,
                canal: row.get(7)?,
                peer_externo: row.get(8)?,
                version: row.get(9)?,
            })
        },
    )
    .expect("the conversation has a case")
}

fn count_rows(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).expect("counts")
}

#[test]
fn migration_creates_two_tables_with_combined_indexes() {
    let folder = folder_new("schema");
    let harness = folder.join("harness.db");
    let store = Store::open_at(&harness, &folder.join("rag.db")).expect("opens and migrates");

    for table in ["cases", "case_events"] {
        assert!(
            store.tables().expect("tables").iter().any(|t| t == table),
            "table {table} was not created"
        );
    }
    assert_eq!(
        file_version(&harness).expect("version"),
        Some(harness_target_version())
    );

    let columns = store.columns("cases").expect("case columns");
    for expected in [
        "id",
        "org_id",
        "conversation_id",
        "agent_id",
        "channel",
        "external_peer",
        "status",
        "opened_at",
        "closed_at",
        "closed_by",
        "closed_reason",
        "version",
    ] {
        assert!(
            columns.iter().any(|column| column == expected),
            "cases without column {expected}; they have {columns:?}"
        );
    }
    let columns = store.columns("case_events").expect("event columns");
    for expected in [
        "id",
        "org_id",
        "case_id",
        "execution_id",
        "seq",
        "tipo",
        "actor_kind",
        "actor_ref",
        "payload_json",
        "idempotency_key",
        "created_at",
    ] {
        assert!(
            columns.iter().any(|column| column == expected),
            "case_events without column {expected}; it has {columns:?}"
        );
    }

    let conn = connection(&harness);
    for index in [
        "ux_cases_conversation",
        "ix_cases_org_status",
        "ux_cases_org_id",
        "ux_case_events_seq",
        "ux_case_events_idem",
    ] {
        let exists = count_rows(
            &conn,
            &format!(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = '{index}'"
            ),
        );
        assert_eq!(exists, 1, "index {index} was not created");
    }
}

#[test]
fn backfill_creates_exactly_one_case_per_conversation() {
    let database = DatabaseOld::build("backfill");
    let harness = database.harness();
    let store =
        Store::open_at(&harness, &database.folder.join("rag.db")).expect("opens and migrates");
    assert_eq!(
        file_version(&harness).expect("version"),
        Some(harness_target_version())
    );
    let conn = connection(&harness);

    assert_eq!(
        count_rows(&conn, "SELECT count(*) FROM cases"),
        count_rows(&conn, "SELECT count(*) FROM conversations"),
        "the backfill must create a case for every conversation"
    );
    assert_eq!(
        count_rows(
            &conn,
            "SELECT count(*) FROM conversations c
              WHERE NOT EXISTS (SELECT 1 FROM cases f WHERE f.conversation_id = c.id)"
        ),
        0,
        "a conversation was left without a case"
    );
    assert_eq!(
        count_rows(
            &conn,
            "SELECT count(*) FROM (SELECT conversation_id FROM cases
                WHERE conversation_id IS NOT NULL
                GROUP BY conversation_id HAVING count(*) > 1)"
        ),
        0,
        "some conversation ended up with two cases"
    );

    for (scenario, created_at) in [
        ("open", 1_000),
        ("transferred", 2_000),
        ("other-org", 5_000),
    ] {
        let case = case_of_conversation(&conn, database.id(scenario));
        assert_eq!(
            case.status.parse::<RecordStatus>().expect("valid status"),
            RecordStatus::Open,
            "{scenario} should stay open"
        );
        assert_eq!(
            case.aberta_em, created_at,
            "{scenario}: opened_at is the conversation creation"
        );
        assert_eq!(case.fechada_em, None, "{scenario} cannot have a closing");
        assert_eq!(case.fechada_por, None);
        assert_eq!(case.canal, "whatsapp");
        assert_eq!(case.version, 1);
        assert!(
            !case.agent_id.is_empty(),
            "{scenario} without the interaction agent"
        );
    }

    for scenario in ["closed", "closed-without-message"] {
        let case = case_of_conversation(&conn, database.id(scenario));
        assert_eq!(
            case.status.parse::<RecordStatus>().expect("valid status"),
            RecordStatus::Closed,
            "{scenario} should stay closed"
        );
        assert_eq!(
            case.fechada_por.as_deref(),
            Some(ClosedBy::Migration.as_text())
        );
        assert_eq!(
            case.fechada_em,
            Some(if scenario == "closed" { 3_900 } else { 4_050 }),
            "closed_at is the last known instant of the conversation"
        );
        assert!(
            case.fechada_motivo
                .as_deref()
                .is_some_and(|motivo| !motivo.is_empty()),
            "{scenario} closed without a reason"
        );
    }

    assert_eq!(
        case_of_conversation(&conn, database.id("open"))
            .peer_externo
            .as_deref(),
        Some("5521900000001")
    );
    assert_eq!(
        case_of_conversation(&conn, database.id("closed-without-message")).peer_externo,
        None
    );

    for (_, conversation, _) in &database.conversations {
        let case = case_of_conversation(&conn, conversation);
        case.id
            .parse::<RecordId>()
            .unwrap_or_else(|error| panic!("invalid case id in the backfill: {error}"));
    }

    assert_eq!(
        count_rows(&conn, "SELECT count(*) FROM messages"),
        3,
        "the backfill cannot create or delete a message"
    );

    drop(store);
}

#[test]
fn running_migration_again_does_nothing() {
    let database = DatabaseOld::build("idempotent");
    let store = Store::open_at(&database.harness(), &database.folder.join("rag.db")).expect("abre");
    let before = {
        let conn = connection(&database.harness());
        count_rows(&conn, "SELECT count(*) FROM cases")
    };

    let reports = store.migrate().expect("migrates again");
    assert!(reports.already_up_to_date(), "{reports:?}");

    let conn = connection(&database.harness());
    assert_eq!(count_rows(&conn, "SELECT count(*) FROM cases"), before);

    let sql = HARNESS_MIGRATIONS[index_of_migration()].sql;
    let beginning = sql
        .find("INSERT INTO cases")
        .expect("the backfill is in the migration");
    conn.execute_batch(&sql[beginning..])
        .expect("repeating the backfill cannot fail");
    assert_eq!(count_rows(&conn, "SELECT count(*) FROM cases"), before);
}

#[test]
fn database_refuses_two_cases_for_same_conversation() {
    let database = DatabaseOld::build("single");
    let _store =
        Store::open_at(&database.harness(), &database.folder.join("rag.db")).expect("abre");
    let conn = connection(&database.harness());
    let conversation = database.id("open");
    let org: String = conn
        .query_row(
            "SELECT org_id FROM conversations WHERE id = ?1",
            [conversation],
            |row| row.get(0),
        )
        .expect("conversation org");

    let error = conn
        .execute(
            "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status, opened_at)
             VALUES (?1, ?2, ?3, 'ag', 'whatsapp', 'open', 1)",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), org, conversation],
        )
        .expect_err("the second case of the same conversation must be refused");
    assert!(
        error.to_string().contains("UNIQUE"),
        "unexpected error: {error}"
    );

    conn.execute("DELETE FROM conversations WHERE id = ?1", [conversation])
        .expect("deletes the conversation");
    let without_owner: i64 = conn
        .query_row(
            "SELECT count(*) FROM cases WHERE conversation_id IS NULL",
            [],
            |row| row.get(0),
        )
        .expect("counts");
    assert_eq!(
        without_owner, 1,
        "the case survives the deleted conversation"
    );
    conn.execute(
        "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status, opened_at)
         VALUES (?1, ?2, NULL, 'ag', 'whatsapp', 'open', 2)",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), org],
    )
    .expect("two cases without a conversation do not collide");
}

#[test]
fn database_refuses_case_with_incoherent_status_and_closing() {
    let database = DatabaseOld::build("coerencia");
    let _store =
        Store::open_at(&database.harness(), &database.folder.join("rag.db")).expect("abre");
    let conn = connection(&database.harness());
    let org: String = conn
        .query_row("SELECT org_id FROM conversations LIMIT 1", [], |row| {
            row.get(0)
        })
        .expect("org of the seeded conversation");

    let inserir = |status: &str, fechada_em: Option<i64>, fechada_por: Option<&str>| {
        conn.execute(
            "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status, opened_at,
                                 closed_at, closed_by)
             VALUES (?1, ?2, NULL, 'ag', 'whatsapp', ?3, 1, ?4, ?5)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                org,
                status,
                fechada_em,
                fechada_por
            ],
        )
    };

    assert!(
        inserir("closed", None, Some("agente")).is_err(),
        "closed without a closing instant"
    );
    assert!(
        inserir("closed", Some(10), None).is_err(),
        "closed without a closing author"
    );
    assert!(
        inserir("open", Some(10), Some("agente")).is_err(),
        "open with a closing"
    );
    assert!(
        inserir("opened", None, None).is_err(),
        "status outside the list"
    );
    assert!(
        inserir("closed", Some(10), Some("any_customer")).is_err(),
        "author outside the list"
    );
    assert!(
        inserir("closed", Some(10), Some("migracao")).is_ok(),
        "the coherent pair is accepted"
    );
}

#[test]
fn database_refuses_event_with_text_outside_list_and_across_orgs() {
    let database = DatabaseOld::build("context");
    let _store =
        Store::open_at(&database.harness(), &database.folder.join("rag.db")).expect("abre");
    let conn = connection(&database.harness());
    let org: String = conn
        .query_row("SELECT org_id FROM conversations LIMIT 1", [], |row| {
            row.get(0)
        })
        .expect("org of the seeded conversation");

    let evento = |case: &str, seq: i64, tipo: &str, actor: &str, chave: Option<&str>| {
        conn.execute(
            "INSERT INTO case_events
                (id, org_id, case_id, seq, tipo, actor_kind, idempotency_key, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                org,
                case,
                seq,
                tipo,
                actor,
                chave
            ],
        )
    };

    let case = database.id("open").to_owned();
    let case = case_of_conversation(&conn, &case).id;

    let mut seq = 1;
    for tipo in RecordEventKind::ALL {
        for actor in EventActor::ALL {
            evento(&case, seq, tipo.as_text(), actor.as_text(), None)
                .unwrap_or_else(|error| panic!("{tipo}/{actor} refused by the database: {error}"));
            seq += 1;
        }
    }
    assert!(
        evento(&case, seq, "invented_kind", "sistema", None).is_err(),
        "kind outside the list must be refused"
    );
    assert!(
        evento(&case, seq + 1, "ficha_aberta", "operator", None).is_err(),
        "actor outside the list must be refused"
    );
    assert!(
        evento(&case, seq + 2, "ficha_aberta", "customer", None).is_err(),
        "the customer does not sign a case event"
    );

    let repeated_value = seq - 1;
    assert!(
        evento(&case, repeated_value, "ficha_aberta", "sistema", None).is_err(),
        "a repeated seq in the same case must be refused"
    );

    assert!(evento(&case, seq + 10, "ficha_aberta", "sistema", Some("k1")).is_ok());
    assert!(
        evento(&case, seq + 11, "ficha_aberta", "sistema", Some("k1")).is_err(),
        "a repeated idempotency key must be refused"
    );
    assert!(evento(&case, seq + 12, "ficha_aberta", "sistema", None).is_ok());
    assert!(evento(&case, seq + 13, "ficha_aberta", "sistema", None).is_ok());

    let other_org: String = conn
        .query_row(
            "SELECT id FROM orgs WHERE id <> ?1 LIMIT 1",
            [&org],
            |row| row.get(0),
        )
        .expect("second org");
    let error = conn
        .execute(
            "INSERT INTO case_events (id, org_id, case_id, seq, tipo, actor_kind, created_at)
             VALUES (?1, ?2, ?3, 9000, 'ficha_aberta', 'sistema', 1)",
            rusqlite::params![uuid::Uuid::now_v7().to_string(), other_org, case],
        )
        .expect_err("an event crossing orgs must be refused by the database");
    assert!(
        error.to_string().contains("FOREIGN KEY"),
        "unexpected error: {error}"
    );
}

#[test]
fn events_survive_case_and_disappear_with_it() {
    let database = DatabaseOld::build("cascata");
    let _store =
        Store::open_at(&database.harness(), &database.folder.join("rag.db")).expect("abre");
    let conn = connection(&database.harness());
    let case = case_of_conversation(&conn, database.id("open"));
    conn.execute(
        "INSERT INTO case_events (id, org_id, case_id, seq, tipo, actor_kind, created_at)
         SELECT ?1, org_id, id, 1, 'ficha_aberta', 'sistema', 1 FROM cases WHERE id = ?2",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), case.id],
    )
    .expect("event");
    conn.execute("DELETE FROM cases WHERE id = ?1", [&case.id])
        .expect("deletes the case");
    assert_eq!(
        count_rows(&conn, "SELECT count(*) FROM case_events"),
        0,
        "an orphan event was left in the database"
    );
}
