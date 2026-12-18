use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{NewAgent, NewOrg, Store, harness_target_version};
use rusqlite::{Connection, params};
use serde_json::json;

const INDEX: &str = "ux_integrations_whatsapp_connected_phone";

struct Folder {
    path: PathBuf,
}

impl Folder {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "poph-whatsapp-unique-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("creates the test folder");
        Self { path }
    }

    fn harness(&self) -> PathBuf {
        self.path.join("harness.db")
    }

    fn rag(&self) -> PathBuf {
        self.path.join("rag.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn open_connection(path: &PathBuf) -> Connection {
    let conn = Connection::open(path).expect("opens the database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("enables foreign keys");
    conn
}

struct Integration<'a> {
    id: &'a str,
    org: &'a str,
    agent: &'a str,
    kind: &'a str,
    config: &'a str,
    status: &'a str,
    state: &'a str,
}

impl<'a> Integration<'a> {
    fn whatsapp(id: &'a str, org: &'a str, agent: &'a str, config: &'a str) -> Self {
        Self {
            id,
            org,
            agent,
            kind: "whatsapp",
            config,
            status: "active",
            state: "connected",
        }
    }

    fn status(mut self, status: &'a str) -> Self {
        self.status = status;
        self
    }

    fn state(mut self, state: &'a str) -> Self {
        self.state = state;
        self
    }

    fn kind(mut self, kind: &'a str) -> Self {
        self.kind = kind;
        self
    }

    fn insert(&self, conn: &Connection) -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO integrations
                (id, org_id, agent_id, kind, config_json, secrets_enc, status, connection_state,
                 version, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, 1, 1, 1)",
            params![
                self.id,
                self.org,
                self.agent,
                self.kind,
                self.config,
                self.status,
                self.state
            ],
        )
    }
}

fn assert_unique_conflict(result: rusqlite::Result<usize>, context: &str) {
    let error = result.expect_err(context);
    let message = error.to_string();
    assert!(
        message.contains("UNIQUE constraint failed") && message.contains(INDEX),
        "{context}: {message}"
    );
}

fn fixture() -> (Folder, Store, String, String, String, String) {
    let folder = Folder::new("fixture");
    let store = Store::open_at(&folder.harness(), &folder.rag()).expect("opens the store");
    let org_a = store
        .orgs()
        .create(NewOrg {
            name: "Org A".to_owned(),
            slug: "org-a".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the first org")
        .id
        .to_string();
    let org_b = store
        .orgs()
        .create(NewOrg {
            name: "Org B".to_owned(),
            slug: "org-b".to_owned(),
            config_json: String::new(),
        })
        .expect("creates the second org")
        .id
        .to_string();
    let agent_a = store
        .agents()
        .create(
            org_a.parse().expect("org a id"),
            NewAgent {
                name: "Agent A".to_owned(),
                slug: "agent-a".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the first agent")
        .id
        .to_string();
    let agent_b = store
        .agents()
        .create(
            org_b.parse().expect("org b id"),
            NewAgent {
                name: "Agent B".to_owned(),
                slug: "agent-b".to_owned(),
                ..Default::default()
            },
        )
        .expect("creates the second agent")
        .id
        .to_string();
    (folder, store, org_a, org_b, agent_a, agent_b)
}

#[test]
fn migration_0041_applies_to_schema_40_and_creates_the_partial_unique_index() {
    let folder = Folder::new("migration");
    let path = folder.harness();
    let conn = open_connection(&path);
    let up_to_40: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 40)
        .collect();
    assert_eq!(up_to_40.last().expect("previous last").version, 40);
    migrate(&conn, "harness.db", &path, &up_to_40, 1).expect("migrates up to 40");
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
         VALUES ('org-41', 'Org', 'org-41', 1, 1)",
        [],
    )
    .expect("old org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES ('agent-41', 'org-41', 'Agent', 'agent-41', 'antigravity2api', 'gemini', 1, 1)",
        [],
    )
    .expect("old agent");
    Integration::whatsapp(
        "integration-41",
        "org-41",
        "agent-41",
        &json!({"phone": "5511900000041"}).to_string(),
    )
    .insert(&conn)
    .expect("old connected integration");
    let before: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [INDEX],
            |row| row.get(0),
        )
        .expect("counts indexes before");
    assert_eq!(before, 0);

    let report =
        migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates to 41");
    assert_eq!(report.version_before, 40);
    assert_eq!(report.version_after, 41);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].version, 41);
    assert_eq!(report.applied[0].name, "0041_whatsapp_unique_phone");
    assert_eq!(harness_target_version(), 41);
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM integrations", [], |row| row.get(0))
        .expect("counts integrations");
    assert_eq!(rows, 1);
    let state: String = conn
        .query_row(
            "SELECT connection_state FROM integrations WHERE id = 'integration-41'",
            [],
            |row| row.get(0),
        )
        .expect("reads old state");
    assert_eq!(state, "connected");
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?1 AND tbl_name = 'integrations'",
            [INDEX],
            |row| row.get(0),
        )
        .expect("unique index");
    assert!(sql.contains("CREATE UNIQUE INDEX"));
    assert!(sql.contains("WHERE kind = 'whatsapp'"));
    assert!(sql.contains("connection_state = 'connected'"));
    assert!(sql.contains("json_valid(config_json)"));
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    assert_unique_conflict(
        Integration::whatsapp(
            "integration-41-duplicate",
            "org-41",
            "agent-41",
            &json!({"phone": "5511900000041"}).to_string(),
        )
        .insert(&conn),
        "a fresh database applies the index",
    );
}

#[test]
fn unique_phone_index_rejects_second_connected_whatsapp_across_orgs() {
    let (folder, _store, org_a, org_b, agent_a, agent_b) = fixture();
    let conn = open_connection(&folder.harness());
    let phone = "5511900000042";
    let other = "5511900000043";
    let config = json!({"phone": phone}).to_string();
    Integration::whatsapp("holder", &org_a, &agent_a, &config)
        .insert(&conn)
        .expect("first holder");

    assert_unique_conflict(
        Integration::whatsapp("same-org", &org_a, &agent_a, &config).insert(&conn),
        "same org another connected WhatsApp integration",
    );
    assert_unique_conflict(
        Integration::whatsapp("other-org", &org_b, &agent_b, &config).insert(&conn),
        "another org another connected WhatsApp integration",
    );
    assert_unique_conflict(
        Integration::whatsapp("inactive", &org_b, &agent_b, &config)
            .status("inactive")
            .insert(&conn),
        "an inactive integration is not archived",
    );

    Integration::whatsapp("disconnected", &org_b, &agent_b, &config)
        .state("disconnected")
        .insert(&conn)
        .expect("same phone on a disconnected channel is allowed");
    Integration::whatsapp("archived", &org_b, &agent_b, &config)
        .status("archived")
        .insert(&conn)
        .expect("same phone on an archived channel is allowed");
    Integration::whatsapp("other-kind", &org_b, &agent_b, &config)
        .kind("sms")
        .insert(&conn)
        .expect("same phone on another kind is allowed");
    Integration::whatsapp(
        "other-phone",
        &org_b,
        &agent_b,
        &json!({"phone": other}).to_string(),
    )
    .insert(&conn)
    .expect("a different phone is allowed");

    for (id, config) in [
        ("missing-a", json!({})),
        ("missing-b", json!({"instance": "x"})),
        ("empty-a", json!({"phone": ""})),
        ("empty-b", json!({"phone": ""})),
        ("blank-a", json!({"phone": "   "})),
        ("blank-b", json!({"phone": "   "})),
        ("null-a", json!({"phone": null})),
        ("null-b", json!({"phone": null})),
        ("broken-a", json!("not-json")),
        ("broken-b", json!("not-json")),
    ] {
        Integration::whatsapp(id, &org_b, &agent_b, &config.to_string())
            .insert(&conn)
            .expect("rows without a phone do not collide");
    }
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
}
