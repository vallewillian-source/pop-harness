use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::backup::ImportTarget;
use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    AdminIntegration, Agent, ConversationVisibility, Department, FilterConversations,
    IntegrationAgentChange, IntegrationChange, IntegrationOwner, NewAgent, NewConversation,
    NewDepartment, NewOrg, Org, Page, Store, StoreError, TransitionOutcome, harness_target_version,
};
use poph_types::{AgentId, DomainError, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-integration-owner-{label}-{}-{n}",
            std::process::id()
        ));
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

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn count(&self, sql: &str) -> i64 {
        self.connection()
            .query_row(sql, [], |row| row.get(0))
            .expect("counts the rows")
    }

    fn org(&self, slug: &str) -> Org {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store()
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

    fn department(&self, org: &Org, name: &str) -> Department {
        self.store()
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
    }

    fn member_result(
        &self,
        org: OrgId,
        actor: &str,
        configuration: Value,
    ) -> TransitionOutcome<AdminIntegration> {
        self.store().create_org_integration(
            org,
            IntegrationOwner::Member(actor.to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            configuration,
            None,
        )
    }

    fn member(&self, org: OrgId, actor: &str, configuration: Value) -> AdminIntegration {
        self.member_result(org, actor, configuration)
            .expect("creates the member-owned channel")
    }

    fn agent_owned(&self, org: OrgId, agent: AgentId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the agent-owned channel")
    }

    fn none_owned(&self, org: OrgId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the unowned channel")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn id_of(item: &AdminIntegration) -> IntegrationId {
    item.id.parse().expect("integration id")
}

fn ids_of(items: &[AdminIntegration]) -> BTreeSet<IntegrationId> {
    items.iter().map(id_of).collect()
}

fn assert_validation<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, expected: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            assert_eq!(field, expected);
            assert!(!reason.trim().is_empty(), "empty reason");
        }
        other => panic!("expected validation on {expected}, got {other:?}"),
    }
}

fn assert_actor_conflict<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, actor: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Conflict { entity, id, reason })) => {
            assert_eq!(entity, "actor");
            assert_eq!(id, actor);
            assert!(!reason.trim().is_empty(), "empty reason");
        }
        other => panic!("expected conflict for {actor}, got {other:?}"),
    }
}

#[test]
fn migration_40_to_41_adds_owner_column_and_partial_index_and_preserves_rows() {
    let last = HARNESS_MIGRATIONS.last().expect("last migration");
    assert_eq!(last.name, "0049_push_subscription_person");
    assert_eq!(last.version, 49);
    assert_eq!(harness_target_version(), 49);

    let folder = std::env::temp_dir().join(format!(
        "poph-integration-owner-upgrade-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("upgrade folder");
    let fresh_path = folder.join("fresh.db");
    let fresh = Connection::open(&fresh_path).expect("opens fresh database");
    let fresh_report =
        migrate(&fresh, "harness.db", &fresh_path, HARNESS_MIGRATIONS, 1).expect("fresh migrate");
    assert_eq!(fresh_report.version_before, 0);
    assert_eq!(fresh_report.version_after, harness_target_version());
    assert_eq!(
        fresh_report.applied.last().map(|item| item.version),
        Some(harness_target_version())
    );
    assert_eq!(
        fresh_report.applied.last().map(|item| item.name.as_str()),
        Some("0049_push_subscription_person")
    );
    let fresh_index: String = fresh
        .query_row(
            "SELECT sql FROM sqlite_master
              WHERE type = 'index' AND name = 'ix_integrations_owner'",
            [],
            |row| row.get(0),
        )
        .expect("fresh partial index");
    assert!(fresh_index.contains("integrations (org_id, owner_actor_id)"));
    assert!(fresh_index.contains("WHERE owner_actor_id IS NOT NULL"));
    drop(fresh);

    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("opens old database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("pragma");
    let up_to_40: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 40)
        .collect();
    assert_eq!(up_to_40.last().expect("previous last").version, 40);
    migrate(&conn, "harness.db", &path, &up_to_40, 1).expect("migrates up to 40");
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
        "INSERT INTO integrations
            (id, org_id, agent_id, kind, status, connection_state, version, config_json,
             created_at, updated_at)
         VALUES ('int-old', 'org-old', 'agent-old', 'whatsapp', 'active', 'connected', 3,
                 '{\"evolution_instance_name\":\"old-line\"}', 10, 20)",
        [],
    )
    .expect("old integration");

    let up_to_41: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 41)
        .collect();
    assert_eq!(up_to_41.last().expect("previous last").version, 41);
    let report = migrate(&conn, "harness.db", &path, &up_to_41, 2).expect("migrates");
    assert_eq!(report.version_before, 40);
    assert_eq!(report.version_after, 41);
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].version, 41);
    assert_eq!(report.applied[0].name, "0041_integration_owner");

    let columns: Vec<(String, String, i64, Option<String>)> = conn
        .prepare("PRAGMA table_info(integrations)")
        .expect("table info")
        .query_map([], |row| {
            Ok((row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
        })
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    let owner_column: Vec<_> = columns
        .iter()
        .filter(|(name, _, _, _)| name == "owner_actor_id")
        .collect();
    assert_eq!(owner_column.len(), 1);
    assert_eq!(owner_column[0].1, "TEXT");
    assert_eq!(owner_column[0].2, 0);
    assert_eq!(owner_column[0].3, None);

    let row: (
        String,
        String,
        String,
        String,
        String,
        String,
        String,
        i64,
        i64,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT id, org_id, agent_id, kind, status, connection_state, config_json, version,
                    created_at, owner_actor_id
               FROM integrations WHERE id = 'int-old'",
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
                    row.get(9)?,
                ))
            },
        )
        .expect("old row");
    assert_eq!(row.0, "int-old");
    assert_eq!(row.1, "org-old");
    assert_eq!(row.2, "agent-old");
    assert_eq!(row.3, "whatsapp");
    assert_eq!(row.4, "active");
    assert_eq!(row.5, "connected");
    assert_eq!(row.6, "{\"evolution_instance_name\":\"old-line\"}");
    assert_eq!(row.7, 3);
    assert_eq!(row.8, 10);
    assert_eq!(row.9, None);

    let index_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master
              WHERE type = 'index' AND name = 'ix_integrations_owner'
                AND tbl_name = 'integrations'",
            [],
            |row| row.get(0),
        )
        .expect("partial index");
    assert!(index_sql.contains("integrations (org_id, owner_actor_id)"));
    assert!(index_sql.contains("WHERE owner_actor_id IS NOT NULL"));
    let indexed: Vec<String> = conn
        .prepare("PRAGMA index_info(ix_integrations_owner)")
        .expect("index info")
        .query_map([], |row| row.get(2))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    assert_eq!(indexed, vec!["org_id", "owner_actor_id"]);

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
fn member_owned_channel_resolves_the_anchor_and_stores_the_owner() {
    let scenario = Scenario::new("member");
    let org = scenario.org("member");
    let channel = scenario.member(
        org.id,
        "user:alice",
        json!({ "evolution_instance_name": "poph-alice" }),
    );
    let anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads anchor")
        .expect("anchor exists");

    assert_eq!(channel.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(channel.owner_kind(), "member");
    assert!(!channel.has_assistant);
    assert_eq!(channel.agent_id, anchor);
    let anchors: i64 = scenario
        .connection()
        .query_row(
            "SELECT count(*) FROM agents WHERE org_id = ?1 AND slug = 'no-assistant'",
            [org.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts the anchor");
    assert_eq!(anchors, 1);

    let read = scenario
        .store()
        .channel_integration(org.id, id_of(&channel))
        .expect("reads channel")
        .expect("channel exists");
    assert_eq!(read.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(read.owner_kind(), "member");
    assert!(!read.has_assistant);
    assert_eq!(read.agent_id, anchor);
    assert_eq!(read.department_id, None);

    let stored: Option<String> = scenario
        .connection()
        .query_row(
            "SELECT owner_actor_id FROM integrations WHERE id = ?1",
            [id_of(&channel).to_string()],
            |row| row.get(0),
        )
        .expect("stored owner");
    assert_eq!(stored.as_deref(), Some("user:alice"));
}

#[test]
fn agent_owned_and_none_owned_channels_keep_the_previous_behavior() {
    let scenario = Scenario::new("kinds");
    let org = scenario.org("kinds");
    let agent = scenario.agent(&org, "seller");
    let assisted = scenario.agent_owned(org.id, agent.id, json!({ "instance": "poph-a" }));
    let assistant_less = scenario.none_owned(org.id, json!({ "instance": "poph-b" }));

    assert_eq!(assisted.owner_actor_id, None);
    assert_eq!(assisted.owner_kind(), "agent");
    assert!(assisted.has_assistant);
    assert_eq!(assisted.agent_id, agent.id);
    let read = scenario
        .store()
        .channel_integration(org.id, id_of(&assisted))
        .expect("reads channel")
        .expect("channel exists");
    assert_eq!(read.owner_actor_id, None);
    assert_eq!(read.owner_kind(), "agent");
    assert!(read.has_assistant);

    assert_eq!(assistant_less.owner_actor_id, None);
    assert_eq!(assistant_less.owner_kind(), "none");
    assert!(!assistant_less.has_assistant);
    assert_eq!(
        Some(assistant_less.agent_id),
        scenario
            .store()
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads anchor")
    );
    let read = scenario
        .store()
        .channel_integration(org.id, id_of(&assistant_less))
        .expect("reads channel")
        .expect("channel exists");
    assert_eq!(read.owner_actor_id, None);
    assert_eq!(read.owner_kind(), "none");
    assert!(!read.has_assistant);

    let stored: i64 = scenario
        .connection()
        .query_row(
            "SELECT count(*) FROM integrations WHERE org_id = ?1 AND owner_actor_id IS NOT NULL",
            [org.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts");
    assert_eq!(stored, 0);
}

#[test]
fn member_validation_rejects_bad_actor_and_department_without_partial_rows() {
    let scenario = Scenario::new("validation");
    let org = scenario.org("validation");
    let department = scenario.department(&org, "Support");

    assert_validation(
        scenario.member_result(org.id, "", json!({})),
        "owner_actor_id",
    );
    assert_validation(
        scenario.member_result(org.id, "   ", json!({})),
        "owner_actor_id",
    );
    assert_validation(
        scenario.member_result(org.id, &"u".repeat(201), json!({})),
        "owner_actor_id",
    );
    assert_validation(
        scenario.member_result(
            org.id,
            "user:alice",
            json!({ "department_id": department.id.to_string() }),
        ),
        "department_id",
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations"),
        0,
        "a refused creation writes no integration"
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM agents"),
        0,
        "a refused creation writes no anchor"
    );

    assert_validation(
        scenario.member_result(org.id, "user:alice", json!({ "department_id": null })),
        "department_id",
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM integrations"),
        0,
        "a department key with a null value is refused without writing"
    );
    assert_eq!(
        scenario.count("SELECT count(*) FROM agents"),
        0,
        "a refused department key creates no anchor"
    );

    let longest = "u".repeat(200);
    let accepted = scenario.member(org.id, &longest, json!({}));
    assert_eq!(accepted.owner_actor_id.as_deref(), Some(longest.as_str()));
    assert_eq!(accepted.owner_kind(), "member");

    let trimmed = scenario.member(org.id, "  user:spacey  ", json!({}));
    assert_eq!(trimmed.owner_actor_id.as_deref(), Some("user:spacey"));
}

#[test]
fn offboarded_actor_cannot_own_a_channel() {
    let scenario = Scenario::new("offboarded");
    let org_a = scenario.org("offboarded-a");
    let org_b = scenario.org("offboarded-b");
    scenario
        .store()
        .actor_offboarding()
        .apply(org_a.id, "evt-offboard", "user:bob", 1_000)
        .expect("offboards bob");

    assert_actor_conflict(
        scenario.member_result(org_a.id, "user:bob", json!({})),
        "user:bob",
    );
    let integrations: i64 = scenario
        .connection()
        .query_row(
            "SELECT count(*) FROM integrations WHERE org_id = ?1",
            [org_a.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts integrations");
    assert_eq!(integrations, 0);
    let agents: i64 = scenario
        .connection()
        .query_row(
            "SELECT count(*) FROM agents WHERE org_id = ?1",
            [org_a.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts agents");
    assert_eq!(agents, 0);

    let other_org = scenario.member(org_b.id, "user:bob", json!({}));
    assert_eq!(other_org.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(other_org.owner_kind(), "member");
}

#[test]
fn list_org_integrations_filters_by_owner_with_paging_and_org_isolation() {
    let scenario = Scenario::new("filter");
    let org_a = scenario.org("filter-a");
    let org_b = scenario.org("filter-b");
    let agent = scenario.agent(&org_a, "seller");
    let alice_1 = scenario.member(org_a.id, "user:alice", json!({ "instance": "a1" }));
    let alice_2 = scenario.member(org_a.id, "user:alice", json!({ "instance": "a2" }));
    let alice_3 = scenario.member(org_a.id, "user:alice", json!({ "instance": "a3" }));
    let bob = scenario.member(org_a.id, "user:bob", json!({ "instance": "b1" }));
    let assisted = scenario.agent_owned(org_a.id, agent.id, json!({ "instance": "g1" }));
    let assistant_less = scenario.none_owned(org_a.id, json!({ "instance": "n1" }));
    let foreign = scenario.member(org_b.id, "user:alice", json!({ "instance": "f1" }));

    let alice_ids: BTreeSet<IntegrationId> = [id_of(&alice_1), id_of(&alice_2), id_of(&alice_3)]
        .into_iter()
        .collect();
    let alice_list = scenario
        .store()
        .list_org_integrations(org_a.id, Page::with_limit(50), Some("user:alice"))
        .expect("lists alice channels");
    assert_eq!(ids_of(&alice_list), alice_ids);
    assert!(alice_list.iter().all(|item| item.owner_kind() == "member"));
    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_org_integrations(org_a.id, Page::with_limit(50), Some("user:bob"))
                .expect("lists bob channels")
        ),
        BTreeSet::from([id_of(&bob)])
    );
    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_org_integrations(org_a.id, Page::with_limit(50), Some("user:nobody"))
                .expect("lists unknown owner")
        ),
        BTreeSet::new()
    );
    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_org_integrations(org_a.id, Page::with_limit(50), None)
                .expect("lists every channel")
        ),
        BTreeSet::from([
            id_of(&alice_1),
            id_of(&alice_2),
            id_of(&alice_3),
            id_of(&bob),
            id_of(&assisted),
            id_of(&assistant_less),
        ])
    );
    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_org_integrations(org_b.id, Page::with_limit(50), Some("user:alice"))
                .expect("lists org B channels")
        ),
        BTreeSet::from([id_of(&foreign)])
    );
    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_org_integrations(org_b.id, Page::with_limit(50), None)
                .expect("lists every org B channel")
        ),
        BTreeSet::from([id_of(&foreign)])
    );

    let mut sorted: Vec<IntegrationId> = alice_ids.iter().copied().collect();
    sorted.sort();
    let first_page = scenario
        .store()
        .list_org_integrations(
            org_a.id,
            Page {
                after: None,
                limit: 2,
            },
            Some("user:alice"),
        )
        .expect("first page");
    assert_eq!(
        first_page.iter().map(id_of).collect::<Vec<_>>(),
        sorted[..2].to_vec()
    );
    let second_page = scenario
        .store()
        .list_org_integrations(
            org_a.id,
            Page {
                after: first_page.last().map(|item| id_of(item).as_uuid()),
                limit: 2,
            },
            Some("user:alice"),
        )
        .expect("second page");
    assert_eq!(
        second_page.iter().map(id_of).collect::<Vec<_>>(),
        sorted[2..].to_vec()
    );

    assert_eq!(
        ids_of(
            &scenario
                .store()
                .list_integrations(org_a.id, agent.id, Page::with_limit(50))
                .expect("per-agent listing")
        ),
        BTreeSet::from([id_of(&assisted)])
    );
}

#[test]
fn changing_the_agent_of_a_member_channel_releases_the_owner() {
    let scenario = Scenario::new("invariant");
    let org = scenario.org("invariant");
    let agent = scenario.agent(&org, "seller");
    let department = scenario.department(&org, "Support");
    let channel = scenario.member(org.id, "user:alice", json!({}));
    let changed = scenario
        .store()
        .change_integration_agent(
            org.id,
            id_of(&channel),
            IntegrationAgentChange {
                target: Some(agent.id),
                owner_target: None,
                department: None,
                expected_version: channel.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes the assistant");
    assert_eq!(changed.agent_id, agent.id);
    assert_eq!(changed.owner_actor_id, None);
    assert_eq!(changed.owner_kind(), "agent");
    assert!(changed.has_assistant);
    let stored: Option<String> = scenario
        .connection()
        .query_row(
            "SELECT owner_actor_id FROM integrations WHERE id = ?1",
            [id_of(&channel).to_string()],
            |row| row.get(0),
        )
        .expect("stored owner");
    assert_eq!(stored, None);

    let second = scenario.member(org.id, "user:bob", json!({}));
    assert_validation(
        scenario.store().change_integration_agent(
            org.id,
            id_of(&second),
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:carol".to_owned())),
                department: Some(department.id),
                expected_version: second.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        ),
        "department_id",
    );
    let unchanged = scenario
        .store()
        .get_org_integration(org.id, id_of(&second))
        .expect("reads channel");
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(unchanged.version, second.version);

    assert_validation(
        scenario.store().update_org_integration(
            org.id,
            id_of(&second),
            IntegrationChange {
                version: second.version,
                configuration: Some(&json!({ "department_id": department.id.to_string() })),
                ..IntegrationChange::default()
            },
        ),
        "department_id",
    );
    let unchanged = scenario
        .store()
        .get_org_integration(org.id, id_of(&second))
        .expect("reads channel");
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(unchanged.configuration, json!({}));
    assert_eq!(unchanged.version, second.version);

    assert_validation(
        scenario.store().update_org_integration(
            org.id,
            id_of(&second),
            IntegrationChange {
                version: second.version,
                configuration: Some(&json!({ "department_id": null })),
                ..IntegrationChange::default()
            },
        ),
        "department_id",
    );
    let unchanged = scenario
        .store()
        .get_org_integration(org.id, id_of(&second))
        .expect("reads channel");
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(unchanged.configuration, json!({}));
    assert_eq!(unchanged.version, second.version);
}

#[test]
fn legacy_backup_import_of_a_member_line_derives_the_personal_owner() {
    let origin = Scenario::new("legacy-origin");
    let org = origin.org("legacy-owner");
    let channel = origin.member(org.id, "user:alice", json!({}));
    let conversation = origin
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: channel.agent_id,
                integration_id: Some(id_of(&channel)),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000123".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation on the owned line");
    let mut snapshot = origin
        .store()
        .org_snapshot(org.id, true)
        .expect("snapshots the org");
    for row in snapshot
        .tables
        .get_mut("conversations")
        .expect("conversations table")
    {
        row.as_object_mut()
            .expect("conversation row")
            .remove("personal_owner_id");
    }

    let target = Scenario::new("legacy-target");
    target
        .store()
        .import_snapshot(snapshot, ImportTarget::Origin)
        .expect("imports the old backup");
    let imported = target
        .store()
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the imported conversation");
    assert_eq!(
        imported.personal_owner_id.as_deref(),
        Some("user:alice"),
        "an old backup without the column derives the personal owner from the line owner"
    );

    let listed = |actor: &str, operator: bool| {
        let filter = FilterConversations {
            visibility: operator.then(|| ConversationVisibility {
                actor_id: actor.to_owned(),
                departments: Vec::new(),
            }),
            viewer: Some(actor.to_owned()),
            person: (actor != "token:org").then(|| actor.to_owned()),
            ..FilterConversations::default()
        };
        target
            .store()
            .conversations()
            .list_filter(org.id, &filter, Page::with_limit(50))
            .expect("lists the conversations")
            .into_iter()
            .map(|conversation| conversation.id)
            .collect::<Vec<_>>()
    };
    assert!(
        listed("user:manager", false).is_empty(),
        "a manager does not see the imported personal conversation"
    );
    assert!(
        listed("token:org", false).is_empty(),
        "an org token does not see the imported personal conversation"
    );
    assert_eq!(
        listed("user:alice", true),
        vec![conversation.id],
        "the derived owner sees the imported personal conversation"
    );
    assert!(
        listed("user:carol", true).is_empty(),
        "another operator does not see the imported personal conversation"
    );
}

#[test]
fn member_channel_refuses_department_key_in_the_raw_agent_change_overlay() {
    let scenario = Scenario::new("raw-department");
    let org = scenario.org("raw-department");
    let channel = scenario.member(
        org.id,
        "user:alice",
        json!({ "evolution_instance_name": "line" }),
    );
    let before = scenario
        .store()
        .get_org_integration(org.id, id_of(&channel))
        .expect("reads channel");
    let count_org = |table: &str| -> i64 {
        scenario
            .connection()
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE org_id = ?1"),
                [org.id.to_string()],
                |row| row.get(0),
            )
            .expect("counts the rows")
    };
    assert_eq!(count_org("departments"), 0);
    let before_agents = count_org("agents");
    let before_audit = count_org("audit_log");
    let before_events = count_org("org_events");

    for overlay in [
        json!({ "department_id": null }),
        json!({ "department_id": "019a0000-0000-7000-8000-000000000001" }),
    ] {
        assert_validation(
            scenario.store().change_integration_agent(
                org.id,
                id_of(&channel),
                IntegrationAgentChange {
                    target: None,
                    owner_target: Some(IntegrationOwner::Member("user:alice".to_owned())),
                    department: None,
                    expected_version: before.version,
                    require_disconnected: false,
                    status: None,
                    configuration: Some(&overlay),
                    secrets: None,
                    actor_kind: "admin_token",
                    actor_id: "token-1",
                },
            ),
            "department_id",
        );
        let after = scenario
            .store()
            .get_org_integration(org.id, id_of(&channel))
            .expect("reads channel");
        assert_eq!(after.version, before.version);
        assert_eq!(after.id, before.id);
        assert_eq!(after.agent_id, before.agent_id);
        assert_eq!(after.kind, before.kind);
        assert_eq!(after.status, before.status);
        assert_eq!(after.connection_state, before.connection_state);
        assert_eq!(after.has_assistant, before.has_assistant);
        assert_eq!(after.has_secret, before.has_secret);
        assert_eq!(after.owner_actor_id, before.owner_actor_id);
        assert_eq!(after.configuration, before.configuration);
        assert_eq!(count_org("agents"), before_agents);
        assert_eq!(count_org("audit_log"), before_audit);
        assert_eq!(count_org("org_events"), before_events);
    }
}

#[test]
fn owner_change_keeps_personal_conversations_with_the_previous_owner() {
    let scenario = Scenario::new("personal-owner-change");
    let org = scenario.org("personal-owner-change");
    let channel = scenario.member(org.id, "user:alice", json!({}));
    let integration = id_of(&channel);
    let anchor = channel.agent_id;
    let company = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990001".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the company conversation");
    let personal = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990002".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the personal conversation");
    let personal_unassigned = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: anchor,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990003".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the unassigned personal conversation");
    let connection = scenario.connection();
    connection
        .execute(
            "UPDATE conversations
                SET personal_owner_id = 'user:alice', status = 'transferred',
                    assignee_id = 'user:alice', assigned_at = 1700000000
              WHERE id = ?1",
            [personal.id.to_string()],
        )
        .expect("sets the personal conversation");
    connection
        .execute(
            "UPDATE conversations
                SET personal_owner_id = 'user:alice'
              WHERE id = ?1",
            [personal_unassigned.id.to_string()],
        )
        .expect("sets the unassigned personal conversation");
    drop(connection);

    let personal_before = scenario
        .store()
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    let unassigned_before = scenario
        .store()
        .conversations()
        .get(org.id, personal_unassigned.id)
        .expect("reads the unassigned personal conversation");
    let company_before = scenario
        .store()
        .conversations()
        .get(org.id, company.id)
        .expect("reads the company conversation");
    assert_eq!(
        personal_before.personal_owner_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        unassigned_before.personal_owner_id.as_deref(),
        Some("user:alice")
    );

    let changed = scenario
        .store()
        .change_integration_agent(
            org.id,
            integration,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bob".to_owned())),
                department: None,
                expected_version: channel.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes the line owner");
    assert_eq!(changed.owner_actor_id.as_deref(), Some("user:bob"));

    let company_after = scenario
        .store()
        .conversations()
        .get(org.id, company.id)
        .expect("reads the company conversation");
    assert_eq!(company_after.version, company_before.version + 1);
    let company_assignment = scenario
        .store()
        .conversations()
        .assignments(org.id, std::slice::from_ref(&company.id))
        .expect("reads the company assignment")
        .remove(&company.id)
        .expect("company assignment");
    assert_eq!(company_assignment.assignee_id.as_deref(), Some("user:bob"));

    assert_eq!(
        scenario
            .store()
            .conversations()
            .get(org.id, personal.id)
            .expect("reads the personal conversation"),
        personal_before
    );
    assert_eq!(
        scenario
            .store()
            .conversations()
            .get(org.id, personal_unassigned.id)
            .expect("reads the unassigned personal conversation"),
        unassigned_before
    );

    scenario
        .store()
        .change_integration_agent(
            org.id,
            integration,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::None),
                department: None,
                expected_version: changed.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("releases the line owner");
    assert_eq!(
        scenario
            .store()
            .conversations()
            .get(org.id, personal.id)
            .expect("reads the personal conversation"),
        personal_before
    );
    assert_eq!(
        scenario
            .store()
            .conversations()
            .get(org.id, personal_unassigned.id)
            .expect("reads the unassigned personal conversation"),
        unassigned_before
    );
}
