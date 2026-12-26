use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::backup::{ImportTarget, OrgSnapshot};
use poph_store::{
    AdminIntegration, IntegrationOwner, NewAgent, NewOrg, Store, StoreError, TransitionOutcome,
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
            "poph-backup-owner-{label}-{}-{n}",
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
        Connection::open(self.folder.join("harness.db")).expect("opens to check")
    }

    fn count(&self, sql: &str, parameters: &[String]) -> i64 {
        self.connection()
            .query_row(sql, rusqlite::params_from_iter(parameters.iter()), |row| {
                row.get(0)
            })
            .expect("counts the rows")
    }

    fn org(&self, slug: &str) -> OrgId {
        self.store()
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
            .id
    }

    fn agent(&self, org: OrgId, slug: &str) -> AgentId {
        self.store()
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
            .id
    }

    fn member(&self, org: OrgId, actor: &str, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Member(actor.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the member channel")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Source {
    org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    snapshot: OrgSnapshot,
}

fn member_source(scenario: &Scenario, slug: &str, owner: &str) -> Source {
    let org = scenario.org(slug);
    let agent = scenario.agent(org, "seller");
    let channel = scenario.member(org, owner, json!({ "evolution_instance_name": "line" }));
    let snapshot = scenario.store().org_snapshot(org, false).expect("snapshot");
    Source {
        org,
        agent,
        integration: channel.id.parse().expect("integration id"),
        snapshot,
    }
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

fn integration_row(snapshot: &mut OrgSnapshot) -> &mut serde_json::Map<String, Value> {
    snapshot
        .tables
        .get_mut("integrations")
        .expect("integrations table")
        .first_mut()
        .expect("integration row")
        .as_object_mut()
        .expect("integration object")
}

fn empty_database(scenario: &Scenario) -> bool {
    scenario.count("SELECT count(*) FROM orgs", &[]) == 0
        && scenario.count("SELECT count(*) FROM agents", &[]) == 0
        && scenario.count("SELECT count(*) FROM integrations", &[]) == 0
}

#[test]
fn member_owned_snapshot_round_trip_keeps_the_owner_and_anchor() {
    let origin = Scenario::new("round-trip-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let anchor = origin
        .store()
        .agents()
        .no_assistant_anchor(source.org)
        .expect("reads anchor")
        .expect("anchor exists");

    let target = Scenario::new("round-trip-target");
    let report = target
        .store()
        .import_snapshot(source.snapshot, ImportTarget::Origin)
        .expect("imports the snapshot");
    assert!(report.created_org);
    let imported = target
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads imported channel");
    assert_eq!(imported.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(imported.owner_kind(), "member");
    assert!(!imported.has_assistant);
    assert_eq!(imported.agent_id, anchor);
    assert_eq!(
        target
            .store()
            .agents()
            .no_assistant_anchor(source.org)
            .expect("reads anchor"),
        Some(anchor)
    );
    let read = target
        .store()
        .channel_integration(source.org, source.integration)
        .expect("reads channel")
        .expect("channel exists");
    assert_eq!(read.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(read.owner_kind(), "member");
    assert!(!read.has_assistant);
}

#[test]
fn import_rejects_an_ordinary_assistant_with_a_member_owner_and_rolls_back() {
    let origin = Scenario::new("ordinary-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let mut snapshot = source.snapshot;
    let row = integration_row(&mut snapshot);
    row.insert(
        "agent_id".to_owned(),
        Value::String(source.agent.to_string()),
    );
    assert_eq!(
        row.get("owner_actor_id"),
        Some(&Value::String("user:alice".to_owned()))
    );

    let target = Scenario::new("ordinary-target");
    assert_validation(
        target
            .store()
            .import_snapshot(snapshot.clone(), ImportTarget::Origin),
        "agent_id",
    );
    assert!(
        empty_database(&target),
        "the rollback leaves no partial rows"
    );
    assert!(target.store().orgs().get(source.org).is_err());

    let protected = Scenario::new("ordinary-protected");
    assert_validation(
        protected
            .store()
            .import_protected_snapshot(snapshot, ImportTarget::Origin, true),
        "agent_id",
    );
    assert!(
        empty_database(&protected),
        "the protected import rolls back too"
    );
}

#[test]
fn older_snapshot_overwriting_a_member_channel_with_an_ordinary_agent_is_rejected() {
    let origin = Scenario::new("older-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let target = Scenario::new("older-target");
    target
        .store()
        .import_snapshot(source.snapshot.clone(), ImportTarget::Origin)
        .expect("first import");
    let before = target
        .store()
        .org_snapshot(source.org, false)
        .expect("snapshot before")
        .tables;

    let mut old_snapshot = source.snapshot.clone();
    let row = integration_row(&mut old_snapshot);
    assert!(row.remove("owner_actor_id").is_some());
    row.insert(
        "agent_id".to_owned(),
        Value::String(source.agent.to_string()),
    );
    assert_validation(
        target
            .store()
            .import_snapshot(old_snapshot.clone(), ImportTarget::Origin),
        "agent_id",
    );
    let after = target
        .store()
        .org_snapshot(source.org, false)
        .expect("snapshot after")
        .tables;
    assert_eq!(after, before, "the refused overwrite changes nothing");
    let kept = target
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads kept channel");
    assert_eq!(kept.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(kept.owner_kind(), "member");

    let clean = Scenario::new("older-clean");
    clean
        .store()
        .import_snapshot(old_snapshot, ImportTarget::Origin)
        .expect("imports an old snapshot into a clean org");
    let imported = clean
        .store()
        .get_org_integration(source.org, source.integration)
        .expect("reads imported channel");
    assert_eq!(imported.owner_actor_id, None);
    assert_eq!(imported.owner_kind(), "agent");
    assert_eq!(imported.agent_id, source.agent);
}

#[test]
fn import_rejects_an_offboarded_owner_and_rolls_back() {
    let origin = Scenario::new("offboarded-origin");
    let source = member_source(&origin, "origin", "user:bob");
    let target = Scenario::new("offboarded-target");
    let target_org = target.org("target");
    target
        .store()
        .actor_offboarding()
        .apply(target_org, "evt-offboard", "user:bob", 1_000)
        .expect("offboards bob");

    assert_actor_conflict(
        target
            .store()
            .import_snapshot(source.snapshot, ImportTarget::Existing(target_org)),
        "user:bob",
    );
    assert_eq!(
        target.count(
            "SELECT count(*) FROM agents WHERE org_id = ?1",
            &[target_org.to_string()]
        ),
        0,
        "the refused import leaves no agent"
    );
    assert_eq!(
        target.count(
            "SELECT count(*) FROM integrations WHERE org_id = ?1",
            &[target_org.to_string()]
        ),
        0,
        "the refused import leaves no integration"
    );
    assert!(target.store().orgs().get(target_org).is_ok());
}

#[test]
fn import_rejects_department_key_on_a_member_channel_including_null() {
    let origin = Scenario::new("department-origin");
    let source = member_source(&origin, "origin", "user:alice");
    for configuration in [
        "{\"department_id\":\"department-1\"}",
        "{\"department_id\":null}",
        "not-json",
    ] {
        let mut snapshot = source.snapshot.clone();
        let row = integration_row(&mut snapshot);
        row.insert(
            "config_json".to_owned(),
            Value::String(configuration.to_owned()),
        );
        let target = Scenario::new("department-target");
        let expected = if configuration == "not-json" {
            "config_json"
        } else {
            "department_id"
        };
        assert_validation(
            target
                .store()
                .import_snapshot(snapshot, ImportTarget::Origin),
            expected,
        );
        assert!(
            empty_database(&target),
            "the refused member configuration leaves no partial rows"
        );
    }
}

#[test]
fn import_rejects_invalid_stored_owner_actor() {
    let origin = Scenario::new("actor-origin");
    let source = member_source(&origin, "origin", "user:alice");
    let too_long = "u".repeat(201);
    for actor in ["", "   ", " user:alice ", too_long.as_str()] {
        let mut snapshot = source.snapshot.clone();
        let row = integration_row(&mut snapshot);
        row.insert("owner_actor_id".to_owned(), Value::String(actor.to_owned()));
        let target = Scenario::new("actor-target");
        assert_validation(
            target
                .store()
                .import_snapshot(snapshot, ImportTarget::Origin),
            "owner_actor_id",
        );
        assert!(
            empty_database(&target),
            "the refused owner actor leaves no partial rows"
        );
    }
}

#[test]
fn snapshot_carries_message_replies_only_with_conversations() {
    let origin = Scenario::new("replies-origin");
    let org = origin.org("replies");
    let with_conversations = origin.store().org_snapshot(org, true).expect("snapshot");
    assert!(with_conversations.tables.contains_key("message_replies"));
    let without_conversations = origin.store().org_snapshot(org, false).expect("snapshot");
    assert!(!without_conversations.tables.contains_key("message_replies"));
    let target = Scenario::new("replies-target");
    let report = target
        .store()
        .import_snapshot(with_conversations, ImportTarget::Origin)
        .expect("imports the snapshot");
    assert!(report.created_org);
    assert_eq!(target.count("SELECT count(*) FROM message_replies", &[]), 0);
}
