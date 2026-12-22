use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, AgentChange, Case, Conversation, ConversationAssignment,
    ConversationStatus, Department, DepartmentChange, IntegrationAgentChange, IntegrationChange,
    IntegrationOwner, NewAgent, NewChannelInboxItem, NewConversation, NewDepartment,
    NewDeviceMessage, NewOrg, Org, Page, Received, Status, Store, StoreError, TransitionOutcome,
};
use poph_types::{AgentId, ConversationId, DepartmentId, DomainError, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

const NOW: i64 = 1_700_000_000_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    now: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-integration-agent-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(NOW));
        let clock = Arc::clone(&now);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || clock.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            now,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn advance(&self) -> i64 {
        self.now.fetch_add(1_000, Ordering::SeqCst) + 1_000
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

    fn inactive_agent(&self, org: &Org, slug: &str) -> Agent {
        let agent = self.agent(org, slug);
        self.store()
            .agents()
            .update(
                org.id,
                agent.id,
                agent.version,
                AgentChange {
                    status: Some(Status::Inactive),
                    ..AgentChange::default()
                },
            )
            .expect("deactivates the agent")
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

    fn archived_department(&self, org: &Org, name: &str) -> Department {
        let department = self.department(org, name);
        self.store()
            .departments()
            .update(
                org.id,
                department.id,
                department.version,
                DepartmentChange {
                    status: Some(Status::Archived),
                    ..DepartmentChange::default()
                },
            )
            .expect("archives the department")
    }

    fn with_assistant(&self, org: OrgId, agent: AgentId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the integration")
    }

    fn without_assistant(&self, org: OrgId, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the integration without an assistant")
    }

    fn conversation(
        &self,
        org: OrgId,
        agent: AgentId,
        integration: IntegrationId,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store()
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn take_over(&self, org: OrgId, id: ConversationId, actor: &str) {
        self.store()
            .conversations()
            .takeover_audited(org, id, actor.to_owned())
            .expect("takes over the conversation");
    }

    fn assign(&self, org: OrgId, id: ConversationId, actor: &str) {
        self.store()
            .conversations()
            .assign_audited(org, id, Some(actor.to_owned()), "user:manager".to_owned())
            .expect("assigns the conversation");
    }

    fn close(&self, org: OrgId, id: ConversationId) {
        let current = self
            .store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation");
        self.advance();
        self.store()
            .conversations()
            .close_audited(org, id, current.version, "token-close".to_owned())
            .expect("closes the conversation");
    }

    fn change(
        &self,
        org: OrgId,
        integration: IntegrationId,
        target: Option<AgentId>,
        department: Option<DepartmentId>,
        expected_version: u64,
    ) -> TransitionOutcome<AdminIntegration> {
        self.change_with_configuration(org, integration, target, department, None, expected_version)
    }

    fn change_with_configuration(
        &self,
        org: OrgId,
        integration: IntegrationId,
        target: Option<AgentId>,
        department: Option<DepartmentId>,
        configuration: Option<&Value>,
        expected_version: u64,
    ) -> TransitionOutcome<AdminIntegration> {
        self.store().change_integration_agent(
            org,
            integration,
            IntegrationAgentChange {
                target,
                owner_target: None,
                department,
                expected_version,
                require_disconnected: false,
                status: None,
                configuration,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn snapshot(&self, org: OrgId, id: ConversationId) -> Snapshot {
        let conversation = self
            .store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation");
        let assignment = self
            .store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row");
        let case = self
            .store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case");
        let updated = self
            .store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the events")
            .into_iter()
            .filter(|event| {
                event.conversation_id == Some(id) && event.kind == "conversation.updated"
            })
            .count();
        Snapshot {
            conversation,
            assignment,
            case,
            updated,
        }
    }

    fn agent_change_audits(&self, org: OrgId, id: IntegrationId) -> Vec<poph_store::AuditEntry> {
        self.store()
            .audit()
            .list(org, Page::with_limit(200))
            .expect("lists the audit")
            .into_iter()
            .filter(|entry| {
                entry.action == "integration_agent_changed"
                    && entry.entity == "integration"
                    && entry.entity_id.as_deref() == Some(id.to_string().as_str())
            })
            .collect()
    }

    fn owner_change_audits(&self, org: OrgId, id: IntegrationId) -> Vec<poph_store::AuditEntry> {
        self.store()
            .audit()
            .list(org, Page::with_limit(200))
            .expect("lists the audit")
            .into_iter()
            .filter(|entry| {
                entry.action == "integration.owner_changed"
                    && entry.entity == "integration"
                    && entry.entity_id.as_deref() == Some(id.to_string().as_str())
            })
            .collect()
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
            .expect("creates the member integration")
    }

    fn change_owner(
        &self,
        org: OrgId,
        integration: IntegrationId,
        owner: IntegrationOwner,
        department: Option<DepartmentId>,
        expected_version: u64,
    ) -> TransitionOutcome<AdminIntegration> {
        let (target, owner_target) = match &owner {
            IntegrationOwner::Agent(agent) => (Some(*agent), None),
            IntegrationOwner::Member(_) | IntegrationOwner::None => (None, Some(owner)),
        };
        self.store().change_integration_agent(
            org,
            integration,
            IntegrationAgentChange {
                target,
                owner_target,
                department,
                expected_version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
    }

    fn transfer_to_queue(&self, org: OrgId, id: ConversationId) {
        self.store()
            .conversations()
            .transfer(
                org,
                id,
                None,
                Some("user:system".to_owned()),
                "{}".to_owned(),
            )
            .expect("transfers the conversation");
    }

    fn event_count(&self, org: OrgId, id: ConversationId, kind: &str) -> usize {
        self.store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(id) && event.kind == kind)
            .count()
    }

    fn integration_events(&self, org: OrgId, id: IntegrationId) -> Vec<poph_store::OrgEvent> {
        self.store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the events")
            .into_iter()
            .filter(|event| {
                event.conversation_id.is_none()
                    && event.kind == "integration.updated"
                    && event.payload.contains(&id.to_string())
            })
            .collect()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        self.store = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    conversation: Conversation,
    assignment: ConversationAssignment,
    case: Option<Case>,
    updated: usize,
}

fn id_of(item: &AdminIntegration) -> IntegrationId {
    item.id.parse().expect("integration id")
}

fn assert_agent_validation<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, what: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            assert_eq!(field, "agent_id", "{what}: {reason}");
            assert!(!reason.trim().is_empty(), "{what}: empty reason");
        }
        other => panic!("{what}: expected agent validation, got {other:?}"),
    }
}

fn assert_department_validation<T: std::fmt::Debug>(outcome: TransitionOutcome<T>, what: &str) {
    match outcome {
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            assert_eq!(field, "department_id", "{what}: {reason}");
            assert!(!reason.trim().is_empty(), "{what}: empty reason");
        }
        other => panic!("{what}: expected department validation, got {other:?}"),
    }
}

#[test]
fn assistant_to_assistant_repoints_open_transferred_and_case() {
    let scenario = Scenario::new("a-to-b");
    let org = scenario.org("a-to-b");
    let first = scenario.agent(&org, "first");
    let second = scenario.agent(&org, "second");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-a",
        "phone": "55219990000",
    });
    let integration = scenario.with_assistant(org.id, first.id, configuration.clone());
    let integration_id = id_of(&integration);
    let other_integration = scenario.with_assistant(org.id, first.id, json!({}));
    let other_id = id_of(&other_integration);

    let open = scenario.conversation(org.id, first.id, integration_id, "peer-open", None);
    let transferred = scenario.conversation(
        org.id,
        first.id,
        integration_id,
        "peer-transferred",
        Some(department.id),
    );
    scenario.take_over(org.id, transferred.id, "user:handler");
    let closed = scenario.conversation(org.id, first.id, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);
    let other = scenario.conversation(org.id, first.id, other_id, "peer-other", None);

    let open_before = scenario.snapshot(org.id, open.id);
    let transferred_before = scenario.snapshot(org.id, transferred.id);
    let closed_before = scenario.snapshot(org.id, closed.id);
    let other_before = scenario.snapshot(org.id, other.id);

    let changed = scenario
        .change(
            org.id,
            integration_id,
            Some(second.id),
            None,
            integration.version,
        )
        .expect("changes the assistant to the second agent");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, second.id);
    assert!(changed.has_assistant);
    assert_eq!(changed.configuration, configuration);

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, second.id);
    assert_eq!(open_after.conversation.status, ConversationStatus::Open);
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.assignment, open_before.assignment);
    assert_eq!(open_after.updated, open_before.updated + 1);
    let open_case = open_before.case.expect("open case");
    let open_case_after = open_after.case.expect("open case after");
    assert_eq!(open_case_after.agent_id, second.id);
    assert_eq!(open_case_after.version, open_case.version + 1);

    let transferred_after = scenario.snapshot(org.id, transferred.id);
    assert_eq!(transferred_after.conversation.agent_id, second.id);
    assert_eq!(
        transferred_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        transferred_after.conversation.version,
        transferred_before.conversation.version + 1
    );
    assert_eq!(transferred_after.assignment, transferred_before.assignment);
    assert_eq!(
        transferred_after.conversation.target_department,
        Some(department.id)
    );
    assert_eq!(transferred_after.updated, transferred_before.updated + 1);
    let transferred_case = transferred_before.case.expect("transferred case");
    let transferred_case_after = transferred_after.case.expect("transferred case after");
    assert_eq!(transferred_case_after.agent_id, second.id);
    assert_eq!(transferred_case_after.version, transferred_case.version + 1);
    assert_eq!(transferred_case_after.status, transferred_case.status);

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);
    assert_eq!(closed_after.conversation.agent_id, first.id);
    assert_eq!(closed_after.updated, closed_before.updated);

    assert_eq!(scenario.snapshot(org.id, other.id), other_before);

    let audits = scenario.agent_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let audit = &audits[0];
    assert_eq!(audit.actor_kind, "admin_token");
    assert_eq!(audit.actor_id.as_deref(), Some("token-1"));
    let detail: Value = serde_json::from_str(&audit.detail_json).expect("audit detail");
    assert_eq!(detail["previous_agent_id"], first.id.to_string());
    assert_eq!(detail["agent_id"], second.id.to_string());
    assert!(detail["department_id"].is_null());
    assert_eq!(detail["conversations_changed"], 2);

    let same = scenario
        .change(
            org.id,
            integration_id,
            Some(second.id),
            None,
            changed.version,
        )
        .expect("keeps the same assistant");
    assert_eq!(same.version, changed.version + 1);
    assert_eq!(same.agent_id, second.id);
    assert_eq!(
        scenario.snapshot(org.id, open.id).updated,
        open_after.updated
    );
    assert_eq!(
        scenario.snapshot(org.id, transferred.id).updated,
        transferred_after.updated
    );
    assert_eq!(
        scenario.agent_change_audits(org.id, integration_id).len(),
        2
    );
}

#[test]
fn assistant_to_none_moves_open_to_department_queue_and_keeps_transferred() {
    let scenario = Scenario::new("a-to-none");
    let org = scenario.org("a-to-none");
    let agent = scenario.agent(&org, "attendant");
    let destination = scenario.department(&org, "Support");
    let previous = scenario.department(&org, "Sales");
    let configuration = json!({
        "evolution_instance_name": "line-a",
        "phone": "55219990000",
    });
    let integration = scenario.with_assistant(org.id, agent.id, configuration.clone());
    let integration_id = id_of(&integration);

    let open = scenario.conversation(
        org.id,
        agent.id,
        integration_id,
        "peer-open",
        Some(previous.id),
    );
    scenario.assign(org.id, open.id, "user:attendant");
    let transferred = scenario.conversation(
        org.id,
        agent.id,
        integration_id,
        "peer-transferred",
        Some(previous.id),
    );
    scenario.take_over(org.id, transferred.id, "user:handler");
    let closed = scenario.conversation(org.id, agent.id, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let transferred_before = scenario.snapshot(org.id, transferred.id);
    let closed_before = scenario.snapshot(org.id, closed.id);

    let changed = scenario
        .change(
            org.id,
            integration_id,
            None,
            Some(destination.id),
            integration.version,
        )
        .expect("changes to no assistant");
    let anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, anchor);
    assert!(!changed.has_assistant);
    assert_eq!(
        changed.configuration["department_id"],
        destination.id.to_string()
    );
    assert_eq!(changed.configuration["evolution_instance_name"], "line-a");
    assert_eq!(changed.configuration["phone"], "55219990000");

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, anchor);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.target_department,
        Some(destination.id)
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.assignment.assignee_id, None);
    assert_eq!(open_after.assignment.assigned_at, None);
    assert_eq!(open_after.updated, open_before.updated + 1);
    let open_case = open_before.case.expect("open case");
    let open_case_after = open_after.case.expect("open case after");
    assert_eq!(open_case_after.agent_id, anchor);
    assert_eq!(open_case_after.version, open_case.version + 1);
    assert_eq!(open_case_after.status, open_case.status);

    let transferred_after = scenario.snapshot(org.id, transferred.id);
    assert_eq!(transferred_after.conversation.agent_id, anchor);
    assert_eq!(
        transferred_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        transferred_after.conversation.version,
        transferred_before.conversation.version + 1
    );
    assert_eq!(
        transferred_after.assignment.assignee_id.as_deref(),
        Some("user:handler")
    );
    assert_eq!(
        transferred_after.conversation.target_department,
        Some(previous.id)
    );
    assert_eq!(transferred_after.updated, transferred_before.updated + 1);
    let transferred_case = transferred_before.case.expect("transferred case");
    let transferred_case_after = transferred_after.case.expect("transferred case after");
    assert_eq!(transferred_case_after.agent_id, anchor);
    assert_eq!(transferred_case_after.version, transferred_case.version + 1);

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);
    assert_eq!(closed_after.conversation.agent_id, agent.id);

    let audits = scenario.agent_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("audit detail");
    assert_eq!(detail["previous_agent_id"], agent.id.to_string());
    assert!(detail["agent_id"].is_null());
    assert_eq!(detail["department_id"], destination.id.to_string());
    assert_eq!(detail["conversations_changed"], 2);
}

#[test]
fn none_to_assistant_keeps_states_and_clears_department() {
    let scenario = Scenario::new("none-to-a");
    let org = scenario.org("none-to-a");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-none",
        "department_id": department.id.to_string(),
        "phone": "55219990000",
    });
    let integration = scenario.without_assistant(org.id, configuration);
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;

    let open = scenario.conversation(org.id, anchor, integration_id, "peer-open", None);
    let transferred = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-transferred",
        Some(department.id),
    );
    scenario.take_over(org.id, transferred.id, "user:handler");
    let closed = scenario.conversation(org.id, anchor, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let transferred_before = scenario.snapshot(org.id, transferred.id);
    let closed_before = scenario.snapshot(org.id, closed.id);

    let changed = scenario
        .change(
            org.id,
            integration_id,
            Some(agent.id),
            None,
            integration.version,
        )
        .expect("changes to the assistant");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, agent.id);
    assert!(changed.has_assistant);
    assert_eq!(
        changed.configuration["evolution_instance_name"],
        "line-none"
    );
    assert_eq!(changed.configuration["phone"], "55219990000");
    assert!(changed.configuration.get("department_id").is_none());

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, agent.id);
    assert_eq!(open_after.conversation.status, ConversationStatus::Open);
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.assignment, open_before.assignment);
    assert_eq!(open_after.updated, open_before.updated + 1);
    let open_case = open_before.case.expect("open case");
    let open_case_after = open_after.case.expect("open case after");
    assert_eq!(open_case_after.agent_id, agent.id);
    assert_eq!(open_case_after.version, open_case.version + 1);

    let transferred_after = scenario.snapshot(org.id, transferred.id);
    assert_eq!(transferred_after.conversation.agent_id, agent.id);
    assert_eq!(
        transferred_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        transferred_after.conversation.version,
        transferred_before.conversation.version + 1
    );
    assert_eq!(transferred_after.assignment, transferred_before.assignment);
    assert_eq!(
        transferred_after.conversation.target_department,
        Some(department.id)
    );
    assert_eq!(transferred_after.updated, transferred_before.updated + 1);
    let transferred_case = transferred_before.case.expect("transferred case");
    let transferred_case_after = transferred_after.case.expect("transferred case after");
    assert_eq!(transferred_case_after.agent_id, agent.id);
    assert_eq!(transferred_case_after.version, transferred_case.version + 1);

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);
    assert_eq!(closed_after.conversation.agent_id, anchor);

    let audits = scenario.agent_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("audit detail");
    assert!(detail["previous_agent_id"].is_null());
    assert_eq!(detail["agent_id"], agent.id.to_string());
    assert!(detail["department_id"].is_null());
    assert_eq!(detail["conversations_changed"], 2);
}

#[test]
fn version_conflict_mutates_nothing() {
    let scenario = Scenario::new("conflict");
    let org = scenario.org("conflict");
    let agent = scenario.agent(&org, "attendant");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-conflict"}),
    );
    let integration_id = id_of(&integration);
    let conversation = scenario.conversation(org.id, agent.id, integration_id, "peer", None);
    let before = scenario.snapshot(org.id, conversation.id);
    let audits_before = scenario
        .store()
        .audit()
        .list(org.id, Page::with_limit(200))
        .expect("lists the audit")
        .len();

    let outcome = scenario.change(
        org.id,
        integration_id,
        Some(agent.id),
        None,
        integration.version + 7,
    );
    match outcome {
        Err(StoreError::Domain(DomainError::VersionConflict {
            entity,
            id,
            expected,
            current,
        })) => {
            assert_eq!(entity, "integration");
            assert_eq!(id, integration_id.to_string());
            assert_eq!(expected, integration.version + 7);
            assert_eq!(current, integration.version);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }
    assert_eq!(scenario.snapshot(org.id, conversation.id), before);
    let after = scenario
        .store()
        .get_org_integration(org.id, integration_id)
        .expect("reads the integration");
    assert_eq!(after.version, integration.version);
    assert_eq!(after.agent_id, agent.id);
    assert_eq!(after.configuration, integration.configuration);
    assert_eq!(
        scenario
            .store()
            .audit()
            .list(org.id, Page::with_limit(200))
            .expect("lists the audit")
            .len(),
        audits_before
    );
}

#[test]
fn invalid_targets_are_validation_errors_without_writes() {
    let scenario = Scenario::new("invalid-targets");
    let org = scenario.org("invalid-targets");
    let other_org = scenario.org("other-targets");
    let agent = scenario.agent(&org, "attendant");
    let inactive = scenario.inactive_agent(&org, "inactive");
    let foreign = scenario.agent(&other_org, "foreign");
    let anchor_channel = scenario.without_assistant(org.id, json!({}));
    let anchor = anchor_channel.agent_id;
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-invalid"}),
    );
    let integration_id = id_of(&integration);
    let conversation = scenario.conversation(org.id, agent.id, integration_id, "peer", None);
    let before = scenario.snapshot(org.id, conversation.id);
    let audits_before = scenario
        .store()
        .audit()
        .list(org.id, Page::with_limit(200))
        .expect("lists the audit")
        .len();

    for (label, target) in [
        ("inactive", inactive.id),
        ("reserved", anchor),
        ("foreign", foreign.id),
        ("unknown", AgentId::generate()),
    ] {
        let outcome = scenario.change(
            org.id,
            integration_id,
            Some(target),
            None,
            integration.version,
        );
        assert_agent_validation(outcome, label);
        assert_eq!(
            scenario.snapshot(org.id, conversation.id),
            before,
            "{label}"
        );
        let after = scenario
            .store()
            .get_org_integration(org.id, integration_id)
            .expect("reads the integration");
        assert_eq!(after.version, integration.version, "{label}");
        assert_eq!(after.agent_id, agent.id, "{label}");
        assert_eq!(after.configuration, integration.configuration, "{label}");
        assert_eq!(
            scenario
                .store()
                .audit()
                .list(org.id, Page::with_limit(200))
                .expect("lists the audit")
                .len(),
            audits_before,
            "{label}"
        );
    }
}

#[test]
fn department_rules_are_validated_without_writes() {
    let scenario = Scenario::new("department-rules");
    let org = scenario.org("department-rules");
    let other_org = scenario.org("department-other");
    let agent = scenario.agent(&org, "attendant");
    let other_agent = scenario.agent(&org, "other-attendant");
    let destination = scenario.department(&org, "Support");
    let archived = scenario.archived_department(&org, "Old");
    let foreign = scenario.department(&other_org, "Foreign");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-department"}),
    );
    let integration_id = id_of(&integration);
    let conversation = scenario.conversation(org.id, agent.id, integration_id, "peer", None);
    let before = scenario.snapshot(org.id, conversation.id);
    let audits_before = scenario
        .store()
        .audit()
        .list(org.id, Page::with_limit(200))
        .expect("lists the audit")
        .len();

    match scenario.change(org.id, integration_id, None, None, integration.version) {
        Err(StoreError::Domain(error @ DomainError::DepartmentRequired)) => {
            assert_eq!(error.api_code(), "department_required");
            assert_eq!(error.http_status(), 422);
        }
        other => panic!("expected department_required, got {other:?}"),
    }
    assert_department_validation(
        scenario.change(
            org.id,
            integration_id,
            None,
            Some(archived.id),
            integration.version,
        ),
        "archived department",
    );
    assert_department_validation(
        scenario.change(
            org.id,
            integration_id,
            None,
            Some(foreign.id),
            integration.version,
        ),
        "foreign department",
    );
    assert_department_validation(
        scenario.change(
            org.id,
            integration_id,
            Some(other_agent.id),
            Some(destination.id),
            integration.version,
        ),
        "department with an assistant",
    );

    assert_eq!(scenario.snapshot(org.id, conversation.id), before);
    let after = scenario
        .store()
        .get_org_integration(org.id, integration_id)
        .expect("reads the integration");
    assert_eq!(after.version, integration.version);
    assert_eq!(after.agent_id, agent.id);
    assert_eq!(after.configuration, integration.configuration);
    assert_eq!(
        scenario
            .store()
            .audit()
            .list(org.id, Page::with_limit(200))
            .expect("lists the audit")
            .len(),
        audits_before
    );
}

#[test]
fn integration_from_another_org_is_not_found() {
    let scenario = Scenario::new("org-isolation");
    let org = scenario.org("org-a");
    let other_org = scenario.org("org-b");
    let agent = scenario.agent(&org, "agent-a");
    let foreign_agent = scenario.agent(&other_org, "agent-b");
    let integration = scenario.with_assistant(
        other_org.id,
        foreign_agent.id,
        json!({"evolution_instance_name": "line-foreign"}),
    );
    let integration_id = id_of(&integration);

    match scenario.change(
        org.id,
        integration_id,
        Some(agent.id),
        None,
        integration.version,
    ) {
        Err(StoreError::Domain(DomainError::NotFound { entity, id })) => {
            assert_eq!(entity, "integration");
            assert_eq!(id, integration_id.to_string());
        }
        other => panic!("expected not found, got {other:?}"),
    }
    let after = scenario
        .store()
        .get_org_integration(other_org.id, integration_id)
        .expect("reads the foreign integration");
    assert_eq!(after.version, integration.version);
    assert_eq!(after.agent_id, foreign_agent.id);
    assert!(
        scenario
            .agent_change_audits(other_org.id, integration_id)
            .is_empty()
    );
}

#[test]
fn customer_message_after_assistant_change_opens_new_conversation() {
    let scenario = Scenario::new("aro");
    let org = scenario.org("aro");
    let first = scenario.agent(&org, "first");
    let second = scenario.agent(&org, "second");
    let integration = scenario.with_assistant(
        org.id,
        first.id,
        json!({"evolution_instance_name": "line-aro"}),
    );
    let integration_id = id_of(&integration);
    let closed = scenario.conversation(org.id, first.id, integration_id, "5511999990000", None);
    scenario.close(org.id, closed.id);

    scenario
        .change(
            org.id,
            integration_id,
            Some(second.id),
            None,
            integration.version,
        )
        .expect("changes the assistant");

    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-ARO-1".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello again".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer message");
    assert_eq!(received.situation, Received::New);
    assert_ne!(received.message.conversation_id, closed.id);
    let closed_after = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the closed conversation");
    assert_eq!(closed_after.status, ConversationStatus::Closed);
    assert_eq!(closed_after.agent_id, first.id);
    let fresh = scenario
        .store()
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the new conversation");
    assert_eq!(fresh.agent_id, second.id);
    assert_eq!(fresh.status, ConversationStatus::Open);
    let fresh_case = scenario
        .store()
        .cases()
        .by_conversation(org.id, fresh.id)
        .expect("reads the new case")
        .expect("the new conversation has a case");
    assert_eq!(fresh_case.agent_id, second.id);
}

#[test]
fn same_target_null_patch_leaves_anchor_conversations_untouched() {
    let scenario = Scenario::new("null-same");
    let org = scenario.org("null-same");
    let first_department = scenario.department(&org, "Support");
    let second_department = scenario.department(&org, "Sales");
    let channel = scenario.without_assistant(
        org.id,
        json!({
            "evolution_instance_name": "line-none",
            "department_id": first_department.id.to_string(),
            "phone": "55219990000",
        }),
    );
    let integration_id = id_of(&channel);
    let anchor = channel.agent_id;
    let open = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-open",
        Some(first_department.id),
    );
    let transferred = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-transferred",
        Some(first_department.id),
    );
    scenario.take_over(org.id, transferred.id, "user:handler");
    let open_before = scenario.snapshot(org.id, open.id);
    let transferred_before = scenario.snapshot(org.id, transferred.id);

    let changed = scenario
        .change_with_configuration(
            org.id,
            integration_id,
            None,
            Some(second_department.id),
            Some(&json!({"department_id": second_department.id.to_string()})),
            channel.version,
        )
        .expect("keeps the no-assistant target while moving the department");
    let anchor_after = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    assert_eq!(changed.agent_id, anchor_after);
    assert!(!changed.has_assistant);
    assert_eq!(changed.version, channel.version + 1);
    assert_eq!(
        changed.configuration["department_id"],
        second_department.id.to_string()
    );
    assert_eq!(changed.configuration["phone"], "55219990000");
    assert_eq!(scenario.snapshot(org.id, open.id), open_before);
    assert_eq!(
        scenario.snapshot(org.id, transferred.id),
        transferred_before
    );
    let audits = scenario.agent_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("audit detail");
    assert!(detail["previous_agent_id"].is_null());
    assert!(detail["agent_id"].is_null());
    assert_eq!(detail["department_id"], second_department.id.to_string());
    assert_eq!(detail["conversations_changed"], 0);
}

#[test]
fn client_configuration_overlay_rejects_phone_and_preserves_server_keys() {
    let scenario = Scenario::new("overlay");
    let org = scenario.org("overlay");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-keys",
        "phone": "55219990000",
    });
    let integration = scenario.with_assistant(org.id, agent.id, configuration.clone());
    let integration_id = id_of(&integration);

    let forged = scenario.change_with_configuration(
        org.id,
        integration_id,
        Some(agent.id),
        None,
        Some(&json!({"phone": "55110000000"})),
        integration.version,
    );
    match forged {
        Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
            assert_eq!(field, "config_json");
            assert!(reason.contains("phone"), "{reason}");
        }
        other => panic!("expected phone validation, got {other:?}"),
    }
    assert_eq!(
        scenario
            .store()
            .get_org_integration(org.id, integration_id)
            .expect("reads the integration")
            .configuration,
        configuration
    );
    assert!(
        scenario
            .agent_change_audits(org.id, integration_id)
            .is_empty()
    );

    for overlay in [json!({"unexpected": 1}), json!("not-an-object")] {
        match scenario.change_with_configuration(
            org.id,
            integration_id,
            Some(agent.id),
            None,
            Some(&overlay),
            integration.version,
        ) {
            Err(StoreError::Domain(DomainError::Validation { field, .. })) => {
                assert_eq!(field, "config_json");
            }
            other => panic!("expected configuration validation, got {other:?}"),
        }
    }
    assert_eq!(
        scenario
            .store()
            .get_org_integration(org.id, integration_id)
            .expect("reads the integration")
            .version,
        integration.version
    );

    let changed = scenario
        .change_with_configuration(
            org.id,
            integration_id,
            None,
            Some(department.id),
            Some(&json!({"evolution_instance_name": "line-keys-2"})),
            integration.version,
        )
        .expect("renames the instance while moving to no assistant");
    assert_eq!(
        changed.configuration["evolution_instance_name"],
        "line-keys-2"
    );
    assert_eq!(changed.configuration["phone"], "55219990000");
    assert_eq!(
        changed.configuration["department_id"],
        department.id.to_string()
    );
    assert_eq!(changed.version, integration.version + 1);
}

#[test]
fn department_patch_preserves_concurrently_synced_phone() {
    let scenario = Scenario::new("phone-sync");
    let org = scenario.org("phone-sync");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-sync"}),
    );
    let integration_id = id_of(&integration);
    let synced = scenario
        .store()
        .set_integration_phone_for_instance(
            org.id,
            integration_id,
            None,
            "line-sync",
            "55217778888",
        )
        .expect("mirrors the connected number");
    assert!(synced);
    let after_sync = scenario
        .store()
        .get_org_integration(org.id, integration_id)
        .expect("reads after the mirror");
    assert_eq!(after_sync.version, integration.version);
    assert_eq!(after_sync.configuration["phone"], "55217778888");

    let changed = scenario
        .change_with_configuration(
            org.id,
            integration_id,
            None,
            Some(department.id),
            Some(&json!({"department_id": department.id.to_string()})),
            integration.version,
        )
        .expect("moves to no assistant without losing the mirrored phone");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.configuration["phone"], "55217778888");
    assert_eq!(
        changed.configuration["evolution_instance_name"],
        "line-sync"
    );
    assert_eq!(
        changed.configuration["department_id"],
        department.id.to_string()
    );
}

#[test]
fn department_update_preserves_concurrently_synced_phone() {
    let scenario = Scenario::new("phone-sync-org-update");
    let org = scenario.org("phone-sync-org-update");
    let department = scenario.department(&org, "Support");
    let integration = scenario.without_assistant(
        org.id,
        json!({
            "evolution_instance_name": "line-org-sync",
            "department_id": department.id.to_string(),
        }),
    );
    let integration_id = id_of(&integration);
    assert!(
        scenario
            .store()
            .set_integration_phone_for_instance(
                org.id,
                integration_id,
                None,
                "line-org-sync",
                "55216667777",
            )
            .expect("mirrors the connected number")
    );
    let next = json!({
        "evolution_instance_name": "line-org-sync",
        "department_id": department.id.to_string(),
    });
    let updated = scenario
        .store()
        .update_org_integration(
            org.id,
            integration_id,
            IntegrationChange {
                version: integration.version,
                status: None,
                state: None,
                configuration: Some(&next),
                secrets: None,
            },
        )
        .expect("updates the department configuration");
    assert_eq!(updated.version, integration.version + 1);
    assert_eq!(updated.configuration["phone"], "55216667777");
    assert_eq!(
        updated.configuration["department_id"],
        department.id.to_string()
    );
}

#[test]
fn malformed_configuration_is_rejected_without_mutation() {
    let scenario = Scenario::new("malformed");
    let org = scenario.org("malformed");
    let agent = scenario.agent(&org, "attendant");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-malformed"}),
    );
    let integration_id = id_of(&integration);
    for bad in ["not-json", "[1, 2]"] {
        scenario
            .connection()
            .execute(
                "UPDATE integrations SET config_json = ?3 WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org.id.to_string(), integration_id.to_string(), bad],
            )
            .expect("corrupts the configuration");
        match scenario.change_with_configuration(
            org.id,
            integration_id,
            Some(agent.id),
            None,
            None,
            integration.version,
        ) {
            Err(StoreError::Internal(reason)) => {
                assert!(reason.contains("malformed integration row"), "{reason}");
            }
            other => panic!("expected a malformed row error, got {other:?}"),
        }
        let stored: (String, i64) = scenario
            .connection()
            .query_row(
                "SELECT config_json, version FROM integrations WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org.id.to_string(), integration_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("reads the stored row");
        assert_eq!(stored.0, bad);
        assert_eq!(stored.1, integration.version as i64);
        assert!(
            scenario
                .agent_change_audits(org.id, integration_id)
                .is_empty()
        );
    }
}

#[test]
fn validation_checks_targets_without_creating_the_anchor() {
    let scenario = Scenario::new("validate");
    let org = scenario.org("validate");
    let other_org = scenario.org("validate-other");
    let agent = scenario.agent(&org, "attendant");
    let inactive = scenario.inactive_agent(&org, "inactive");
    let foreign = scenario.agent(&other_org, "foreign");
    let department = scenario.department(&org, "Support");
    let archived = scenario.archived_department(&org, "Old");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-validate"}),
    );
    let integration_id = id_of(&integration);

    match scenario.store().validate_integration_agent_change(
        org.id,
        integration_id,
        Some(agent.id),
        None,
        integration.version + 1,
    ) {
        Err(StoreError::Domain(DomainError::VersionConflict { .. })) => {}
        other => panic!("expected version conflict, got {other:?}"),
    }
    assert_agent_validation(
        scenario.store().validate_integration_agent_change(
            org.id,
            integration_id,
            Some(foreign.id),
            None,
            integration.version,
        ),
        "foreign",
    );
    assert_agent_validation(
        scenario.store().validate_integration_agent_change(
            org.id,
            integration_id,
            Some(inactive.id),
            None,
            integration.version,
        ),
        "inactive",
    );
    match scenario.store().validate_integration_agent_change(
        org.id,
        integration_id,
        None,
        None,
        integration.version,
    ) {
        Err(StoreError::Domain(DomainError::DepartmentRequired)) => {}
        other => panic!("expected department_required, got {other:?}"),
    }
    assert_department_validation(
        scenario.store().validate_integration_agent_change(
            org.id,
            integration_id,
            None,
            Some(archived.id),
            integration.version,
        ),
        "archived department",
    );
    assert_department_validation(
        scenario.store().validate_integration_agent_change(
            org.id,
            integration_id,
            Some(agent.id),
            Some(department.id),
            integration.version,
        ),
        "department with assistant",
    );
    assert_eq!(
        scenario
            .store()
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        None,
        "validation must not create the anchor"
    );
    scenario
        .store()
        .validate_integration_agent_change(
            org.id,
            integration_id,
            None,
            Some(department.id),
            integration.version,
        )
        .expect("valid no-assistant target");
    assert_eq!(
        scenario
            .store()
            .agents()
            .no_assistant_anchor(org.id)
            .expect("reads the anchor"),
        None
    );
    assert_eq!(
        scenario
            .store()
            .get_org_integration(org.id, integration_id)
            .expect("reads the integration")
            .version,
        integration.version
    );
}

#[test]
fn inbound_after_switch_to_none_uses_anchor_and_department() {
    let scenario = Scenario::new("inbound-switch");
    let org = scenario.org("inbound-switch");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let integration = scenario.with_assistant(
        org.id,
        agent.id,
        json!({"evolution_instance_name": "line-switch"}),
    );
    let integration_id = id_of(&integration);
    let existing = scenario.conversation(org.id, agent.id, integration_id, "peer-existing", None);
    scenario
        .change(
            org.id,
            integration_id,
            None,
            Some(department.id),
            integration.version,
        )
        .expect("switches to no assistant");
    let anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");

    let reused = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-SWITCH-EXISTING".to_owned(),
                peer: "peer-existing".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer message");
    assert_eq!(reused.message.conversation_id, existing.id);
    assert_eq!(
        reused.item.processed_at,
        Some(scenario.now.load(Ordering::SeqCst))
    );
    let reused_row = scenario
        .store()
        .conversations()
        .get(org.id, existing.id)
        .expect("reads the reused conversation");
    assert_eq!(reused_row.agent_id, anchor);
    assert_eq!(reused_row.status, ConversationStatus::Transferred);
    assert_eq!(reused_row.target_department, Some(department.id));

    let fresh = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-SWITCH-NEW".to_owned(),
                peer: "peer-customer".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the new customer message");
    assert_eq!(fresh.situation, Received::New);
    assert_ne!(fresh.message.conversation_id, existing.id);
    let fresh_row = scenario
        .store()
        .conversations()
        .get(org.id, fresh.message.conversation_id)
        .expect("reads the new conversation");
    assert_eq!(fresh_row.agent_id, anchor);
    assert_ne!(fresh_row.agent_id, agent.id);
    assert_eq!(fresh_row.status, ConversationStatus::Transferred);
    assert_eq!(fresh_row.target_department, Some(department.id));
    assert_eq!(
        fresh.item.processed_at,
        Some(scenario.now.load(Ordering::SeqCst))
    );

    let device = scenario
        .store()
        .inbox()
        .receive_from_device(
            org.id,
            NewDeviceMessage {
                integration_id,
                channel: "whatsapp".to_owned(),
                peer: "peer-device".to_owned(),
                external_id: "MSG-SWITCH-DEVICE".to_owned(),
                text: "typed on the phone".to_owned(),
                media: None,
                occurred_at: 1_795_177_000_000,
            },
        )
        .expect("records the device message");
    let device_row = scenario
        .store()
        .conversations()
        .get(org.id, device.conversation)
        .expect("reads the device conversation");
    assert_eq!(device_row.agent_id, anchor);
    assert_ne!(device_row.agent_id, agent.id);
    assert_eq!(device_row.status, ConversationStatus::Transferred);
    assert_eq!(device_row.target_department, Some(department.id));
}

#[test]
fn assistant_to_member_repoints_open_and_unassigned_and_keeps_assigned() {
    let scenario = Scenario::new("a-to-member");
    let org = scenario.org("a-to-member");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-a-member",
        "phone": "55219990000",
    });
    let integration = scenario.with_assistant(org.id, agent.id, configuration.clone());
    let integration_id = id_of(&integration);

    let open = scenario.conversation(
        org.id,
        agent.id,
        integration_id,
        "peer-open",
        Some(department.id),
    );
    let queued = scenario.conversation(
        org.id,
        agent.id,
        integration_id,
        "peer-queue",
        Some(department.id),
    );
    scenario.transfer_to_queue(org.id, queued.id);
    let assigned = scenario.conversation(org.id, agent.id, integration_id, "peer-assigned", None);
    scenario.take_over(org.id, assigned.id, "user:handler");
    let closed = scenario.conversation(org.id, agent.id, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let queued_before = scenario.snapshot(org.id, queued.id);
    let assigned_before = scenario.snapshot(org.id, assigned.id);
    let closed_before = scenario.snapshot(org.id, closed.id);
    let open_assignment_events = scenario.event_count(org.id, open.id, "assignment.changed");
    let queued_assignment_events = scenario.event_count(org.id, queued.id, "assignment.changed");
    let assigned_assignment_events =
        scenario.event_count(org.id, assigned.id, "assignment.changed");

    let change_now = scenario.advance();
    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::Member("user:alice".to_owned()),
            None,
            integration.version,
        )
        .expect("changes the owner to a member");
    let anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, anchor);
    assert_eq!(changed.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(changed.owner_kind(), "member");
    assert!(!changed.has_assistant);
    assert_eq!(changed.configuration, configuration);

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, anchor);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.conversation.target_department, None);
    assert_eq!(
        open_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(open_after.assignment.assigned_at, Some(change_now));
    assert_eq!(open_after.updated, open_before.updated + 1);
    assert_eq!(
        scenario.event_count(org.id, open.id, "assignment.changed"),
        open_assignment_events + 1
    );
    let open_case = open_before.case.expect("open case");
    let open_case_after = open_after.case.expect("open case after");
    assert_eq!(open_case_after.agent_id, anchor);
    assert_eq!(open_case_after.version, open_case.version + 1);
    assert_eq!(open_case_after.status, open_case.status);

    let queued_after = scenario.snapshot(org.id, queued.id);
    assert_eq!(queued_after.conversation.agent_id, anchor);
    assert_eq!(
        queued_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        queued_after.conversation.version,
        queued_before.conversation.version + 1
    );
    assert_eq!(queued_after.conversation.target_department, None);
    assert_eq!(
        queued_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(queued_after.assignment.assigned_at, Some(change_now));
    assert_eq!(queued_after.updated, queued_before.updated + 1);
    assert_eq!(
        scenario.event_count(org.id, queued.id, "assignment.changed"),
        queued_assignment_events + 1
    );
    let queued_case_before = queued_before.case.expect("queued case");
    let queued_case_after = queued_after.case.expect("queued case after");
    assert_eq!(queued_case_after.agent_id, anchor);
    assert_eq!(queued_case_after.version, queued_case_before.version + 1);

    let assigned_after = scenario.snapshot(org.id, assigned.id);
    assert_eq!(assigned_after.conversation.agent_id, anchor);
    assert_eq!(
        assigned_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        assigned_after.conversation.version,
        assigned_before.conversation.version + 1
    );
    assert_eq!(assigned_after.assignment, assigned_before.assignment);
    assert_eq!(
        assigned_after.conversation.target_department,
        assigned_before.conversation.target_department
    );
    assert_eq!(assigned_after.updated, assigned_before.updated + 1);
    assert_eq!(
        scenario.event_count(org.id, assigned.id, "assignment.changed"),
        assigned_assignment_events
    );

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);
    assert_eq!(closed_after.conversation.agent_id, agent.id);

    assert_eq!(
        scenario.agent_change_audits(org.id, integration_id).len(),
        1
    );
    let audits = scenario.owner_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("owner detail");
    assert!(detail["previous_owner_actor_id"].is_null());
    assert_eq!(detail["owner_actor_id"], "user:alice");
    assert_eq!(detail["owner_kind"], "member");
    assert_eq!(detail["conversations_changed"], 3);
    let events = scenario.integration_events(org.id, integration_id);
    assert_eq!(events.len(), 1);
    let payload: Value = serde_json::from_str(&events[0].payload).expect("event payload");
    assert_eq!(payload["owner_kind"], "member");
    assert_eq!(payload["owner_actor_id"], "user:alice");
    assert!(payload["previous_owner_actor_id"].is_null());
    assert_eq!(payload["conversations_changed"], 3);
}

#[test]
fn none_to_member_repoints_open_and_unassigned_and_clears_department() {
    let scenario = Scenario::new("none-to-member");
    let org = scenario.org("none-to-member");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-none-member",
        "department_id": department.id.to_string(),
        "phone": "55219990001",
    });
    let integration = scenario.without_assistant(org.id, configuration);
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;

    let open = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-open",
        Some(department.id),
    );
    let queued = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-queue",
        Some(department.id),
    );
    scenario.transfer_to_queue(org.id, queued.id);
    let assigned = scenario.conversation(org.id, anchor, integration_id, "peer-assigned", None);
    scenario.take_over(org.id, assigned.id, "user:handler");
    let closed = scenario.conversation(org.id, anchor, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let queued_before = scenario.snapshot(org.id, queued.id);
    let assigned_before = scenario.snapshot(org.id, assigned.id);
    let closed_before = scenario.snapshot(org.id, closed.id);

    let change_now = scenario.advance();
    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::Member("user:alice".to_owned()),
            None,
            integration.version,
        )
        .expect("changes the owner to a member");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, anchor);
    assert_eq!(changed.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(changed.owner_kind(), "member");
    assert!(!changed.has_assistant);
    assert_eq!(
        changed.configuration["evolution_instance_name"],
        "line-none-member"
    );
    assert_eq!(changed.configuration["phone"], "55219990001");
    assert!(changed.configuration.get("department_id").is_none());

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, anchor);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.conversation.target_department, None);
    assert_eq!(
        open_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(open_after.assignment.assigned_at, Some(change_now));
    let open_case = open_before.case.expect("open case");
    let open_case_after = open_after.case.expect("open case after");
    assert_eq!(open_case_after.agent_id, anchor);
    assert_eq!(open_case_after.version, open_case.version + 1);

    let queued_after = scenario.snapshot(org.id, queued.id);
    assert_eq!(
        queued_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        queued_after.conversation.version,
        queued_before.conversation.version + 1
    );
    assert_eq!(queued_after.conversation.target_department, None);
    assert_eq!(
        queued_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(queued_after.assignment.assigned_at, Some(change_now));

    let assigned_after = scenario.snapshot(org.id, assigned.id);
    assert_eq!(assigned_after, assigned_before);
    assert_eq!(
        assigned_after.assignment.assignee_id.as_deref(),
        Some("user:handler")
    );

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);

    let audits = scenario.owner_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("owner detail");
    assert!(detail["previous_owner_actor_id"].is_null());
    assert_eq!(detail["owner_actor_id"], "user:alice");
    assert_eq!(detail["conversations_changed"], 2);
    assert_eq!(scenario.integration_events(org.id, integration_id).len(), 1);
}

#[test]
fn member_to_member_repoints_unassigned_to_new_owner_and_keeps_assigned() {
    let scenario = Scenario::new("member-to-member");
    let org = scenario.org("member-to-member");
    let department = scenario.department(&org, "Support");
    let integration = scenario.member(
        org.id,
        "user:alice",
        json!({ "evolution_instance_name": "line-member-member" }),
    );
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;

    let open = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-open",
        Some(department.id),
    );
    let queued = scenario.conversation(
        org.id,
        anchor,
        integration_id,
        "peer-queue",
        Some(department.id),
    );
    scenario.transfer_to_queue(org.id, queued.id);
    let assigned_human = scenario.conversation(org.id, anchor, integration_id, "peer-human", None);
    scenario.take_over(org.id, assigned_human.id, "user:handler");
    let assigned_old = scenario.conversation(org.id, anchor, integration_id, "peer-old", None);
    scenario.take_over(org.id, assigned_old.id, "user:alice");
    let closed = scenario.conversation(org.id, anchor, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let queued_before = scenario.snapshot(org.id, queued.id);
    let assigned_human_before = scenario.snapshot(org.id, assigned_human.id);
    let assigned_old_before = scenario.snapshot(org.id, assigned_old.id);
    let closed_before = scenario.snapshot(org.id, closed.id);

    let change_now = scenario.advance();
    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::Member("user:bob".to_owned()),
            None,
            integration.version,
        )
        .expect("changes the member owner");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, anchor);
    assert_eq!(changed.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(changed.owner_kind(), "member");

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.conversation.target_department, None);
    assert_eq!(
        open_after.assignment.assignee_id.as_deref(),
        Some("user:bob")
    );
    assert_eq!(open_after.assignment.assigned_at, Some(change_now));

    let queued_after = scenario.snapshot(org.id, queued.id);
    assert_eq!(
        queued_after.conversation.version,
        queued_before.conversation.version + 1
    );
    assert_eq!(queued_after.conversation.target_department, None);
    assert_eq!(
        queued_after.assignment.assignee_id.as_deref(),
        Some("user:bob")
    );
    assert_eq!(queued_after.assignment.assigned_at, Some(change_now));

    let assigned_human_after = scenario.snapshot(org.id, assigned_human.id);
    assert_eq!(assigned_human_after, assigned_human_before);
    assert_eq!(
        assigned_human_after.assignment.assignee_id.as_deref(),
        Some("user:handler")
    );
    let assigned_old_after = scenario.snapshot(org.id, assigned_old.id);
    assert_eq!(assigned_old_after, assigned_old_before);
    assert_eq!(
        assigned_old_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);

    let audits = scenario.owner_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("owner detail");
    assert_eq!(detail["previous_owner_actor_id"], "user:alice");
    assert_eq!(detail["owner_actor_id"], "user:bob");
    assert_eq!(detail["owner_kind"], "member");
    assert_eq!(detail["conversations_changed"], 2);
}

#[test]
fn member_to_assistant_keeps_states_and_assignee_and_clears_owner() {
    let scenario = Scenario::new("member-to-a");
    let org = scenario.org("member-to-a");
    let agent = scenario.agent(&org, "attendant");
    let configuration = json!({
        "evolution_instance_name": "line-member-a",
        "phone": "55219990002",
    });
    let integration = scenario.member(org.id, "user:alice", configuration.clone());
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;

    let assigned_old = scenario.conversation(org.id, anchor, integration_id, "peer-old", None);
    scenario.take_over(org.id, assigned_old.id, "user:alice");
    let assigned_human = scenario.conversation(org.id, anchor, integration_id, "peer-human", None);
    scenario.take_over(org.id, assigned_human.id, "user:handler");
    let open = scenario.conversation(org.id, anchor, integration_id, "peer-open", None);
    let closed = scenario.conversation(org.id, anchor, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let assigned_old_before = scenario.snapshot(org.id, assigned_old.id);
    let assigned_human_before = scenario.snapshot(org.id, assigned_human.id);
    let open_before = scenario.snapshot(org.id, open.id);
    let closed_before = scenario.snapshot(org.id, closed.id);
    let assigned_old_events = scenario.event_count(org.id, assigned_old.id, "assignment.changed");
    let open_events = scenario.event_count(org.id, open.id, "assignment.changed");

    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::Agent(agent.id),
            None,
            integration.version,
        )
        .expect("changes the member channel to an assistant");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, agent.id);
    assert_eq!(changed.owner_actor_id, None);
    assert_eq!(changed.owner_kind(), "agent");
    assert!(changed.has_assistant);
    assert_eq!(changed.configuration, configuration);

    let assigned_old_after = scenario.snapshot(org.id, assigned_old.id);
    assert_eq!(assigned_old_after.conversation.agent_id, agent.id);
    assert_eq!(
        assigned_old_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        assigned_old_after.conversation.version,
        assigned_old_before.conversation.version + 1
    );
    assert_eq!(
        assigned_old_after.assignment,
        assigned_old_before.assignment
    );
    assert_eq!(
        assigned_old_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        scenario.event_count(org.id, assigned_old.id, "assignment.changed"),
        assigned_old_events
    );

    let assigned_human_after = scenario.snapshot(org.id, assigned_human.id);
    assert_eq!(assigned_human_after.conversation.agent_id, agent.id);
    assert_eq!(
        assigned_human_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        assigned_human_after.assignment.assignee_id.as_deref(),
        Some("user:handler")
    );
    assert_eq!(
        assigned_human_after.conversation.version,
        assigned_human_before.conversation.version + 1
    );

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, agent.id);
    assert_eq!(open_after.conversation.status, ConversationStatus::Open);
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.assignment, open_before.assignment);
    assert_eq!(
        scenario.event_count(org.id, open.id, "assignment.changed"),
        open_events
    );

    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);

    let audits = scenario.owner_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("owner detail");
    assert_eq!(detail["previous_owner_actor_id"], "user:alice");
    assert!(detail["owner_actor_id"].is_null());
    assert_eq!(detail["owner_kind"], "agent");
    assert_eq!(detail["agent_id"], agent.id.to_string());
    assert_eq!(detail["previous_agent_id"], Value::Null);
    assert_eq!(detail["conversations_changed"], 3);
    let events = scenario.integration_events(org.id, integration_id);
    assert_eq!(events.len(), 1);
    let payload: Value = serde_json::from_str(&events[0].payload).expect("event payload");
    assert_eq!(payload["owner_kind"], "agent");
    assert!(payload["owner_actor_id"].is_null());
    assert_eq!(payload["previous_owner_actor_id"], "user:alice");
}

#[test]
fn member_to_none_with_department_moves_open_to_department_queue() {
    let scenario = Scenario::new("member-to-none");
    let org = scenario.org("member-to-none");
    let department = scenario.department(&org, "Support");
    let configuration = json!({
        "evolution_instance_name": "line-member-none",
        "phone": "55219990003",
    });
    let integration = scenario.member(org.id, "user:alice", configuration);
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;

    let open = scenario.conversation(org.id, anchor, integration_id, "peer-open", None);
    let queued = scenario.conversation(org.id, anchor, integration_id, "peer-queue", None);
    scenario.transfer_to_queue(org.id, queued.id);
    let assigned_old = scenario.conversation(org.id, anchor, integration_id, "peer-old", None);
    scenario.take_over(org.id, assigned_old.id, "user:alice");
    let closed = scenario.conversation(org.id, anchor, integration_id, "peer-closed", None);
    scenario.close(org.id, closed.id);

    let open_before = scenario.snapshot(org.id, open.id);
    let queued_before = scenario.snapshot(org.id, queued.id);
    let assigned_before = scenario.snapshot(org.id, assigned_old.id);
    let closed_before = scenario.snapshot(org.id, closed.id);
    let open_assignment_events = scenario.event_count(org.id, open.id, "assignment.changed");

    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::None,
            Some(department.id),
            integration.version,
        )
        .expect("changes the member channel to no assistant");
    assert_eq!(changed.version, integration.version + 1);
    assert_eq!(changed.agent_id, anchor);
    assert_eq!(changed.owner_actor_id, None);
    assert_eq!(changed.owner_kind(), "none");
    assert!(!changed.has_assistant);
    assert_eq!(
        changed.configuration["department_id"],
        department.id.to_string()
    );
    assert_eq!(
        changed.configuration["evolution_instance_name"],
        "line-member-none"
    );
    assert_eq!(changed.configuration["phone"], "55219990003");

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(open_after.conversation.agent_id, anchor);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(
        open_after.conversation.target_department,
        Some(department.id)
    );
    assert_eq!(open_after.assignment.assignee_id, None);
    assert_eq!(open_after.assignment.assigned_at, None);
    assert_eq!(
        scenario.event_count(org.id, open.id, "assignment.changed"),
        open_assignment_events
    );

    let queued_after = scenario.snapshot(org.id, queued.id);
    assert_eq!(queued_after, queued_before);
    assert_eq!(
        queued_after.conversation.status,
        ConversationStatus::Transferred
    );
    let assigned_after = scenario.snapshot(org.id, assigned_old.id);
    assert_eq!(assigned_after, assigned_before);
    assert_eq!(
        assigned_after.assignment.assignee_id.as_deref(),
        Some("user:alice")
    );
    let closed_after = scenario.snapshot(org.id, closed.id);
    assert_eq!(closed_after, closed_before);

    let audits = scenario.owner_change_audits(org.id, integration_id);
    assert_eq!(audits.len(), 1);
    let detail: Value = serde_json::from_str(&audits[0].detail_json).expect("owner detail");
    assert_eq!(detail["previous_owner_actor_id"], "user:alice");
    assert!(detail["owner_actor_id"].is_null());
    assert_eq!(detail["owner_kind"], "none");
    assert_eq!(detail["department_id"], department.id.to_string());
    assert_eq!(detail["conversations_changed"], 1);
}

#[test]
fn member_to_none_without_department_when_the_org_has_no_active_department() {
    let scenario = Scenario::new("member-to-none-no-department");
    let org = scenario.org("member-to-none-no-department");
    let configuration = json!({ "evolution_instance_name": "line-member-none-free" });
    let integration = scenario.member(org.id, "user:alice", configuration.clone());
    let integration_id = id_of(&integration);
    let anchor = integration.agent_id;
    let open = scenario.conversation(org.id, anchor, integration_id, "peer-open", None);
    let open_before = scenario.snapshot(org.id, open.id);

    let changed = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::None,
            None,
            integration.version,
        )
        .expect("releases the owner without a department");
    assert_eq!(changed.agent_id, anchor);
    assert_eq!(changed.owner_actor_id, None);
    assert_eq!(changed.owner_kind(), "none");
    assert_eq!(changed.configuration, configuration);

    let open_after = scenario.snapshot(org.id, open.id);
    assert_eq!(
        open_after.conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(
        open_after.conversation.version,
        open_before.conversation.version + 1
    );
    assert_eq!(open_after.conversation.target_department, None);
    assert_eq!(open_after.assignment.assignee_id, None);
    assert_eq!(open_after.assignment.assigned_at, None);
}

#[test]
fn member_to_none_with_active_department_requires_one() {
    let scenario = Scenario::new("member-to-none-required");
    let org = scenario.org("member-to-none-required");
    let department = scenario.department(&org, "Support");
    let integration = scenario.member(
        org.id,
        "user:alice",
        json!({ "evolution_instance_name": "line-member-required" }),
    );
    let integration_id = id_of(&integration);
    let open = scenario.conversation(org.id, integration.agent_id, integration_id, "peer", None);
    let before = scenario.snapshot(org.id, open.id);
    let audits_before = scenario
        .store()
        .audit()
        .list(org.id, Page::with_limit(200))
        .expect("lists audit")
        .len();

    match scenario.change_owner(
        org.id,
        integration_id,
        IntegrationOwner::None,
        None,
        integration.version,
    ) {
        Err(StoreError::Domain(error @ DomainError::DepartmentRequired)) => {
            assert_eq!(error.api_code(), "department_required");
            assert_eq!(error.http_status(), 422);
        }
        other => panic!("expected department_required, got {other:?}"),
    }
    let unchanged = scenario
        .store()
        .get_org_integration(org.id, integration_id)
        .expect("reads the integration");
    assert_eq!(unchanged.version, integration.version);
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(scenario.snapshot(org.id, open.id), before);
    assert_eq!(
        scenario
            .store()
            .audit()
            .list(org.id, Page::with_limit(200))
            .expect("lists audit")
            .len(),
        audits_before
    );
    let with_department = scenario
        .change_owner(
            org.id,
            integration_id,
            IntegrationOwner::None,
            Some(department.id),
            integration.version,
        )
        .expect("releases the owner with a department");
    assert_eq!(with_department.owner_kind(), "none");
    assert_eq!(
        with_department.configuration["department_id"],
        department.id.to_string()
    );
}

#[test]
fn owner_change_validations_conflicts_and_invariants() {
    let scenario = Scenario::new("owner-change-validation");
    let org = scenario.org("owner-change-validation");
    let agent = scenario.agent(&org, "attendant");
    let department = scenario.department(&org, "Support");
    let member_channel = scenario.member(
        org.id,
        "user:alice",
        json!({ "evolution_instance_name": "line-validation-member" }),
    );
    let member_id = id_of(&member_channel);
    let open = scenario.conversation(
        org.id,
        member_channel.agent_id,
        member_id,
        "peer-open",
        None,
    );
    let before = scenario.snapshot(org.id, open.id);
    let audits_before = scenario
        .store()
        .audit()
        .list(org.id, Page::with_limit(200))
        .expect("lists audit")
        .len();
    let events_before = scenario
        .store()
        .org_events()
        .list_since(org.id, None, 1_000)
        .expect("reads events")
        .len();

    match scenario.change_owner(
        org.id,
        member_id,
        IntegrationOwner::Member("user:bob".to_owned()),
        None,
        member_channel.version + 5,
    ) {
        Err(StoreError::Domain(DomainError::VersionConflict {
            entity,
            expected,
            current,
            ..
        })) => {
            assert_eq!(entity, "integration");
            assert_eq!(expected, member_channel.version + 5);
            assert_eq!(current, member_channel.version);
        }
        other => panic!("expected version conflict, got {other:?}"),
    }

    for invalid in ["   ".to_owned(), "x".repeat(201)] {
        match scenario.change_owner(
            org.id,
            member_id,
            IntegrationOwner::Member(invalid),
            None,
            member_channel.version,
        ) {
            Err(StoreError::Domain(DomainError::Validation { field, reason })) => {
                assert_eq!(field, "owner_actor_id");
                assert!(!reason.trim().is_empty());
            }
            other => panic!("expected owner validation, got {other:?}"),
        }
    }

    scenario
        .store()
        .actor_offboarding()
        .apply(org.id, "evt-owner-gone", "user:gone", 1_000)
        .expect("offboards the actor");
    match scenario.change_owner(
        org.id,
        member_id,
        IntegrationOwner::Member("user:gone".to_owned()),
        None,
        member_channel.version,
    ) {
        Err(StoreError::Domain(DomainError::Conflict { entity, .. })) => {
            assert_eq!(entity, "actor");
        }
        other => panic!("expected offboarded conflict, got {other:?}"),
    }

    assert_department_validation(
        scenario.change_owner(
            org.id,
            member_id,
            IntegrationOwner::Member("user:carol".to_owned()),
            Some(department.id),
            member_channel.version,
        ),
        "member to member with department",
    );

    let unchanged = scenario
        .store()
        .get_org_integration(org.id, member_id)
        .expect("reads the integration");
    assert_eq!(unchanged.version, member_channel.version);
    assert_eq!(unchanged.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(unchanged.agent_id, member_channel.agent_id);
    assert_eq!(scenario.snapshot(org.id, open.id), before);
    assert_eq!(
        scenario
            .store()
            .audit()
            .list(org.id, Page::with_limit(200))
            .expect("lists audit")
            .len(),
        audits_before
    );
    assert_eq!(
        scenario
            .store()
            .org_events()
            .list_since(org.id, None, 1_000)
            .expect("reads events")
            .len(),
        events_before
    );

    let assisted = scenario.with_assistant(
        org.id,
        agent.id,
        json!({ "evolution_instance_name": "line-validation-assistant" }),
    );
    let assisted_id = id_of(&assisted);
    assert_department_validation(
        scenario.change_owner(
            org.id,
            assisted_id,
            IntegrationOwner::Member("user:dave".to_owned()),
            Some(department.id),
            assisted.version,
        ),
        "assistant to member with department",
    );
    let as_member = scenario
        .change_owner(
            org.id,
            assisted_id,
            IntegrationOwner::Member("user:dave".to_owned()),
            None,
            assisted.version,
        )
        .expect("changes the assistant channel to a member");
    assert_eq!(as_member.owner_actor_id.as_deref(), Some("user:dave"));
    assert_eq!(as_member.owner_kind(), "member");
    let stored: (String, Option<String>, String) = scenario
        .connection()
        .query_row(
            "SELECT agent_id, owner_actor_id, config_json FROM integrations WHERE id = ?1",
            [assisted_id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the stored row");
    let anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org.id)
        .expect("reads the anchor")
        .expect("anchor exists");
    assert_eq!(stored.0, anchor.to_string());
    assert_eq!(stored.1.as_deref(), Some("user:dave"));
    assert!(!stored.2.contains("department_id"));

    let as_assistant = scenario
        .change_owner(
            org.id,
            assisted_id,
            IntegrationOwner::Agent(agent.id),
            None,
            as_member.version,
        )
        .expect("changes the member channel back to the assistant");
    assert_eq!(as_assistant.agent_id, agent.id);
    assert_eq!(as_assistant.owner_actor_id, None);
    assert_eq!(as_assistant.owner_kind(), "agent");
    let stored: (String, Option<String>) = scenario
        .connection()
        .query_row(
            "SELECT agent_id, owner_actor_id FROM integrations WHERE id = ?1",
            [assisted_id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads the stored row");
    assert_eq!(stored.0, agent.id.to_string());
    assert_eq!(stored.1, None);
}
