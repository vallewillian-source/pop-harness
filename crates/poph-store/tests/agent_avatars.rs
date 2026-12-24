use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::backup::ImportTarget;
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Agent, AgentAvatarMetadata, AgentChange, EVENT_AGENT_AVATAR, NewAgent, NewOrg, OrgEvent, Store,
    StoreError, harness_target_version,
};
use poph_types::{AgentAvatarColor, AgentId, DomainError, OrgId};
use rusqlite::{Connection, params};

const T0: i64 = 1_700_000_000_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-agent-avatars-{label}-{}-{n}",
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

fn sha(seed: u8) -> String {
    format!("{seed:02x}").repeat(32)
}

fn metadata(sha256: &str, mime: &str, size_bytes: u64) -> AgentAvatarMetadata {
    AgentAvatarMetadata {
        sha256: sha256.to_owned(),
        mime: mime.to_owned(),
        size_bytes,
        version: sha256[..16].to_owned(),
    }
}

fn create_org(store: &Store, slug: &str) -> OrgId {
    store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
        .id
}

fn create_agent(store: &Store, org: OrgId, slug: &str) -> Agent {
    store
        .agents()
        .create(
            org,
            NewAgent {
                name: format!("Agent {slug}"),
                slug: slug.to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent")
}

fn connection(store: &Store) -> Connection {
    Connection::open(store.harness_path()).expect("opens the database to check")
}

fn validation_field(error: &StoreError) -> &'static str {
    match error {
        StoreError::Domain(DomainError::Validation { field, .. }) => field,
        other => panic!("expected field validation, got {other:?}"),
    }
}

fn avatar_events(store: &Store, org: OrgId) -> Vec<OrgEvent> {
    store
        .org_events()
        .list_since(org, None, 100)
        .expect("lists events")
        .into_iter()
        .filter(|event| event.kind == EVENT_AGENT_AVATAR)
        .collect()
}

fn event_payload(event: &OrgEvent) -> serde_json::Value {
    serde_json::from_str(&event.payload).expect("event payload")
}

#[test]
fn migration_39_to_40_adds_nullable_avatar_columns_and_preserves_rows() {
    let last = HARNESS_MIGRATIONS.last().expect("last migration");
    assert_eq!(last.name, "0044_attachment_declared_size");
    assert_eq!(last.version, 44);
    assert_eq!(harness_target_version(), 44);

    let folder =
        std::env::temp_dir().join(format!("poph-agent-avatars-upgrade-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("upgrade folder");
    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("opens old database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let up_to_39: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 39)
        .collect();
    assert_eq!(up_to_39.last().expect("previous last").version, 39);
    migrate(&conn, "harness.db", &path, &up_to_39, 1).expect("migrates up to 39");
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

    let up_to_40: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 40)
        .collect();
    let report = migrate(&conn, "harness.db", &path, &up_to_40, 2).expect("migrates");
    assert_eq!(report.version_before, 39);
    assert_eq!(report.version_after, 40);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].version, 40);
    assert_eq!(report.applied[0].name, "0040_agent_avatars");

    let avatar_sha: Option<String> = conn
        .query_row(
            "SELECT avatar_sha256 FROM agents WHERE id = 'agent-old'",
            [],
            |row| row.get(0),
        )
        .expect("old agent row");
    let avatar_mime: Option<String> = conn
        .query_row(
            "SELECT avatar_mime FROM agents WHERE id = 'agent-old'",
            [],
            |row| row.get(0),
        )
        .expect("old agent row");
    let avatar_size: Option<i64> = conn
        .query_row(
            "SELECT avatar_size_bytes FROM agents WHERE id = 'agent-old'",
            [],
            |row| row.get(0),
        )
        .expect("old agent row");
    let avatar_version: Option<String> = conn
        .query_row(
            "SELECT avatar_version FROM agents WHERE id = 'agent-old'",
            [],
            |row| row.get(0),
        )
        .expect("old agent row");
    let avatar_border: Option<String> = conn
        .query_row(
            "SELECT avatar_border_color FROM agents WHERE id = 'agent-old'",
            [],
            |row| row.get(0),
        )
        .expect("old agent row");
    assert_eq!(avatar_sha, None);
    assert_eq!(avatar_mime, None);
    assert_eq!(avatar_size, None);
    assert_eq!(avatar_version, None);
    assert_eq!(avatar_border, None);
    let total: i64 = conn
        .query_row("SELECT count(*) FROM agents", [], |row| row.get(0))
        .expect("count");
    assert_eq!(total, 1);

    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(agents)")
        .expect("info")
        .query_map([], |row| row.get(1))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    for column in [
        "avatar_sha256",
        "avatar_mime",
        "avatar_size_bytes",
        "avatar_version",
        "avatar_border_color",
    ] {
        assert_eq!(
            columns
                .iter()
                .filter(|name| name.as_str() == column)
                .count(),
            1,
            "column {column}"
        );
    }
    let index_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master
              WHERE type = 'index' AND name = 'ix_agents_avatar_sha256'
                AND tbl_name = 'agents'",
            [],
            |row| row.get(0),
        )
        .expect("partial index");
    assert!(index_sql.contains("agents (org_id, avatar_sha256)"));
    assert!(index_sql.contains("WHERE avatar_sha256 IS NOT NULL"));
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn sqlite_check_constraints_reject_invalid_avatar_values() {
    let scenario = Scenario::new("checks");
    let store = scenario.store();
    let org = create_org(store, "checks");
    let agent = create_agent(store, org, "checks-agent");
    let conn = connection(store);
    let id = agent.id.to_string();

    for sql in [
        "UPDATE agents SET avatar_border_color = 'purple' WHERE id = ?1",
        "UPDATE agents SET avatar_border_color = '' WHERE id = ?1",
        "UPDATE agents SET avatar_mime = 'image/gif' WHERE id = ?1",
        "UPDATE agents SET avatar_mime = 'image/svg+xml' WHERE id = ?1",
        "UPDATE agents SET avatar_mime = 'text/html' WHERE id = ?1",
        "UPDATE agents SET avatar_size_bytes = 0 WHERE id = ?1",
        "UPDATE agents SET avatar_size_bytes = -5 WHERE id = ?1",
    ] {
        assert!(conn.execute(sql, params![id]).is_err(), "refuses: {sql}");
    }
    for color in AgentAvatarColor::ALL {
        conn.execute(
            "UPDATE agents SET avatar_border_color = ?1 WHERE id = ?2",
            params![color.as_str(), id],
        )
        .expect("accepts canonical color");
    }
    for mime in ["image/png", "image/jpeg", "image/webp"] {
        conn.execute(
            "UPDATE agents SET avatar_mime = ?1, avatar_size_bytes = 2048 WHERE id = ?2",
            params![mime, id],
        )
        .expect("accepts canonical mime");
    }
    conn.execute(
        "UPDATE agents SET avatar_sha256 = NULL, avatar_mime = NULL,
            avatar_size_bytes = NULL, avatar_version = NULL,
            avatar_border_color = NULL
          WHERE id = ?1",
        params![id],
    )
    .expect("accepts nulls");
    assert_eq!(AgentAvatarColor::parse("purple"), None);
}

#[test]
fn set_and_clear_avatar_update_fields_and_version() {
    let scenario = Scenario::new("set-clear");
    let store = scenario.store();
    let org = create_org(store, "set-clear");
    let agent = create_agent(store, org, "set-clear-agent");
    assert_eq!(agent.version, 1);
    assert_eq!(agent.avatar_sha256, None);
    assert_eq!(agent.avatar_mime, None);
    assert_eq!(agent.avatar_size_bytes, None);
    assert_eq!(agent.avatar_version, None);
    assert_eq!(agent.avatar_border_color, None);

    let digest = sha(0xAA);
    let stored = store
        .agents()
        .set_avatar(
            org,
            agent.id,
            1,
            metadata(&digest, "image/png", 1234),
            Some(Some("teal".to_owned())),
        )
        .expect("sets the avatar");
    assert_eq!(stored.version, 2);
    assert_eq!(stored.avatar_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(stored.avatar_mime.as_deref(), Some("image/png"));
    assert_eq!(stored.avatar_size_bytes, Some(1234));
    assert_eq!(stored.avatar_version.as_deref(), Some(&digest[..16]));
    assert_eq!(stored.avatar_border_color.as_deref(), Some("teal"));

    let cleared = store
        .agents()
        .clear_avatar(org, agent.id, 2)
        .expect("clears the avatar");
    assert_eq!(cleared.version, 3);
    assert_eq!(cleared.avatar_sha256, None);
    assert_eq!(cleared.avatar_mime, None);
    assert_eq!(cleared.avatar_size_bytes, None);
    assert_eq!(cleared.avatar_version, None);
    assert_eq!(cleared.avatar_border_color.as_deref(), Some("teal"));

    let again = store
        .agents()
        .clear_avatar(org, agent.id, 3)
        .expect("clearing again is idempotent");
    assert_eq!(again.version, 3);
    assert_eq!(again.avatar_sha256, None);
}

#[test]
fn avatar_writes_enforce_expected_version() {
    let scenario = Scenario::new("conflict");
    let store = scenario.store();
    let org = create_org(store, "conflict");
    let agent = create_agent(store, org, "conflict-agent");
    let digest = sha(0xBB);
    store
        .agents()
        .set_avatar(org, agent.id, 1, metadata(&digest, "image/jpeg", 10), None)
        .expect("sets the avatar");

    let error = store
        .agents()
        .set_avatar(
            org,
            agent.id,
            1,
            metadata(&sha(0xCC), "image/png", 10),
            None,
        )
        .expect_err("stale set conflicts");
    assert!(error.is_version_conflict(), "got {error:?}");
    let error = store
        .agents()
        .update(
            org,
            agent.id,
            1,
            AgentChange {
                avatar_border_color: Some(Some("amber".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect_err("stale border update conflicts");
    assert!(error.is_version_conflict(), "got {error:?}");
    let error = store
        .agents()
        .clear_avatar(org, agent.id, 1)
        .expect_err("stale clear conflicts");
    assert!(error.is_version_conflict(), "got {error:?}");

    let current = store.agents().get(org, agent.id).expect("agent");
    assert_eq!(current.version, 2);
    assert_eq!(current.avatar_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(current.avatar_border_color, None);
}

#[test]
fn invalid_avatar_values_are_rejected_without_touching_the_agent() {
    let scenario = Scenario::new("invalid");
    let store = scenario.store();
    let org = create_org(store, "invalid");
    let agent = create_agent(store, org, "invalid-agent");
    let digest = sha(0xDD);

    let error = store
        .agents()
        .set_avatar(org, agent.id, 1, metadata(&digest, "image/gif", 10), None)
        .expect_err("gif mime refused");
    assert_eq!(validation_field(&error), "avatar_mime");
    let error = store
        .agents()
        .set_avatar(org, agent.id, 1, metadata(&digest, "image/png", 0), None)
        .expect_err("zero size refused");
    assert_eq!(validation_field(&error), "avatar_size_bytes");
    let mut without_sha = metadata(&digest, "image/png", 10);
    without_sha.sha256 = String::new();
    let error = store
        .agents()
        .set_avatar(org, agent.id, 1, without_sha, None)
        .expect_err("empty sha refused");
    assert_eq!(validation_field(&error), "avatar_sha256");
    let error = store
        .agents()
        .set_avatar(
            org,
            agent.id,
            1,
            metadata(&digest, "image/png", 10),
            Some(Some("purple".to_owned())),
        )
        .expect_err("unknown border refused");
    assert_eq!(validation_field(&error), "avatar_border_color");
    let error = store
        .agents()
        .update(
            org,
            agent.id,
            1,
            AgentChange {
                avatar_border_color: Some(Some("purple".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect_err("unknown border refused on update");
    assert_eq!(validation_field(&error), "avatar_border_color");

    let current = store.agents().get(org, agent.id).expect("agent");
    assert_eq!(current.version, 1);
    assert_eq!(current.avatar_sha256, None);
    assert_eq!(current.avatar_border_color, None);
    assert!(avatar_events(store, org).is_empty());
}

#[test]
fn shared_hash_refcount_is_strictly_org_scoped() {
    let scenario = Scenario::new("refcount");
    let store = scenario.store();
    let org_one = create_org(store, "refcount-one");
    let org_two = create_org(store, "refcount-two");
    let first = create_agent(store, org_one, "refcount-first");
    let second = create_agent(store, org_one, "refcount-second");
    let third = create_agent(store, org_two, "refcount-third");
    let shared = sha(0xAA);
    let other = sha(0xBB);

    for (org, agent) in [
        (org_one, first.id),
        (org_one, second.id),
        (org_two, third.id),
    ] {
        store
            .agents()
            .set_avatar(org, agent, 1, metadata(&shared, "image/png", 10), None)
            .expect("sets the shared avatar");
    }
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_one, &shared)
            .expect("count"),
        2
    );
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_two, &shared)
            .expect("count"),
        1
    );
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_one, &other)
            .expect("count"),
        0
    );
    assert_eq!(
        store
            .agents()
            .list_avatar_hashes_for_org(org_one)
            .expect("hashes"),
        vec![shared.clone()]
    );
    assert_eq!(
        store
            .agents()
            .list_avatar_hashes_for_org(org_two)
            .expect("hashes"),
        vec![shared.clone()]
    );

    store
        .agents()
        .set_avatar(
            org_one,
            second.id,
            2,
            metadata(&other, "image/webp", 20),
            None,
        )
        .expect("replaces one avatar");
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_one, &shared)
            .expect("count"),
        1
    );
    assert_eq!(
        store
            .agents()
            .list_avatar_hashes_for_org(org_one)
            .expect("hashes"),
        vec![shared.clone(), other.clone()]
    );

    store
        .agents()
        .clear_avatar(org_one, first.id, 2)
        .expect("clears one avatar");
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_one, &shared)
            .expect("count"),
        0
    );
    assert_eq!(
        store
            .agents()
            .count_avatar_refs(org_two, &shared)
            .expect("count"),
        1
    );
    assert_eq!(
        store
            .agents()
            .list_avatar_hashes_for_org(org_one)
            .expect("hashes"),
        vec![other]
    );
}

#[test]
fn summaries_batch_avatar_fields_by_agent_id() {
    let scenario = Scenario::new("summaries");
    let store = scenario.store();
    let org = create_org(store, "summaries");
    let other_org = create_org(store, "summaries-other");
    let first = create_agent(store, org, "summaries-first");
    let second = create_agent(store, org, "summaries-second");
    let third = create_agent(store, org, "summaries-third");
    let digest = sha(0xAA);

    store
        .agents()
        .set_avatar(
            org,
            first.id,
            1,
            metadata(&digest, "image/png", 10),
            Some(Some("cyan".to_owned())),
        )
        .expect("sets the avatar");
    store
        .agents()
        .update(
            org,
            second.id,
            1,
            AgentChange {
                avatar_border_color: Some(Some("rose".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect("sets the border");

    let summaries = store
        .agents()
        .summaries(org, &[first.id, second.id, third.id, AgentId::generate()])
        .expect("summaries");
    assert_eq!(summaries.len(), 3);
    let first_summary = summaries.get(&first.id).expect("first summary");
    assert_eq!(first_summary.name, first.name);
    assert_eq!(first_summary.avatar_version.as_deref(), Some(&digest[..16]));
    assert_eq!(first_summary.avatar_border_color.as_deref(), Some("cyan"));
    let second_summary = summaries.get(&second.id).expect("second summary");
    assert_eq!(second_summary.avatar_version, None);
    assert_eq!(second_summary.avatar_border_color.as_deref(), Some("rose"));
    let third_summary = summaries.get(&third.id).expect("third summary");
    assert_eq!(third_summary.avatar_version, None);
    assert_eq!(third_summary.avatar_border_color, None);

    assert!(
        store
            .agents()
            .summaries(org, &[])
            .expect("empty")
            .is_empty()
    );
    assert!(
        store
            .agents()
            .summaries(other_org, &[first.id])
            .expect("other org")
            .is_empty()
    );
}

#[test]
fn avatar_events_are_recorded_in_the_org_feed() {
    let scenario = Scenario::new("events");
    let store = scenario.store();
    let org = create_org(store, "events");
    let agent = create_agent(store, org, "events-agent");
    let digest = sha(0xAA);

    store
        .agents()
        .set_avatar(org, agent.id, 1, metadata(&digest, "image/png", 10), None)
        .expect("sets the avatar");
    let events = avatar_events(store, org);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].conversation_id, None);
    let payload = event_payload(&events[0]);
    assert_eq!(payload["agent_id"], agent.id.to_string());
    assert_eq!(payload["avatar_version"], digest[..16].to_owned());
    assert_eq!(payload["avatar_border_color"], serde_json::Value::Null);

    store
        .agents()
        .update(
            org,
            agent.id,
            2,
            AgentChange {
                name: Some("Renamed".to_owned()),
                ..AgentChange::default()
            },
        )
        .expect("renames the agent");
    assert_eq!(avatar_events(store, org).len(), 1);

    store
        .agents()
        .update(
            org,
            agent.id,
            3,
            AgentChange {
                avatar_border_color: Some(Some("amber".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect("sets the border");
    let events = avatar_events(store, org);
    assert_eq!(events.len(), 2);
    let payload = event_payload(&events[1]);
    assert_eq!(payload["avatar_version"], digest[..16].to_owned());
    assert_eq!(payload["avatar_border_color"], "amber");

    store
        .agents()
        .update(
            org,
            agent.id,
            4,
            AgentChange {
                avatar_border_color: Some(Some("amber".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect("sets the same border again");
    assert_eq!(avatar_events(store, org).len(), 2);

    store
        .agents()
        .set_avatar(
            org,
            agent.id,
            5,
            metadata(&digest, "image/png", 10),
            Some(Some("rose".to_owned())),
        )
        .expect("recolors through set");
    let events = avatar_events(store, org);
    assert_eq!(events.len(), 3);
    assert_eq!(event_payload(&events[2])["avatar_border_color"], "rose");

    store
        .agents()
        .set_avatar(org, agent.id, 6, metadata(&digest, "image/png", 10), None)
        .expect("sets the same avatar again");
    assert_eq!(avatar_events(store, org).len(), 3);

    store
        .agents()
        .clear_avatar(org, agent.id, 7)
        .expect("clears");
    let events = avatar_events(store, org);
    assert_eq!(events.len(), 4);
    let payload = event_payload(&events[3]);
    assert_eq!(payload["avatar_version"], serde_json::Value::Null);
    assert_eq!(payload["avatar_border_color"], "rose");

    store
        .agents()
        .clear_avatar(org, agent.id, 8)
        .expect("clearing again is idempotent");
    assert_eq!(avatar_events(store, org).len(), 4);
}

#[test]
fn border_color_clear_through_update_emits_null_border() {
    let scenario = Scenario::new("border-clear");
    let store = scenario.store();
    let org = create_org(store, "border-clear");
    let agent = create_agent(store, org, "border-clear-agent");

    store
        .agents()
        .update(
            org,
            agent.id,
            1,
            AgentChange {
                avatar_border_color: Some(Some("indigo".to_owned())),
                ..AgentChange::default()
            },
        )
        .expect("sets the border");
    let cleared = store
        .agents()
        .update(
            org,
            agent.id,
            2,
            AgentChange {
                avatar_border_color: Some(None),
                ..AgentChange::default()
            },
        )
        .expect("clears the border");
    assert_eq!(cleared.avatar_border_color, None);
    let events = avatar_events(store, org);
    assert_eq!(events.len(), 2);
    assert_eq!(
        event_payload(&events[1])["avatar_border_color"],
        serde_json::Value::Null
    );
}

#[test]
fn backup_snapshot_round_trips_avatar_columns() {
    let origin = Scenario::new("backup-origin");
    let org = create_org(origin.store(), "backup-origin");
    let agent = create_agent(origin.store(), org, "backup-agent");
    let digest = sha(0xAA);
    origin
        .store()
        .agents()
        .set_avatar(
            org,
            agent.id,
            1,
            metadata(&digest, "image/webp", 4321),
            Some(Some("emerald".to_owned())),
        )
        .expect("sets the avatar");

    let snapshot = origin.store().org_snapshot(org, true).expect("snapshot");
    let row = &snapshot.tables["agents"][0];
    assert_eq!(row["avatar_sha256"], digest.clone());
    assert_eq!(row["avatar_mime"], "image/webp");
    assert_eq!(row["avatar_size_bytes"], 4321);
    assert_eq!(row["avatar_version"], digest[..16].to_owned());
    assert_eq!(row["avatar_border_color"], "emerald");

    let target = Scenario::new("backup-target");
    let report = target
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports");
    assert!(report.created_org);
    assert_eq!(report.org, org);
    let imported = target.store().agents().get(org, agent.id).expect("agent");
    assert_eq!(imported.avatar_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(imported.avatar_mime.as_deref(), Some("image/webp"));
    assert_eq!(imported.avatar_size_bytes, Some(4321));
    assert_eq!(imported.avatar_version.as_deref(), Some(&digest[..16]));
    assert_eq!(imported.avatar_border_color.as_deref(), Some("emerald"));
}
