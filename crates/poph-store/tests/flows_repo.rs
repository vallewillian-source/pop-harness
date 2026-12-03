use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    Agent, CAP_FLOWS_BY_AGENT, Conversation, FlowChange, FlowFilter, Flow, NewAgent, NewConversation,
    NewFlow, NewOrg, Org, Page, REASON_EXCLUSION_FLOW, Status, Store, StoreError,
};
use poph_types::{AgentId, DomainError, EventActor, FlowId, OrgId, RecordEventKind, RecordId};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-flows-{label}-{}-{n}", std::process::id()));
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

    fn flow(&self, org: &Org, slug: &str) -> Flow {
        self.store()
            .flows()
            .create(
                org.id,
                NewFlow {
                    slug: slug.to_owned(),
                    name: format!("Flow {slug}"),
                    description: String::new(),
                    draft_source: String::new(),
                },
            )
            .expect("creates the flow")
    }

    fn agent_version(&self, org: &Org, agent: &Agent) -> u64 {
        self.store()
            .agents()
            .get(org.id, agent.id)
            .expect("reads the agent")
            .version
    }

    fn conversation(&self, org: &Org, agent: &Agent) -> Conversation {
        self.store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "console".to_owned(),
                    external_peer: Some("client-1".to_owned()),
                    target_department: None,
                },
            )
            .expect("opens the conversation")
    }

    fn execution_active(&self, org: OrgId, case: RecordId, flow: FlowId) -> String {
        let execution = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        self.connection()
            .execute(
                "INSERT INTO flow_executions
                    (id, org_id, case_id, flow_id, revision_id, status, current_node, started_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'ativa', 'start', 1)",
                rusqlite::params![
                    execution,
                    org.to_string(),
                    case.to_string(),
                    flow.to_string(),
                    revision
                ],
            )
            .expect("active execution");
        execution
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn domain<T: std::fmt::Debug>(resultado: Result<T, StoreError>) -> DomainError {
    match resultado {
        Err(StoreError::Domain(error)) => error,
        another => panic!("expected domain error, got {another:?}"),
    }
}

#[test]
fn flow_crud_with_listing_filter_and_cursor() {
    let scenario = Scenario::new("crud");
    let org = scenario.org("a");
    let store = scenario.store();

    let first_value = scenario.flow(&org, "schedule_visit");
    assert_eq!(first_value.status, Status::Active);
    assert_eq!(first_value.current_revision, None);
    assert_eq!(first_value.version, 1);

    let obtained = store.flows().get(org.id, first_value.id).expect("gets");
    assert_eq!(obtained, first_value);
    let by_slug = store
        .flows()
        .by_slug(org.id, "schedule_visit")
        .expect("by slug");
    assert_eq!(by_slug, Some(first_value.clone()));
    assert_eq!(
        store
            .flows()
            .by_slug(org.id, "does_not_exist")
            .expect("by slug"),
        None
    );

    let second_value = scenario.flow(&org, "triage_support");
    scenario.flow(&org, "confirm_delivery");
    store
        .flows()
        .update(
            org.id,
            second_value.id,
            1,
            FlowChange {
                status: Some(Status::Inactive),
                ..FlowChange::default()
            },
        )
        .expect("desativa");

    let active_rows = store
        .flows()
        .list(
            org.id,
            &FlowFilter {
                status: Some(Status::Active),
            },
            Page::default(),
        )
        .expect("lists active");
    assert_eq!(active_rows.len(), 2);
    assert!(active_rows.iter().all(|flow| flow.status == Status::Active));

    let all_rows = store
        .flows()
        .list(org.id, &FlowFilter::default(), Page::default())
        .expect("lists all");
    assert_eq!(all_rows.len(), 3);

    let page_1 = store
        .flows()
        .list(org.id, &FlowFilter::default(), Page::with_limit(2))
        .expect("page 1");
    assert_eq!(page_1.len(), 2);
    let after: uuid::Uuid = page_1[1].id.to_string().parse().expect("uuid");
    let page_2 = store
        .flows()
        .list(
            org.id,
            &FlowFilter::default(),
            Page {
                after: Some(after),
                limit: 2,
            },
        )
        .expect("page 2");
    assert_eq!(page_2.len(), 1);
    assert_eq!(page_2[0].id, all_rows[2].id);
}

#[test]
fn update_uses_if_match_and_refuses_old_version() {
    let scenario = Scenario::new("if-match");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();

    let updated = store
        .flows()
        .update(
            org.id,
            flow.id,
            1,
            FlowChange {
                name: Some("Technical visit".to_owned()),
                draft_source: Some("flow(id = \"schedule_visit\")".to_owned()),
                ..FlowChange::default()
            },
        )
        .expect("with the right version it updates");
    assert_eq!(updated.version, 2);
    assert_eq!(updated.name, "Technical visit");
    assert_eq!(updated.draft_source, "flow(id = \"schedule_visit\")");

    let error = domain(store.flows().update(
        org.id,
        flow.id,
        1,
        FlowChange {
            name: Some("Another name".to_owned()),
            ..FlowChange::default()
        },
    ));
    assert!(
        matches!(
            error,
            DomainError::VersionConflict {
                expected: 1,
                current: 2,
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
    let later = store.flows().get(org.id, flow.id).expect("gets");
    assert_eq!(
        later.name, "Technical visit",
        "the refused write did not record"
    );
    assert_eq!(later.version, 2);
}

#[test]
fn archived_situation_is_refused_in_flow() {
    let scenario = Scenario::new("archived");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");

    let error = domain(scenario.store().flows().update(
        org.id,
        flow.id,
        1,
        FlowChange {
            status: Some(Status::Archived),
            ..FlowChange::default()
        },
    ));
    assert!(
        matches!(
            &error,
            DomainError::Validation {
                field: "status",
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn repeated_slug_is_refused_in_org_and_accepted_in_another() {
    let scenario = Scenario::new("slug");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    scenario.flow(&org_a, "schedule_visit");

    let error = domain(scenario.store().flows().create(
        org_a.id,
        NewFlow {
            slug: "schedule_visit".to_owned(),
            name: "Repeated".to_owned(),
            ..NewFlow::default()
        },
    ));
    assert!(
        matches!(&error, DomainError::Validation { field: "slug", .. }),
        "unexpected error: {error:?}"
    );

    let another = scenario.flow(&org_b, "schedule_visit");
    assert_eq!(another.org_id, org_b.id);
}

#[test]
fn slug_outside_language_format_is_refused() {
    let scenario = Scenario::new("format");
    let org = scenario.org("a");
    for slug in [
        "",
        "a",
        "Schedule",
        "1visit",
        "schedule-visit",
        "schedule visit",
    ] {
        let error = domain(scenario.store().flows().create(
            org.id,
            NewFlow {
                slug: slug.to_owned(),
                name: "Name".to_owned(),
                ..NewFlow::default()
            },
        ));
        assert!(
            matches!(&error, DomainError::Validation { field: "slug", .. }),
            "slug `{slug}` should be refused, got {error:?}"
        );
    }
}

#[test]
fn deleting_without_active_execution_returns_zero_and_takes_permission() {
    let scenario = Scenario::new("delete-simple");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();
    store
        .flows()
        .release(org.id, agent.id, flow.id)
        .expect("releases");

    let active_list = store
        .flows()
        .delete(org.id, flow.id, false)
        .expect("deletes without active execution");
    assert_eq!(active_list, 0);
    assert!(matches!(
        domain(store.flows().get(org.id, flow.id)),
        DomainError::NotFound { entity: "flow", .. }
    ));
    assert!(
        store
            .flows()
            .list_from_agent(org.id, agent.id)
            .expect("list")
            .is_empty(),
        "the permission of the deleted flow must go with it"
    );
    assert!(
        store.agents().get(org.id, agent.id).is_ok(),
        "deleting a flow does not delete the agent"
    );
}

#[test]
fn deleting_with_active_execution_requires_force_and_abandons_keeping_history() {
    let scenario = Scenario::new("delete-active");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();
    store
        .flows()
        .release(org.id, agent.id, flow.id)
        .expect("releases");
    let conversation = scenario.conversation(&org, &agent);
    let case = store
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("the conversation has a case")
        .id;
    let execution = scenario.execution_active(org.id, case, flow.id);

    let error = domain(store.flows().delete(org.id, flow.id, false));
    assert!(
        matches!(&error, DomainError::Conflict { entity: "flow", reason, .. } if reason.contains("1 active case execution")),
        "unexpected error: {error:?}"
    );
    store
        .flows()
        .get(org.id, flow.id)
        .expect("the flow still exists after the refusal");
    let situation_before: String = scenario
        .connection()
        .query_row(
            "SELECT status FROM flow_executions WHERE id = ?1",
            [&execution],
            |row| row.get(0),
        )
        .expect("reads the execution");
    assert_eq!(situation_before, "ativa");

    let active_list = store
        .flows()
        .delete(org.id, flow.id, true)
        .expect("deletes with force");
    assert_eq!(
        active_list, 1,
        "returns how many active executions there were"
    );
    assert!(matches!(
        domain(store.flows().get(org.id, flow.id)),
        DomainError::NotFound { .. }
    ));

    let conn = scenario.connection();
    let (status, reason, finalised): (String, Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT status, end_reason, completed_at FROM flow_executions WHERE id = ?1",
            [&execution],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the execution remains in the database: it is interaction history");
    assert_eq!(status, "abandonada");
    assert_eq!(reason.as_deref(), Some(REASON_EXCLUSION_FLOW));
    assert!(finalised.is_some(), "a closed execution has an end instant");

    store.cases().get(org.id, case).expect("the case remains");
    let events = store
        .cases()
        .events(org.id, case, None, 100)
        .expect("events");
    let abandono = events
        .iter()
        .find(|event| event.tipo == RecordEventKind::ExecutionAbandoned)
        .expect("the abandonment enters the case timeline");
    assert_eq!(abandono.actor_kind, EventActor::System);
    assert_eq!(
        abandono.execution_id.map(|id| id.to_string()),
        Some(execution.clone())
    );
    assert!(abandono.payload_json.contains(REASON_EXCLUSION_FLOW));

    assert!(
        store
            .flows()
            .list_from_agent(org.id, agent.id)
            .expect("list")
            .is_empty()
    );
}

#[test]
fn deleting_missing_flow_or_from_other_org_is_not_found() {
    let scenario = Scenario::new("delete-missing");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let flow_b = scenario.flow(&org_b, "schedule_visit");

    let error = domain(scenario.store().flows().delete(org_a.id, flow_b.id, true));
    assert!(matches!(
        error,
        DomainError::NotFound { entity: "flow", .. }
    ));
    scenario
        .store()
        .flows()
        .get(org_b.id, flow_b.id)
        .expect("intacto");
}

#[test]
fn flow_cap_per_agent_refuses_21st_and_repeating_does_not_count() {
    let scenario = Scenario::new("cap");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let store = scenario.store();
    let flows: Vec<Flow> = (0..21)
        .map(|n| scenario.flow(&org, &format!("flow_{n:02}")))
        .collect();

    for flow in &flows[..20] {
        store
            .flows()
            .release(org.id, agent.id, flow.id)
            .expect("up to the 20th releases");
    }
    store
        .flows()
        .release(org.id, agent.id, flows[0].id)
        .expect("repeating does not count again");
    assert_eq!(
        store
            .flows()
            .list_from_agent(org.id, agent.id)
            .expect("list")
            .len(),
        20
    );

    let error = domain(store.flows().release(org.id, agent.id, flows[20].id));
    assert_eq!(
        error,
        DomainError::FlowLimitPerAgent {
            agent_id: agent.id.to_string(),
            limit: CAP_FLOWS_BY_AGENT,
            requested: 21,
        }
    );
    assert_eq!(error.api_code(), "max_flows_per_agent");
    assert_eq!(error.http_status(), 409);
    assert_eq!(
        store
            .flows()
            .list_from_agent(org.id, agent.id)
            .expect("list")
            .len(),
        20,
        "the 21st did not enter"
    );
}

#[test]
fn replacing_list_with_21_is_refused_and_keeps_old_list() {
    let scenario = Scenario::new("cap-batch");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let store = scenario.store();
    let old = scenario.flow(&org, "flow_old");
    store
        .flows()
        .release(org.id, agent.id, old.id)
        .expect("releases the old one");
    let new_rows: Vec<FlowId> = (0..21)
        .map(|n| scenario.flow(&org, &format!("flow_{n:02}")).id)
        .collect();
    let version = scenario.agent_version(&org, &agent);

    let error = domain(
        store
            .flows()
            .replace_list(org.id, agent.id, version, &new_rows),
    );
    assert!(
        matches!(
            error,
            DomainError::FlowLimitPerAgent {
                limit: 20,
                requested: 21,
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
    let list = store
        .flows()
        .list_from_agent(org.id, agent.id)
        .expect("list");
    assert_eq!(list.len(), 1, "the old list remains whole");
    assert_eq!(list[0].id, old.id);
    assert_eq!(
        scenario.agent_version(&org, &agent),
        version,
        "version did not advance"
    );
}

#[test]
fn replacing_list_is_atomic_and_respects_agent_if_match() {
    let scenario = Scenario::new("substituir");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let store = scenario.store();
    let a = scenario.flow(&org, "flow_a");
    let b = scenario.flow(&org, "flow_b");
    let c = scenario.flow(&org, "flow_c");

    let v1 = scenario.agent_version(&org, &agent);
    store
        .flows()
        .replace_list(org.id, agent.id, v1, &[a.id, b.id, a.id])
        .expect("swaps the list");
    let v2 = scenario.agent_version(&org, &agent);
    assert_eq!(
        v2,
        v1 + 1,
        "changing the permission advances the agent version"
    );
    let list: Vec<FlowId> = store
        .flows()
        .list_from_agent(org.id, agent.id)
        .expect("list")
        .into_iter()
        .map(|flow| flow.id)
        .collect();
    assert_eq!(list.len(), 2);
    assert!(list.contains(&a.id) && list.contains(&b.id));

    store
        .flows()
        .replace_list(org.id, agent.id, v2, &[a.id, b.id])
        .expect("same list again");
    let v3 = scenario.agent_version(&org, &agent);

    let error = domain(store.flows().replace_list(org.id, agent.id, v1, &[c.id]));
    assert!(
        matches!(error, DomainError::VersionConflict { .. }),
        "unexpected error: {error:?}"
    );
    assert_eq!(scenario.agent_version(&org, &agent), v3);
    assert_eq!(
        store
            .flows()
            .list_from_agent(org.id, agent.id)
            .expect("list")
            .len(),
        2
    );
}

#[test]
fn release_and_revoke_advance_agent_version_and_revoke_is_idempotent() {
    let scenario = Scenario::new("agent-version");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();
    let v0 = scenario.agent_version(&org, &agent);

    store
        .flows()
        .release(org.id, agent.id, flow.id)
        .expect("releases");
    let v1 = scenario.agent_version(&org, &agent);
    assert_eq!(v1, v0 + 1);

    store
        .flows()
        .revoke(org.id, agent.id, flow.id)
        .expect("revokes");
    let v2 = scenario.agent_version(&org, &agent);
    assert_eq!(v2, v1 + 1);

    store
        .flows()
        .revoke(org.id, agent.id, flow.id)
        .expect("revoking again does not fail");
    assert_eq!(scenario.agent_version(&org, &agent), v2);
}

#[test]
fn listing_agents_of_flow_returns_who_has_permission() {
    let scenario = Scenario::new("flow-agents");
    let org = scenario.org("a");
    let agent_1 = scenario.agent(&org, "um");
    let agent_2 = scenario.agent(&org, "two");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();
    store
        .flows()
        .release(org.id, agent_1.id, flow.id)
        .expect("releases 1");
    store
        .flows()
        .release(org.id, agent_2.id, flow.id)
        .expect("releases 2");

    let mut who: Vec<AgentId> = store
        .flows()
        .list_agents_of_flow(org.id, flow.id)
        .expect("list");
    who.sort();
    let mut expected_values = vec![agent_1.id, agent_2.id];
    expected_values.sort();
    assert_eq!(who, expected_values);
}

#[test]
fn permission_with_flow_or_agent_of_other_org_is_refused() {
    let scenario = Scenario::new("wrong-org");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");
    let agent_b = scenario.agent(&org_b, "b");
    let flow_a = scenario.flow(&org_a, "flow_a");
    let flow_b = scenario.flow(&org_b, "flow_b");
    let store = scenario.store();

    let error = domain(store.flows().release(org_a.id, agent_a.id, flow_b.id));
    assert!(
        matches!(&error, DomainError::NotFound { entity: "flow", .. }),
        "unexpected error: {error:?}"
    );
    let error = domain(store.flows().release(org_a.id, agent_b.id, flow_a.id));
    assert!(
        matches!(
            &error,
            DomainError::NotFound {
                entity: "agent",
                ..
            }
        ),
        "unexpected error: {error:?}"
    );
    let error = domain(
        store
            .flows()
            .release(org_a.id, agent_a.id, FlowId::generate()),
    );
    assert!(matches!(
        error,
        DomainError::NotFound { entity: "flow", .. }
    ));

    store
        .flows()
        .release(org_a.id, agent_a.id, flow_a.id)
        .expect("releases its own");
    let version = scenario.agent_version(&org_a, &agent_a);
    let error = domain(
        store
            .flows()
            .replace_list(org_a.id, agent_a.id, version, &[flow_b.id]),
    );
    assert!(matches!(
        &error,
        DomainError::NotFound { entity: "flow", .. }
    ));
    let list = store
        .flows()
        .list_from_agent(org_a.id, agent_a.id)
        .expect("list");
    assert_eq!(list.len(), 1, "the old list was not deleted");
    assert_eq!(list[0].id, flow_a.id);
    assert_eq!(
        scenario.agent_version(&org_a, &agent_a),
        version,
        "the agent version also did not advance"
    );

    let error = domain(store.flows().list_agents_of_flow(org_a.id, flow_b.id));
    assert!(matches!(error, DomainError::NotFound { .. }));
}

#[test]
fn deleting_agent_removes_only_permission() {
    let scenario = Scenario::new("delete-agent");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let flow = scenario.flow(&org, "schedule_visit");
    let store = scenario.store();
    store
        .flows()
        .release(org.id, agent.id, flow.id)
        .expect("releases");

    scenario
        .connection()
        .execute(
            "DELETE FROM agents WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.id.to_string(), agent.id.to_string()],
        )
        .expect("deletes the agent");

    let ainda = store
        .flows()
        .get(org.id, flow.id)
        .expect("the flow still exists");
    assert_eq!(ainda.id, flow.id);
    let permissions: i64 = scenario
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM agent_flows WHERE org_id = ?1 AND agent_id = ?2",
            rusqlite::params![org.id.to_string(), agent.id.to_string()],
            |row| row.get(0),
        )
        .expect("counts");
    assert_eq!(permissions, 0, "deleting the agent takes the permission");
}

#[test]
fn deleting_flow_takes_revisions_with_it() {
    let scenario = Scenario::new("cascade-revision");
    let org = scenario.org("a");
    let flow = scenario.flow(&org, "schedule_visit");
    let conn = scenario.connection();
    conn.execute(
        "INSERT INTO flow_revisions
            (id, org_id, flow_id, number, fonte, source_sha256, definition_json, published_at,
             published_by)
         VALUES (?1, ?2, ?3, 1, 'flow(id = \"schedule_visit\")', 'sha', '{}', 1, 'cli')",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            org.id.to_string(),
            flow.id.to_string()
        ],
    )
    .expect("revision");

    scenario
        .store()
        .flows()
        .delete(org.id, flow.id, false)
        .expect("deletes: the revision goes with the flow");
    let restantes: i64 = conn
        .query_row("SELECT COUNT(*) FROM flow_revisions", [], |row| row.get(0))
        .expect("counts");
    assert_eq!(restantes, 0);
}
