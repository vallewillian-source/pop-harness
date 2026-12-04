use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::migrations::migrate;
use poph_store::{HARNESS_MIGRATIONS, Store, file_version, harness_target_version};
use poph_types::{EffectState, ExecutionStatus, StepStatus};
use rusqlite::Connection;

const MIGRATION: &str = "0013_flows_revisions_executions_and_effects";

fn folder_new(label: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let folder =
        std::env::temp_dir().join(format!("poph-flows-{label}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the test folder");
    folder
}

fn connection(path: &std::path::Path) -> Connection {
    let conn = Connection::open(path).expect("opens the database to check");
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 2000;")
        .expect("pragmas");
    conn
}

fn count_rows(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).expect("counts")
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

struct Scenario {
    folder: PathBuf,
    _store: Store,
    conn: Connection,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = folder_new(label);
        let harness = folder.join("harness.db");
        let store = Store::open_at(&harness, &folder.join("rag.db")).expect("opens and migrates");
        let conn = connection(&harness);
        Self {
            folder,
            _store: store,
            conn,
        }
    }

    fn org(&self, label: &str) -> String {
        let org = new_id();
        self.conn
            .execute(
                "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, ?2, ?3, 1, 1)",
                rusqlite::params![org, format!("Org {label}"), format!("org-{label}")],
            )
            .expect("org");
        org
    }

    fn agent(&self, org: &str, label: &str) -> String {
        let agent = new_id();
        self.conn
            .execute(
                "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at,
                                     updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'antigravity2api', 'gemini', 1, 1)",
                rusqlite::params![
                    agent,
                    org,
                    format!("Agent {label}"),
                    format!("agent-{label}")
                ],
            )
            .expect("agent");
        agent
    }

    fn case(&self, org: &str, agent: &str) -> String {
        let case = new_id();
        self.conn
            .execute(
                "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status,
                                     opened_at)
                 VALUES (?1, ?2, NULL, ?3, 'whatsapp', 'open', 1)",
                rusqlite::params![case, org, agent],
            )
            .expect("case");
        case
    }

    fn flow(&self, org: &str, slug: &str) -> String {
        let flow = new_id();
        self.conn
            .execute(
                "INSERT INTO flows (id, org_id, slug, name, description) VALUES (?1, ?2, ?3, ?4, '')",
                rusqlite::params![flow, org, slug, format!("Flow {slug}")],
            )
            .expect("flow");
        flow
    }

    fn revision(&self, org: &str, flow: &str, number: i64) -> String {
        let revision = new_id();
        self.conn
            .execute(
                "INSERT INTO flow_revisions
                    (id, org_id, flow_id, number, source, source_sha256, definition_json,
                     published_at, published_by)
                 VALUES (?1, ?2, ?3, ?4, 'flow(id = \"x\")', 'sha', '{}', 1, 'cli')",
                rusqlite::params![revision, org, flow, number],
            )
            .expect("revision");
        revision
    }

    fn execution(&self, org: &str, case: &str, flow: &str, revision: &str) -> String {
        let execution = new_id();
        self.conn
            .execute(
                "INSERT INTO flow_executions
                    (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'start', 1)",
                rusqlite::params![execution, org, case, flow, revision],
            )
            .expect("execution");
        execution
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn migration_creates_six_tables_with_columns_and_indexes() {
    let scenario = Scenario::new("schema");
    let harness = scenario.folder.join("harness.db");
    assert_eq!(
        file_version(&harness).expect("version"),
        Some(harness_target_version())
    );
    assert!(
        harness_target_version() >= 13,
        "migration 0013 must be registered"
    );
    assert!(
        HARNESS_MIGRATIONS.iter().any(|m| m.name == MIGRATION),
        "migration {MIGRATION} is not in MIGRACOES_HARNESS"
    );

    let expected_value: &[(&str, &[&str])] = &[
        (
            "flows",
            &[
                "id",
                "org_id",
                "slug",
                "name",
                "description",
                "status",
                "draft_source",
                "current_revision",
                "version",
            ],
        ),
        (
            "flow_revisions",
            &[
                "id",
                "org_id",
                "flow_id",
                "number",
                "source",
                "source_sha256",
                "definition_json",
                "schema_version",
                "published_at",
                "published_by",
                "resolutions_json",
            ],
        ),
        (
            "agent_flows",
            &["org_id", "agent_id", "flow_id", "released_at"],
        ),
        (
            "flow_executions",
            &[
                "id",
                "org_id",
                "case_id",
                "flow_id",
                "revision_id",
                "status",
                "current_node",
                "data_json",
                "result",
                "end_reason",
                "started_at",
                "completed_at",
                "version",
            ],
        ),
        (
            "flow_execution_steps",
            &[
                "id",
                "org_id",
                "execution_id",
                "node_id",
                "order",
                "status",
                "data_json",
                "actors_that_acted_json",
                "entered_at",
                "finished_at",
            ],
        ),
        (
            "flow_effects",
            &[
                "id",
                "org_id",
                "case_id",
                "execution_id",
                "key",
                "kind",
                "payload_json",
                "state",
                "attempts",
                "last_error",
                "next_attempt_at",
                "sent_at",
                "created_at",
            ],
        ),
    ];
    for (table, columns) in expected_value {
        let from_database = scenario._store.columns(table).expect("table columns");
        for column in *columns {
            assert!(
                from_database.iter().any(|c| c == column),
                "table {table} without column {column}; it has {from_database:?}"
            );
        }
    }

    for index in [
        "ux_flows_slug",
        "ux_flows_org_id",
        "ix_flows_org_status",
        "ux_flow_revisions_number",
        "ix_agent_flows_flow",
        "ux_flow_executions_active",
        "ux_flow_executions_org_id",
        "ix_flow_executions_case",
        "ix_flow_executions_revision",
        "ux_flow_execution_steps_order",
        "ux_flow_effects_key",
        "ix_flow_effects_queue",
        "ix_flow_effects_org",
        "ix_cases_org_agent",
    ] {
        let exists = count_rows(
            &scenario.conn,
            &format!(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = '{index}'"
            ),
        );
        assert_eq!(exists, 1, "index {index} was not created");
    }

    let mut columns = scenario
        .conn
        .prepare("PRAGMA index_info('ix_cases_org_agent')")
        .expect("pragma index_info")
        .query_map([], |row| row.get::<_, String>(2))
        .expect("reads the index")
        .collect::<Result<Vec<_>, _>>()
        .expect("index columns");
    columns.sort_by_key(|name| match name.as_str() {
        "org_id" => 0,
        "agent_id" => 1,
        _ => 2,
    });
    assert_eq!(
        columns,
        vec!["org_id", "agent_id", "opened_at"],
        "the agent filter index needs the three columns"
    );

    for trigger in [
        "tr_flow_revisions_without_update",
        "tr_flow_revisions_without_delete",
    ] {
        let exists = count_rows(
            &scenario.conn,
            &format!(
                "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name = '{trigger}'"
            ),
        );
        assert_eq!(exists, 1, "trigger {trigger} was not created");
    }
}

#[test]
fn database_refuses_two_active_executions_in_same_case() {
    let scenario = Scenario::new("active");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);
    let case = scenario.case(&org, &agent);

    let first = scenario.execution(&org, &case, &flow, &revision);

    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'start', 2)",
            rusqlite::params![new_id(), org, case, flow, revision],
        )
        .expect_err("the second active execution of the same case must be refused");
    assert!(
        error.to_string().contains("UNIQUE"),
        "unexpected error: {error}"
    );

    scenario
        .conn
        .execute(
            "UPDATE flow_executions SET status = 'completed', completed_at = 5 WHERE id = ?1",
            [&first],
        )
        .expect("completes the execution");
    scenario.execution(&org, &case, &flow, &revision);

    let other_case = scenario.case(&org, &agent);
    scenario.execution(&org, &other_case, &flow, &revision);

    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at,
                 completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'start', 3, 9)",
            rusqlite::params![new_id(), org, other_case, flow, revision],
        )
        .expect_err("active with an end instant must be refused");
    assert!(
        error.to_string().contains("CHECK"),
        "unexpected error: {error}"
    );
    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'completed', 'start', 4)",
            rusqlite::params![new_id(), org, other_case, flow, revision],
        )
        .expect_err("closed without an end instant must be refused");
    assert!(
        error.to_string().contains("CHECK"),
        "unexpected error: {error}"
    );
}

#[test]
fn published_revision_cannot_be_changed_nor_deleted() {
    let scenario = Scenario::new("imutavel");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);

    let error = scenario
        .conn
        .execute(
            "UPDATE flow_revisions SET source = 'something else' WHERE id = ?1",
            [&revision],
        )
        .expect_err("changing a published revision must be refused by the database");
    assert!(
        error.to_string().contains("immutable"),
        "unexpected error: {error}"
    );
    assert!(
        scenario
            .conn
            .execute(
                "UPDATE flow_revisions SET number = 7 WHERE id = ?1",
                [&revision]
            )
            .is_err(),
        "changing the revision number must be refused"
    );

    let error = scenario
        .conn
        .execute("DELETE FROM flow_revisions WHERE id = ?1", [&revision])
        .expect_err("deleting a published revision must be refused by the database");
    assert!(
        error.to_string().contains("immutable"),
        "unexpected error: {error}"
    );

    let source: String = scenario
        .conn
        .query_row(
            "SELECT source FROM flow_revisions WHERE id = ?1",
            [&revision],
            |row| row.get(0),
        )
        .expect("the revision remains in the database");
    assert_eq!(source, "flow(id = \"x\")");

    scenario
        .conn
        .execute("DELETE FROM flows WHERE id = ?1", [&flow])
        .expect("deleting the flow with force takes the revisions");
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_revisions"),
        0,
        "the revisions of the deleted flow were left orphaned"
    );
}

#[test]
fn database_refuses_link_between_different_orgs() {
    let scenario = Scenario::new("orgs");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");

    let flow_a = scenario.flow(&org_a, "from-a");
    let flow_b = scenario.flow(&org_b, "from-b");

    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_revisions
                (id, org_id, flow_id, number, source, source_sha256, definition_json,
                 published_at, published_by)
             VALUES (?1, ?2, ?3, 1, 'x', 'sha', '{}', 1, 'cli')",
            rusqlite::params![new_id(), org_a, flow_b],
        )
        .expect_err("a revision crossing orgs must be refused by the database");
    assert!(
        error.to_string().contains("FOREIGN KEY"),
        "unexpected error: {error}"
    );

    assert!(
        scenario
            .conn
            .execute(
                "INSERT INTO agent_flows (org_id, agent_id, flow_id, released_at)
                 VALUES (?1, ?2, ?3, 1)",
                rusqlite::params![org_a, agent_a, flow_b],
            )
            .is_err(),
        "permission for a flow of another org must be refused"
    );

    let case_a = scenario.case(&org_a, &agent_a);
    let revision_b = scenario.revision(&org_b, &flow_b, 1);
    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'start', 1)",
            rusqlite::params![new_id(), org_b, case_a, flow_b, revision_b],
        )
        .expect_err("an execution pointing to a case of another org must be refused");
    assert!(
        error.to_string().contains("FOREIGN KEY"),
        "unexpected error: {error}"
    );

    let revision_a = scenario.revision(&org_a, &flow_a, 1);
    let execution_a = scenario.execution(&org_a, &case_a, &flow_a, &revision_a);
    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, 'k', 'message_to_customer', '{}', 1)",
            rusqlite::params![
                new_id(),
                org_b,
                scenario.case(&org_b, &scenario.agent(&org_b, "b")),
                execution_a
            ],
        )
        .expect_err("an effect crossing orgs must be refused");
    assert!(
        error.to_string().contains("FOREIGN KEY"),
        "unexpected error: {error}"
    );

    scenario
        .conn
        .execute(
            "INSERT INTO agent_flows (org_id, agent_id, flow_id, released_at)
             VALUES (?1, ?2, ?3, 1)",
            rusqlite::params![org_a, agent_a, flow_a],
        )
        .expect("permission in the same org is accepted");
}

#[test]
fn deleting_agent_removes_only_permission() {
    let scenario = Scenario::new("permission");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let another = scenario.agent(&org, "b");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);
    scenario
        .conn
        .execute(
            "INSERT INTO agent_flows (org_id, agent_id, flow_id, released_at)
             VALUES (?1, ?2, ?3, 10), (?1, ?4, ?3, 10)",
            rusqlite::params![org, agent, flow, another],
        )
        .expect("two permissions");
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM agent_flows"),
        2
    );

    scenario
        .conn
        .execute("DELETE FROM agents WHERE id = ?1", [&agent])
        .expect("deletes the agent");

    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM agent_flows"),
        1,
        "deleting the agent must take only its permission"
    );
    assert_eq!(count_rows(&scenario.conn, "SELECT count(*) FROM flows"), 1);
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_revisions"),
        1
    );
    let restante: String = scenario
        .conn
        .query_row("SELECT agent_id FROM agent_flows", [], |row| row.get(0))
        .expect("permission of the other agent");
    assert_eq!(restante, another);

    scenario
        .conn
        .execute("DELETE FROM flows WHERE id = ?1", [&flow])
        .expect("deletes the flow");
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM agent_flows"),
        0,
        "the permission of a deleted flow remained in the database"
    );
    let _ = revision;
}

#[test]
fn slug_and_number_respect_uniqueness_by_org_and_by_flow() {
    let scenario = Scenario::new("unicidade");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");

    scenario.flow(&org_a, "schedule");
    let error = scenario
        .conn
        .execute(
            "INSERT INTO flows (id, org_id, slug, name) VALUES (?1, ?2, 'schedule', 'Other')",
            rusqlite::params![new_id(), org_a],
        )
        .expect_err("a repeated slug in the same org must be refused");
    assert!(
        error.to_string().contains("UNIQUE"),
        "unexpected error: {error}"
    );
    scenario.flow(&org_b, "schedule");

    let flow = scenario.flow(&org_a, "triagem");
    let other_flow = scenario.flow(&org_a, "confirm");
    scenario.revision(&org_a, &flow, 1);
    scenario.revision(&org_a, &flow, 2);
    let error = scenario
        .conn
        .execute(
            "INSERT INTO flow_revisions
                (id, org_id, flow_id, number, source, source_sha256, definition_json,
                 published_at, published_by)
             VALUES (?1, ?2, ?3, 1, 'x', 'sha', '{}', 1, 'cli')",
            rusqlite::params![new_id(), org_a, flow],
        )
        .expect_err("a repeated number in the same flow must be refused");
    assert!(
        error.to_string().contains("UNIQUE"),
        "unexpected error: {error}"
    );
    scenario.revision(&org_a, &other_flow, 1);
}

#[test]
fn running_migration_again_does_nothing() {
    let mut scenario = Scenario::new("idempotent");
    let org = scenario.org("a");
    scenario.flow(&org, "schedule");
    let before = count_rows(&scenario.conn, "SELECT count(*) FROM flows");

    let reports = scenario._store.migrate().expect("migrates again");
    assert!(reports.already_up_to_date(), "{reports:?}");

    scenario.conn = connection(&scenario.folder.join("harness.db"));
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flows"),
        before
    );
    assert_eq!(
        file_version(&scenario.folder.join("harness.db")).expect("version"),
        Some(harness_target_version())
    );
}

#[test]
fn vocabulary_accepts_exactly_the_texts_of_poph_types() {
    let scenario = Scenario::new("vocabulario");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);

    for status in ExecutionStatus::ALL {
        let case = scenario.case(&org, &agent);
        let finished_at = if *status == ExecutionStatus::Active {
            None
        } else {
            Some(9_i64)
        };
        scenario
            .conn
            .execute(
                "INSERT INTO flow_executions
                    (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at,
                     completed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'start', 1, ?7)",
                rusqlite::params![
                    new_id(),
                    org,
                    case,
                    flow,
                    revision,
                    status.as_text(),
                    finished_at
                ],
            )
            .unwrap_or_else(|error| panic!("status {status} refused by the database: {error}"));
    }

    let case = scenario.case(&org, &agent);
    let execution = scenario.execution(&org, &case, &flow, &revision);

    for (index, status) in StepStatus::ALL.iter().enumerate() {
        let completed_at = if *status == StepStatus::Completed {
            Some(7_i64)
        } else {
            None
        };
        scenario
            .conn
            .execute(
                "INSERT INTO flow_execution_steps
                    (id, org_id, execution_id, node_id, [order], status, entered_at, finished_at)
                 VALUES (?1, ?2, ?3, 'collection', ?4, ?5, 1, ?6)",
                rusqlite::params![
                    new_id(),
                    org,
                    execution,
                    index as i64 + 1,
                    status.as_text(),
                    completed_at
                ],
            )
            .unwrap_or_else(|error| panic!("step status {status} refused: {error}"));
    }

    for (index, state) in EffectState::ALL.iter().enumerate() {
        for (position, kind) in ["message_to_customer", "notify_whatsapp", "forward"]
            .iter()
            .enumerate()
        {
            let key = index * 3 + position + 1;
            let sent_at = if *state == EffectState::Sent {
                Some(3_i64)
            } else {
                None
            };
            scenario
                .conn
                .execute(
                    "INSERT INTO flow_effects
                        (id, org_id, case_id, execution_id, key, kind, state, sent_at,
                         created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
                    rusqlite::params![
                        new_id(),
                        org,
                        case,
                        execution,
                        format!("effect-{key}"),
                        kind,
                        state.as_text(),
                        sent_at
                    ],
                )
                .unwrap_or_else(|error| panic!("effect {kind}/{state} refused: {error}"));
        }
    }

    for (sql, label) in [
        (
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
             VALUES ('x', 'org', 'f', 'fl', 'r', 'paused', 'start', 1)",
            "execution status outside the list",
        ),
        (
            "INSERT INTO flow_execution_steps
                (id, org_id, execution_id, node_id, [order], status, entered_at)
             VALUES ('x', 'org', 'e', 'n', 99, 'done', 1)",
            "step status outside the list",
        ),
        (
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES ('x', 'org', 'f', 'e', 'k', 'call_customer', 'pending', 1)",
            "effect kind outside the list",
        ),
    ] {
        assert!(
            scenario.conn.execute(sql, []).is_err(),
            "{label} must be refused"
        );
    }
    assert!(
        scenario
            .conn
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'invented', 'encaminhar', 'delivered', 1)",
                rusqlite::params![new_id(), org, case, execution],
            )
            .is_err(),
        "effect state outside the list must be refused"
    );
    assert!(
        scenario
            .conn
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'without-instant', 'encaminhar', 'sent', 1)",
                rusqlite::params![new_id(), org, case, execution],
            )
            .is_err(),
        "a sent effect without `sent_at` must be refused"
    );
}

#[test]
fn deleting_org_takes_everything_without_hitting_trigger() {
    let scenario = Scenario::new("deleted-org");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);
    let case = scenario.case(&org, &agent);
    let execution = scenario.execution(&org, &case, &flow, &revision);
    scenario
        .conn
        .execute(
            "INSERT INTO agent_flows (org_id, agent_id, flow_id, released_at)
             VALUES (?1, ?2, ?3, 1)",
            rusqlite::params![org, agent, flow],
        )
        .expect("permission");
    scenario
        .conn
        .execute(
            "INSERT INTO flow_execution_steps
                (id, org_id, execution_id, node_id, [order], status, entered_at)
             VALUES (?1, ?2, ?3, 'collection', 1, 'pending', 1)",
            rusqlite::params![new_id(), org, execution],
        )
        .expect("step");
    scenario
        .conn
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, 'k', 'forward', '{}', 1)",
            rusqlite::params![new_id(), org, case, execution],
        )
        .expect("effect");

    scenario
        .conn
        .execute("DELETE FROM orgs WHERE id = ?1", [&org])
        .expect("deleting the org cannot hit the immutability trigger");

    for table in [
        "flows",
        "flow_revisions",
        "agent_flows",
        "flow_executions",
        "flow_execution_steps",
        "flow_effects",
    ] {
        assert_eq!(
            count_rows(&scenario.conn, &format!("SELECT count(*) FROM {table}")),
            0,
            "{table} was left with an orphan row after deleting the org"
        );
    }
}

#[test]
fn steps_and_effects_disappear_with_execution_and_executions_with_case() {
    let scenario = Scenario::new("cascata");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule");
    let revision = scenario.revision(&org, &flow, 1);
    let case = scenario.case(&org, &agent);
    let execution = scenario.execution(&org, &case, &flow, &revision);

    scenario
        .conn
        .execute(
            "INSERT INTO flow_execution_steps
                (id, org_id, execution_id, node_id, [order], status, entered_at)
             VALUES (?1, ?2, ?3, 'collection', 1, 'pending', 1)",
            rusqlite::params![new_id(), org, execution],
        )
        .expect("step");
    scenario
        .conn
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, 'k', 'notify_whatsapp', '{}', 1)",
            rusqlite::params![new_id(), org, case, execution],
        )
        .expect("effect");
    assert!(
        scenario
            .conn
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, payload_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, 'k', 'encaminhar', '{}', 2)",
                rusqlite::params![new_id(), org, case, execution],
            )
            .is_err(),
        "a repeated effect key in the same execution must be refused"
    );

    assert!(
        scenario
            .conn
            .execute(
                "INSERT INTO flow_execution_steps
                    (id, org_id, execution_id, node_id, [order], status, entered_at)
                 VALUES (?1, ?2, ?3, 'payment', 1, 'pending', 2)",
                rusqlite::params![new_id(), org, execution],
            )
            .is_err(),
        "a repeated order in the same execution must be refused"
    );

    scenario
        .conn
        .execute("DELETE FROM cases WHERE id = ?1", [&case])
        .expect("deletes the case");
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_executions"),
        0
    );
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_execution_steps"),
        0
    );
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_effects"),
        0
    );

    assert_eq!(count_rows(&scenario.conn, "SELECT count(*) FROM flows"), 1);
    assert_eq!(
        count_rows(&scenario.conn, "SELECT count(*) FROM flow_revisions"),
        1
    );
}

const MIGRATION_HTTP_EFFECTS: &str = "0020_flow_http_effects";

const EFFECTS_SNAPSHOT: &str = "SELECT id || '|' || org_id || '|' || case_id || '|' || execution_id || '|' \
    || key || '|' || kind || '|' || payload_json || '|' || state || '|' || attempts || '|' \
    || coalesce(last_error, '<null>') || '|' || coalesce(next_attempt_at, '<null>') || '|' \
    || coalesce(sent_at, '<null>') || '|' || created_at \
    FROM flow_effects ORDER BY id";

const EFFECTS_SNAPSHOT_KIND: &str = "SELECT id || '|' || org_id || '|' || case_id || '|' || execution_id || '|' \
    || key || '|' || kind || '|' || payload_json || '|' || state || '|' || attempts || '|' \
    || coalesce(last_error, '<null>') || '|' || coalesce(next_attempt_at, '<null>') || '|' \
    || coalesce(sent_at, '<null>') || '|' || created_at \
    FROM flow_effects ORDER BY id";

const INDEXES_SNAPSHOT: &str = "SELECT name || ' ' || coalesce(sql, '<automatic>') FROM sqlite_master \
    WHERE type = 'index' AND tbl_name = 'flow_effects' ORDER BY name";

fn snapshot(conn: &Connection, sql: &str) -> Vec<String> {
    conn.prepare(sql)
        .expect("prepares the read")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("reads")
        .collect::<Result<Vec<_>, _>>()
        .expect("rows")
}

fn seed_effects_version_19(conn: &Connection) {
    let org = new_id();
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, 'Org', 'org-effects', 1, 1)",
        rusqlite::params![org],
    )
    .expect("org");
    let agent = new_id();
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, 'Agent', 'agent-effects', 'antigravity2api', 'gemini', 1, 1)",
        rusqlite::params![agent, org],
    )
    .expect("agent");
    let case = new_id();
    conn.execute(
        "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status, opened_at)
         VALUES (?1, ?2, NULL, ?3, 'whatsapp', 'open', 1)",
        rusqlite::params![case, org, agent],
    )
    .expect("case");
    let flow = new_id();
    conn.execute(
        "INSERT INTO flows (id, org_id, slug, name, description) VALUES (?1, ?2, 'schedule', 'Schedule flow', '')",
        rusqlite::params![flow, org],
    )
    .expect("flow");
    let revision = new_id();
    conn.execute(
        "INSERT INTO flow_revisions
            (id, org_id, flow_id, number, source, source_sha256, definition_json, published_at, published_by)
         VALUES (?1, ?2, ?3, 1, 'flow(id = \"x\")', 'sha', '{}', 1, 'cli')",
        rusqlite::params![revision, org, flow],
    )
    .expect("revision");
    let execution = new_id();
    conn.execute(
        "INSERT INTO flow_executions
            (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'ativa', 'start', 1)",
        rusqlite::params![execution, org, case, flow, revision],
    )
    .expect("execution");

    type EffectV19 = (
        &'static str,
        &'static str,
        i64,
        Option<&'static str>,
        Option<i64>,
        Option<i64>,
    );
    let effects: [EffectV19; 4] = [
        ("pendente", "mensagem_ao_cliente", 0, None, Some(10), None),
        ("enviando", "notificar_whatsapp", 1, None, Some(20), None),
        ("enviado", "encaminhar", 1, None, None, Some(30)),
        (
            "falhou",
            "mensagem_ao_cliente",
            3,
            Some("timeout"),
            None,
            None,
        ),
    ];
    for (index, (state, kind, attempts, failure, next_try, sent_at)) in effects.iter().enumerate() {
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, state,
                 attempts, last_error, next_attempt_at, sent_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, '{\"text\":\"hi\"}', ?7, ?8, ?9, ?10, ?11, 1)",
            rusqlite::params![
                new_id(),
                org,
                case,
                execution,
                format!("effect-{}", index + 1),
                kind,
                state,
                attempts,
                failure,
                next_try,
                sent_at
            ],
        )
        .unwrap_or_else(|error| panic!("effect {state} refused: {error}"));
    }
}

#[test]
fn upgrade_from_version_19_keeps_effect_rows_and_indexes_and_accepts_new_types() {
    let folder = folder_new("effects-0020");
    let harness = folder.join("harness.db");
    let before = HARNESS_MIGRATIONS
        .iter()
        .position(|m| m.name == MIGRATION_HTTP_EFFECTS)
        .expect("migration 0020 is registered");
    assert_eq!(HARNESS_MIGRATIONS[before - 1].version, 19);

    let (rows_before, indexes_before) = {
        let conn = Connection::open(&harness).expect("opens the database of version 19");
        migrate(
            &conn,
            "harness.db",
            &harness,
            &HARNESS_MIGRATIONS[..before],
            1,
        )
        .expect("migrates up to version 19");
        seed_effects_version_19(&conn);
        (
            snapshot(&conn, EFFECTS_SNAPSHOT),
            snapshot(&conn, INDEXES_SNAPSHOT),
        )
    };
    assert_eq!(rows_before.len(), 4, "{rows_before:?}");
    for state in ["pendente", "enviando", "enviado", "falhou"] {
        assert!(
            rows_before
                .iter()
                .any(|row| row.contains(&format!("|{state}|"))),
            "state {state} is missing before the migration"
        );
    }
    assert_eq!(indexes_before.len(), 4, "{indexes_before:?}");

    let store = Store::open_at(&harness, &folder.join("rag.db")).expect("applies version 20");
    drop(store);

    let conn = connection(&harness);
    assert_eq!(
        file_version(&harness).expect("version"),
        Some(harness_target_version())
    );
    let rows_after = snapshot(&conn, EFFECTS_SNAPSHOT_KIND);
    assert_eq!(rows_after.len(), rows_before.len(), "no effect row is lost");
    for state in ["pending", "sending", "sent", "failed"] {
        assert!(
            rows_after
                .iter()
                .any(|row| row.contains(&format!("|{state}|"))),
            "state {state} is missing after the migration"
        );
    }
    assert_eq!(
        snapshot(&conn, INDEXES_SNAPSHOT),
        indexes_before,
        "indexes changed in the migration"
    );

    let (org, case, execution): (String, String, String) = conn
        .query_row(
            "SELECT org_id, case_id, execution_id FROM flow_effects LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("one effect row");
    for kind in ["sync_calendar", "schedule_transition"] {
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', 1)",
            rusqlite::params![new_id(), org, case, execution, format!("new-{kind}"), kind],
        )
        .unwrap_or_else(|error| panic!("kind {kind} refused by version 20: {error}"));
    }
    assert!(
        conn.execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, state, created_at)
             VALUES (?1, ?2, ?3, ?4, 'unknown', 'call_customer', 'pending', 1)",
            rusqlite::params![new_id(), org, case, execution],
        )
        .is_err(),
        "an unknown kind must be refused by version 20"
    );
    assert_eq!(
        count_rows(&conn, "SELECT count(*) FROM flow_effects"),
        6,
        "the two new inserts enter and the refused one does not"
    );
}

const MIGRATION_ENGLISH_COLUMNS: &str = "0026_english_columns";

#[test]
fn upgrade_from_version_25_renames_the_portuguese_columns_keeping_rows() {
    let folder = folder_new("english-columns");
    let harness = folder.join("harness.db");
    let before = HARNESS_MIGRATIONS
        .iter()
        .position(|m| m.name == MIGRATION_ENGLISH_COLUMNS)
        .expect("migration 0026 is registered");
    assert_eq!(HARNESS_MIGRATIONS[before - 1].version, 25);

    let conn = Connection::open(&harness).expect("opens the database of version 25");
    migrate(
        &conn,
        "harness.db",
        &harness,
        &HARNESS_MIGRATIONS[..before],
        1,
    )
    .expect("migrates up to version 25");
    conn.execute_batch(
        "ALTER TABLE flows RENAME COLUMN name TO nome;
         ALTER TABLE flows RENAME COLUMN description TO descricao;
         ALTER TABLE flow_revisions RENAME COLUMN source TO fonte;
         ALTER TABLE flow_revisions RENAME COLUMN schema_version TO schema_versao;
         ALTER TABLE flow_execution_steps RENAME COLUMN node_id TO no_id;",
    )
    .expect("returns the columns to the version 25 names");

    let org = new_id();
    let agent = new_id();
    let case = new_id();
    let flow = new_id();
    let revision = new_id();
    let execution = new_id();
    let step = new_id();
    conn.execute(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at) VALUES (?1, 'Org', 'org-columns', 1, 1)",
        rusqlite::params![org],
    )
    .expect("org");
    conn.execute(
        "INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
         VALUES (?1, ?2, 'Agent', 'agent-columns', 'antigravity2api', 'gemini', 1, 1)",
        rusqlite::params![agent, org],
    )
    .expect("agent");
    conn.execute(
        "INSERT INTO cases (id, org_id, conversation_id, agent_id, channel, status, opened_at)
         VALUES (?1, ?2, NULL, ?3, 'whatsapp', 'open', 1)",
        rusqlite::params![case, org, agent],
    )
    .expect("case");
    conn.execute(
        "INSERT INTO flows (id, org_id, slug, nome, descricao) VALUES (?1, ?2, 'schedule', 'Schedule', 'Books a visit')",
        rusqlite::params![flow, org],
    )
    .expect("flow");
    conn.execute(
        "INSERT INTO flow_revisions
            (id, org_id, flow_id, number, fonte, source_sha256, definition_json, schema_versao,
             published_at, published_by)
         VALUES (?1, ?2, ?3, 1, 'flow(id = \"x\")', 'sha', '{}', 1, 1, 'cli')",
        rusqlite::params![revision, org, flow],
    )
    .expect("revision");
    conn.execute(
        "INSERT INTO flow_executions
            (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'collect', 1)",
        rusqlite::params![execution, org, case, flow, revision],
    )
    .expect("execution");
    conn.execute(
        "INSERT INTO flow_execution_steps
            (id, org_id, execution_id, no_id, [order], status, entered_at)
         VALUES (?1, ?2, ?3, 'collect', 1, 'pending', 1)",
        rusqlite::params![step, org, execution],
    )
    .expect("step");
    drop(conn);

    let store = Store::open_at(&harness, &folder.join("rag.db")).expect("applies version 26");
    let flows = store.columns("flows").expect("flow columns");
    let revisions = store.columns("flow_revisions").expect("revision columns");
    let steps = store.columns("flow_execution_steps").expect("step columns");
    for column in ["name", "description"] {
        assert!(flows.contains(&column.to_owned()), "flows without {column}");
    }
    for column in ["source", "schema_version"] {
        assert!(
            revisions.contains(&column.to_owned()),
            "flow_revisions without {column}"
        );
    }
    assert!(
        steps.contains(&"node_id".to_owned()),
        "flow_execution_steps without node_id"
    );
    for column in ["nome", "descricao", "fonte", "schema_versao", "no_id"] {
        assert!(
            !flows.contains(&column.to_owned())
                && !revisions.contains(&column.to_owned())
                && !steps.contains(&column.to_owned()),
            "the Portuguese column {column} survived the upgrade"
        );
    }

    let conn = connection(&harness);
    let (name, description): (String, String) = conn
        .query_row(
            "SELECT name, description FROM flows WHERE id = ?1",
            [&flow],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("flow row");
    assert_eq!(
        (name.as_str(), description.as_str()),
        ("Schedule", "Books a visit")
    );
    let (source, schema_version): (String, i64) = conn
        .query_row(
            "SELECT source, schema_version FROM flow_revisions WHERE id = ?1",
            [&revision],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("revision row");
    assert_eq!((source.as_str(), schema_version), ("flow(id = \"x\")", 1));
    let node_id: String = conn
        .query_row(
            "SELECT node_id FROM flow_execution_steps WHERE id = ?1",
            [&step],
            |row| row.get(0),
        )
        .expect("step row");
    assert_eq!(node_id, "collect");

    for index in [
        "ux_flows_slug",
        "ux_flows_org_id",
        "ix_flows_org_status",
        "ux_flow_revisions_number",
        "ix_agent_flows_flow",
        "ux_flow_execution_steps_order",
    ] {
        assert_eq!(
            count_rows(
                &conn,
                &format!(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = '{index}'"
                )
            ),
            1,
            "index {index} was not recreated"
        );
    }
    for trigger in [
        "tr_flow_revisions_without_update",
        "tr_flow_revisions_without_delete",
    ] {
        assert_eq!(
            count_rows(
                &conn,
                &format!(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name = '{trigger}'"
                )
            ),
            1,
            "trigger {trigger} was not recreated"
        );
    }
}
