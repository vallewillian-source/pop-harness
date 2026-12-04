use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    ACTION_PUBLISH, Flow, FlowRevision, NewFlow, NewOrg, Org, RevisionPublication, Store,
    StoreError,
};
use poph_types::{DomainError, FlowId, OrgId};
use rusqlite::Connection;

const SOURCE_1: &str = "flow(id = \"schedule_visit\")\n";
const SHA_1: &str = "0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6";
const SOURCE_2: &str = "flow(id = \"schedule_visit\")\nstep(\"start\")";
const SHA_2: &str = "3aaae52107587d5a85e81aa60685690720f0b18a0c3c432504d017eef936428d";
const IR_1: &str = "{\"schema_version\":1,\"steps\":[{\"id\":\"start\"}]}";
const IR_2: &str = "{\"schema_version\":1,\"steps\":[{\"id\":\"start\"},{\"id\":\"end\"}]}";

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-revisions-{label}-{}-{n}", std::process::id()));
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

    fn flow(&self, org: &Org, slug: &str) -> Flow {
        self.store()
            .flows()
            .create(
                org.id,
                NewFlow {
                    slug: slug.to_owned(),
                    name: format!("Flow {slug}"),
                    description: String::new(),
                    draft_source: "draft still invalid".to_owned(),
                },
            )
            .expect("creates the flow")
    }

    fn publication(expected: u64, source: &str, ir: &str) -> RevisionPublication {
        RevisionPublication {
            expected,
            source: source.to_owned(),
            definition_json: ir.to_owned(),
            schema_version: Some(1),
            resolutions_json: "{\"sales_department\":\"dep-1\"}".to_owned(),
            actor_kind: "admin_token".to_owned(),
            actor_id: Some("tok_1".to_owned()),
        }
    }

    fn publish(
        &self,
        org: &Org,
        flow: &Flow,
        expected: u64,
        source: &str,
        ir: &str,
    ) -> Result<FlowRevision, StoreError> {
        self.store().revisions().publish_revision(
            org.id,
            flow.id,
            Self::publication(expected, source, ir),
        )
    }

    fn flow_current(&self, org: &Org, flow: &Flow) -> Flow {
        self.store()
            .flows()
            .get(org.id, flow.id)
            .expect("reads the flow")
    }

    fn count_rows(&self, conn: &Connection, sql: &str, org: OrgId, flow: FlowId) -> i64 {
        conn.query_row(
            sql,
            rusqlite::params![org.to_string(), flow.to_string()],
            |row| row.get(0),
        )
        .expect("counts")
    }

    fn revisions(&self, conn: &Connection, org: &Org, flow: &Flow) -> i64 {
        self.count_rows(
            conn,
            "SELECT COUNT(*) FROM flow_revisions WHERE org_id = ?1 AND flow_id = ?2",
            org.id,
            flow.id,
        )
    }

    fn audits(&self, conn: &Connection, org: &Org, flow: &Flow) -> i64 {
        self.count_rows(
            conn,
            "SELECT COUNT(*) FROM audit_log
              WHERE org_id = ?1 AND entity_id = ?2 AND action = 'flow_publish'",
            org.id,
            flow.id,
        )
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn publishing_writes_revision_one_and_updates_flow() {
    let scenario = Scenario::new("first");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    let revision = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("publishes revision 1");

    assert_eq!(revision.number, 1);
    assert_eq!(revision.source, SOURCE_1);
    assert_eq!(
        revision.source_sha256, SHA_1,
        "the hash is of the exact text"
    );
    assert_eq!(revision.definition_json, IR_1);
    assert_eq!(revision.schema_version, 1);
    assert_eq!(revision.published_by, "admin_token");
    assert_eq!(
        revision.resolutions_json,
        "{\"sales_department\":\"dep-1\"}"
    );
    assert!(revision.published_at > 0);
    assert_eq!(revision.org_id, org.id);
    assert_eq!(revision.flow_id, flow.id);

    let later = scenario.flow_current(&org, &flow);
    assert_eq!(later.current_revision, Some(1));
    assert_eq!(
        later.draft_source, SOURCE_1,
        "the draft becomes the published one"
    );
    assert_eq!(later.version, 2, "publishing advances the flow version");

    let conn = scenario.connection();
    let (id, source, sha, ir): (String, String, String, String) = conn
        .query_row(
            "SELECT id, source, source_sha256, definition_json FROM flow_revisions
              WHERE org_id = ?1 AND flow_id = ?2 AND number = 1",
            rusqlite::params![org.id.to_string(), flow.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("reads the recorded revision");
    assert_eq!(id, revision.id.to_string());
    assert_eq!(source, SOURCE_1);
    assert_eq!(sha, SHA_1);
    assert_eq!(ir, IR_1);
}

#[test]
fn publication_audit_keeps_action_entity_and_detail() {
    let scenario = Scenario::new("audit");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let revision = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("publishes");

    let conn = scenario.connection();
    let (action, entity, actor_kind, actor_id, detail): (
        String,
        String,
        String,
        Option<String>,
        String,
    ) = conn
        .query_row(
            "SELECT action, entity, actor_kind, actor_id, detail_json FROM audit_log
              WHERE org_id = ?1 AND entity_id = ?2",
            rusqlite::params![org.id.to_string(), flow.id.to_string()],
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
        .expect("reads the audit");
    assert_eq!(action, ACTION_PUBLISH);
    assert_eq!(action, "flow_publish");
    assert_eq!(entity, "flow");
    assert_eq!(actor_kind, "admin_token");
    assert_eq!(actor_id.as_deref(), Some("tok_1"));
    for expected_value in [
        "\"source_sha256\":\"0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6\"",
        "\"revisao\":1",
        "\"schema_version\":1",
    ] {
        assert!(
            detail.contains(expected_value),
            "the audit detail has `{expected_value}`: {detail}"
        );
    }
    assert!(
        detail.contains(&format!("\"revision_id\":\"{}\"", revision.id)),
        "the detail points to the published revision: {detail}"
    );
}

#[test]
fn two_publications_with_same_expected_version_only_one_wins() {
    let scenario = Scenario::new("corrida");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    let first = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("the first one wins");
    assert_eq!(first.number, 1);

    let error = scenario
        .publish(&org, &flow, 1, SOURCE_2, IR_2)
        .expect_err("the second one loses");
    assert!(
        matches!(
            error,
            StoreError::Domain(DomainError::VersionConflict {
                entity: "flow",
                expected: 1,
                current: 2,
                ..
            })
        ),
        "expected version conflict in flow, got {error:?}"
    );

    let conn = scenario.connection();
    assert_eq!(
        scenario.revisions(&conn, &org, &flow),
        1,
        "without orphan revision"
    );
    assert_eq!(
        scenario.audits(&conn, &org, &flow),
        1,
        "without audit of the loser"
    );
    let later = scenario.flow_current(&org, &flow);
    assert_eq!(later.current_revision, Some(1));
    assert_eq!(later.version, 2, "the version advanced only once");
    assert_eq!(later.draft_source, SOURCE_1, "the draft is the winner’s");
}

#[test]
fn two_threads_publishing_with_same_version_only_one_wins() {
    let scenario = Scenario::new("corrida-threads");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = Arc::new(
        Store::open_at(
            &scenario.folder.join("harness.db"),
            &scenario.folder.join("rag.db"),
        )
        .expect("opens a second store on the same database"),
    );

    let mut handles = Vec::new();
    for (index, source) in [(1, SOURCE_1), (2, SOURCE_2)] {
        let store = Arc::clone(&store);
        let org_id = org.id;
        let flow_id = flow.id;
        handles.push(std::thread::spawn(move || {
            store
                .revisions()
                .publish_revision(
                    org_id,
                    flow_id,
                    Scenario::publication(1, source, if index == 1 { IR_1 } else { IR_2 }),
                )
                .map(|revision| revision.number)
        }));
    }
    let results: Vec<Result<u64, StoreError>> = handles
        .into_iter()
        .map(|handle| handle.join().expect("the thread finishes"))
        .collect();

    let vencedoras = results.iter().filter(|result| result.is_ok()).count();
    let perdedoras = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                Err(StoreError::Domain(DomainError::VersionConflict { .. }))
            )
        })
        .count();
    assert_eq!(vencedoras, 1, "only one publication wins: {results:?}");
    assert_eq!(perdedoras, 1, "the other one receives 412: {results:?}");

    let conn = scenario.connection();
    assert_eq!(scenario.revisions(&conn, &org, &flow), 1);
    assert_eq!(scenario.audits(&conn, &org, &flow), 1);
}

#[test]
fn revision_one_stays_identical_after_two() {
    let scenario = Scenario::new("imutavel");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let first = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("publishes 1");
    let second = scenario
        .publish(&org, &flow, 2, SOURCE_2, IR_2)
        .expect("publishes 2");

    assert_eq!(first.number, 1);
    assert_eq!(second.number, 2, "the two coexist, numbered in order");
    assert_eq!(second.source, SOURCE_2);
    assert_eq!(second.source_sha256, SHA_2);
    assert_ne!(first.id, second.id);

    let relida = scenario
        .store()
        .revisions()
        .get(org.id, flow.id, 1)
        .expect("reads revision 1");
    assert_eq!(relida, first);
    assert_eq!(relida.source, SOURCE_1);
    assert_eq!(relida.source_sha256, SHA_1);
    assert_eq!(relida.definition_json, IR_1);

    let conn = scenario.connection();
    let (source, sha, ir): (String, String, String) = conn
        .query_row(
            "SELECT source, source_sha256, definition_json FROM flow_revisions
              WHERE org_id = ?1 AND flow_id = ?2 AND number = 1",
            rusqlite::params![org.id.to_string(), flow.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the recorded revision 1");
    assert_eq!(source, SOURCE_1);
    assert_eq!(sha, SHA_1);
    assert_eq!(ir, IR_1);

    let later = scenario.flow_current(&org, &flow);
    assert_eq!(later.current_revision, Some(2), "the current one becomes 2");
    assert_eq!(later.version, 3);
}

#[test]
fn changing_or_deleting_published_revision_is_refused_by_database() {
    let scenario = Scenario::new("protegida");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let revision = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("publishes");
    let conn = scenario.connection();
    let text_id = revision.id.to_string();

    let error = conn
        .execute(
            "UPDATE flow_revisions SET source = 'something else' WHERE id = ?1",
            rusqlite::params![text_id],
        )
        .expect_err("the trigger refuses changing a published revision");
    assert!(
        format!("{error}").contains("tr_flow_revisions_without_update")
            || format!("{error}").contains("immutable"),
        "the error comes from the immutability trigger: {error}"
    );

    let error = conn
        .execute(
            "DELETE FROM flow_revisions WHERE id = ?1",
            rusqlite::params![text_id],
        )
        .expect_err("the trigger refuses deleting a published revision");
    assert!(
        format!("{error}").contains("tr_flow_revisions_without_delete")
            || format!("{error}").contains("immutable"),
        "the error comes from the immutability trigger: {error}"
    );

    let relida = scenario
        .store()
        .revisions()
        .get(org.id, flow.id, 1)
        .expect("the revision is still there");
    assert_eq!(relida, revision);

    conn.execute_batch(
        "DROP TRIGGER tr_flow_revisions_without_update;
         DROP TRIGGER tr_flow_revisions_without_delete;",
    )
    .expect("drops the triggers");
    let changed = conn
        .execute(
            "UPDATE flow_revisions SET source = 'something else' WHERE id = ?1",
            rusqlite::params![revision.id.to_string()],
        )
        .expect("without the trigger, the change goes through");
    assert_eq!(changed, 1);
}

#[test]
fn failure_after_audit_leaves_no_revision_nor_audit() {
    let scenario = Scenario::new("atomica");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    {
        let conn = scenario.connection();
        conn.execute_batch(
            "CREATE TRIGGER injected_failure BEFORE INSERT ON flow_revisions
             BEGIN SELECT RAISE(ABORT, 'injected failure in the test'); END;",
        )
        .expect("creates the failure trigger");
    }

    let error = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect_err("the publication fails in the middle");
    assert!(
        format!("{error}").contains("injected failure"),
        "the trigger error appears: {error}"
    );

    let conn = scenario.connection();
    conn.execute_batch("DROP TRIGGER injected_failure;")
        .expect("removes the trigger");

    assert_eq!(
        scenario.revisions(&conn, &org, &flow),
        0,
        "without revision"
    );
    assert_eq!(scenario.audits(&conn, &org, &flow), 0, "without audit");
    let later = scenario.flow_current(&org, &flow);
    assert_eq!(
        later.current_revision, None,
        "the current revision remains null"
    );
    assert_eq!(later.version, 1, "the version did not advance");
    assert_eq!(
        later.draft_source, "draft still invalid",
        "the draft was not swapped"
    );

    let revision = scenario
        .publish(&org, &flow, 1, SOURCE_1, IR_1)
        .expect("after the failure, it publishes");
    assert_eq!(revision.number, 1);
}

#[test]
fn ir_without_schema_version_is_refused_without_writing_anything() {
    let scenario = Scenario::new("without-schema");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    let mut without_version = Scenario::publication(1, SOURCE_1, IR_1);
    without_version.schema_version = None;
    let error = scenario
        .store()
        .revisions()
        .publish_revision(org.id, flow.id, without_version)
        .expect_err("without schema_version it does not publish");
    assert!(
        matches!(
            error,
            StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                ..
            })
        ),
        "expected schema_version validation, got {error:?}"
    );

    let mut version_zero = Scenario::publication(1, SOURCE_1, IR_1);
    version_zero.schema_version = Some(0);
    let error = scenario
        .store()
        .revisions()
        .publish_revision(org.id, flow.id, version_zero)
        .expect_err("schema_version zero does not publish");
    assert!(
        matches!(
            error,
            StoreError::Domain(DomainError::Validation {
                field: "schema_version",
                ..
            })
        ),
        "expected schema_version validation, got {error:?}"
    );

    let conn = scenario.connection();
    assert_eq!(scenario.revisions(&conn, &org, &flow), 0);
    assert_eq!(scenario.audits(&conn, &org, &flow), 0);
    assert_eq!(scenario.flow_current(&org, &flow).version, 1);
}

#[test]
fn incoherent_ir_empty_source_and_unknown_actor_are_refused() {
    let scenario = Scenario::new("refusals");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    fn cases() -> Vec<(&'static str, &'static str, RevisionPublication)> {
        let mut ir_torta = Scenario::publication(1, SOURCE_1, IR_1);
        ir_torta.definition_json = "broken ir".to_owned();
        let mut ir_of_other_version = Scenario::publication(1, SOURCE_1, IR_1);
        ir_of_other_version.definition_json = "{\"schema_version\":2}".to_owned();
        let mut without_text = Scenario::publication(1, SOURCE_1, IR_1);
        without_text.source = "   ".to_owned();
        let mut actor_unknown = Scenario::publication(1, SOURCE_1, IR_1);
        actor_unknown.actor_kind = "robot".to_owned();
        let mut resolutions_that_are_not_objects = Scenario::publication(1, SOURCE_1, IR_1);
        resolutions_that_are_not_objects.resolutions_json = "[1, 2]".to_owned();
        vec![
            ("IR that is not JSON", "definition_json", ir_torta),
            (
                "IR declaring another schema version",
                "schema_version",
                ir_of_other_version,
            ),
            ("blank text", "source", without_text),
            ("actor outside the vocabulary", "actor_kind", actor_unknown),
            (
                "resolutions that are not an object",
                "resolutions_json",
                resolutions_that_are_not_objects,
            ),
        ]
    }

    for (label, field, publication) in cases() {
        let error = scenario
            .store()
            .revisions()
            .publish_revision(org.id, flow.id, publication)
            .expect_err("the publication should be refused");
        match error {
            StoreError::Domain(DomainError::Validation {
                field: named,
                reason,
            }) => {
                assert_eq!(named, field, "field refused in `{label}`");
                assert!(!reason.is_empty(), "`{label}` states the reason");
                if field == "actor_kind" {
                    assert!(
                        reason.contains("admin_token"),
                        "the actor refusal lists the vocabulary: {reason}"
                    );
                }
            }
            another => panic!("`{label}` should be validation of `{field}`, got {another:?}"),
        }
    }

    let conn = scenario.connection();
    assert_eq!(scenario.revisions(&conn, &org, &flow), 0);
    assert_eq!(scenario.audits(&conn, &org, &flow), 0);
    assert_eq!(scenario.flow_current(&org, &flow).version, 1);
}

#[test]
fn empty_resolutions_become_empty_object() {
    let scenario = Scenario::new("resolutions");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    let mut publication = Scenario::publication(1, SOURCE_1, IR_1);
    publication.resolutions_json = "  ".to_owned();
    let revision = scenario
        .store()
        .revisions()
        .publish_revision(org.id, flow.id, publication)
        .expect("publishes");
    assert_eq!(revision.resolutions_json, "{}");
}

#[test]
fn reads_revision_by_number_current_and_list() {
    let scenario = Scenario::new("reading");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    assert_eq!(
        scenario
            .store()
            .revisions()
            .current(org.id, flow.id)
            .expect("query"),
        None
    );
    assert!(
        scenario
            .store()
            .revisions()
            .list(org.id, flow.id, None, 10)
            .expect("list")
            .is_empty()
    );

    let first = scenario.publish(&org, &flow, 1, SOURCE_1, IR_1).expect("1");
    let second = scenario.publish(&org, &flow, 2, SOURCE_2, IR_2).expect("2");

    assert_eq!(
        scenario
            .store()
            .revisions()
            .get(org.id, flow.id, 1)
            .expect("by number"),
        first
    );
    assert_eq!(
        scenario
            .store()
            .revisions()
            .current(org.id, flow.id)
            .expect("current")
            .expect("has current"),
        second
    );
    let error = scenario
        .store()
        .revisions()
        .get(org.id, flow.id, 9)
        .expect_err("9 does not exist");
    assert!(
        matches!(
            error,
            StoreError::Domain(DomainError::NotFound {
                entity: "flow revision",
                ..
            })
        ),
        "expected not found, got {error:?}"
    );

    let every = scenario
        .store()
        .revisions()
        .list(org.id, flow.id, None, 10)
        .expect("list");
    assert_eq!(every, vec![first.clone(), second.clone()]);
    let after_first = scenario
        .store()
        .revisions()
        .list(org.id, flow.id, Some(1), 10)
        .expect("list with cursor");
    assert_eq!(after_first, vec![second]);
}

#[test]
fn flow_from_other_org_is_neither_read_nor_published() {
    let scenario = Scenario::new("org");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let flow = scenario.flow(&org_a, "schedule_visit");
    scenario
        .publish(&org_a, &flow, 1, SOURCE_1, IR_1)
        .expect("1");

    let error = scenario
        .publish(&org_b, &flow, 2, SOURCE_2, IR_2)
        .expect_err("publishing in another org is refused");
    assert!(error.is_not_found(), "expected not found: {error:?}");

    for error in [
        scenario
            .store()
            .revisions()
            .get(org_b.id, flow.id, 1)
            .expect_err("get in another org"),
        scenario
            .store()
            .revisions()
            .current(org_b.id, flow.id)
            .expect_err("current in another org"),
        scenario
            .store()
            .revisions()
            .list(org_b.id, flow.id, None, 10)
            .expect_err("list in another org"),
    ] {
        match error {
            StoreError::Domain(DomainError::NotFound { entity, .. }) => {
                assert_eq!(entity, "flow", "the refusal is of the flow");
            }
            another => panic!("expected flow not found, got {another:?}"),
        }
    }

    let conn = scenario.connection();
    assert_eq!(scenario.revisions(&conn, &org_a, &flow), 1);
    assert_eq!(
        scenario.flow_current(&org_a, &flow).current_revision,
        Some(1)
    );
}
