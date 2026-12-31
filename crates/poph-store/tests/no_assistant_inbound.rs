use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, Case, Conversation, ConversationAssignment, ConversationStatus,
    Department, DepartmentChange, FilterConversations, IntegrationOwner, NewAgent,
    NewChannelInboxItem, NewConversation, NewDepartment, NewOrg, Org, Page, Received, RecordEvent,
    Status, Store, StoreError,
};
use poph_types::{
    AgentId, ConversationId, DepartmentId, DomainError, IntegrationId, OrgId, RecordStatus,
};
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
            "poph-no-assistant-inbound-{label}-{}-{n}",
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

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn advance(&self) -> i64 {
        self.now.fetch_add(1_000, Ordering::SeqCst) + 1_000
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

    fn without_assistant(&self, org: &Org, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::None,
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel without an assistant")
    }

    fn with_assistant(&self, org: &Org, agent: &Agent, configuration: Value) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Agent(agent.id),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel with an assistant")
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn snapshot(&self, org: OrgId, id: ConversationId) -> Snapshot {
        let conversation = self
            .store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation");
        let assignment = self.assignment(org, id);
        let case = self
            .store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case");
        let case_events = match &case {
            Some(case) => self
                .store()
                .cases()
                .events(org, case.id, None, 100)
                .expect("reads the case events"),
            None => Vec::new(),
        };
        let audit_count = self.count("SELECT COUNT(*) FROM audit_log");
        let updated = self
            .store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the org events")
            .into_iter()
            .filter(|event| {
                event.conversation_id == Some(id) && event.kind == "conversation.updated"
            })
            .count();
        let assigned = self
            .store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the org events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(id) && event.kind == "assignment.changed")
            .count();
        Snapshot {
            conversation,
            assignment,
            case,
            case_events,
            audit_count,
            updated,
            assigned,
        }
    }

    fn assert_untouched(&self, org: OrgId, id: ConversationId, before: &Snapshot) {
        let after = self.snapshot(org, id);
        assert_eq!(after.conversation, before.conversation);
        assert_eq!(after.assignment, before.assignment);
        assert_eq!(after.case, before.case);
        assert_eq!(after.case_events, before.case_events);
        assert_eq!(after.audit_count, before.audit_count);
        assert_eq!(after.updated, before.updated);
        assert_eq!(after.assigned, before.assigned);
        let handback_audits = self.count(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'handback' AND entity = 'conversation'",
        );
        let reopen_audits = self.count(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'reopen' AND entity = 'conversation'",
        );
        assert_eq!(handback_audits, 0);
        assert_eq!(reopen_audits, 0);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    conversation: Conversation,
    assignment: ConversationAssignment,
    case: Option<Case>,
    case_events: Vec<RecordEvent>,
    audit_count: i64,
    updated: usize,
    assigned: usize,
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

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum InboundRouting {
    Assistant,
    NoAssistant { department: Option<DepartmentId> },
}

fn entry(
    integration: IntegrationId,
    _agent: AgentId,
    _routing: InboundRouting,
    peer: &str,
    external_id: &str,
) -> NewChannelInboxItem {
    NewChannelInboxItem {
        integration_id: integration,
        channel: "whatsapp".to_owned(),
        external_id: external_id.to_owned(),
        peer: peer.to_owned(),
        event_json: "{}".to_owned(),
        text: "hello".to_owned(),
        attachments: Vec::new(),
        customer_name: None,
    }
}

fn no_assistant(dept: DepartmentId) -> InboundRouting {
    InboundRouting::NoAssistant {
        department: Some(dept),
    }
}

fn turns_of(scenario: &Scenario, org: OrgId, conversation: ConversationId) -> i64 {
    scenario
        .connection()
        .query_row(
            "SELECT COUNT(*) FROM turns WHERE org_id = ?1 AND conversation_id = ?2",
            rusqlite::params![org.to_string(), conversation.to_string()],
            |row| row.get(0),
        )
        .expect("counts the turns")
}

fn event_kinds(scenario: &Scenario, org: OrgId, conversation: ConversationId) -> Vec<String> {
    scenario
        .store()
        .org_events()
        .list_since(org, None, 1_000)
        .expect("lists the org events")
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .map(|event| event.kind)
        .collect()
}

fn assert_conversation_without_assistant(error: StoreError, id: ConversationId) {
    match error {
        StoreError::Domain(DomainError::ConversationWithoutAssistant { id: found }) => {
            assert_eq!(found, id.to_string());
        }
        other => panic!("expected conversation_without_assistant, got {other:?}"),
    }
    assert_eq!(
        DomainError::ConversationWithoutAssistant { id: id.to_string() }.api_code(),
        "conversation_without_assistant"
    );
    assert_eq!(
        DomainError::ConversationWithoutAssistant { id: id.to_string() }.http_status(),
        409
    );
}

#[test]
fn inbound_without_assistant_lands_in_the_queue_without_a_turn() {
    let scenario = Scenario::new("queue");
    let store = scenario.store();
    let org = scenario.org("queue");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(
        &org,
        json!({ "department_id": dept.id.to_string(), "instance": "poph-other" }),
    );
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    assert!(!channel.has_assistant);

    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(
                integration,
                anchor,
                no_assistant(dept.id),
                "5511999990000",
                "MSG-1",
            ),
        )
        .expect("receives the customer message");

    assert_eq!(received.situation, Received::New);
    assert_eq!(received.item.received_at, NOW);
    assert_eq!(received.item.processed_at, Some(NOW));
    assert!(store.inbox().list_pending(org.id, 50).unwrap().is_empty());
    assert_eq!(store.inbox().count_pending(org.id).unwrap(), 0);

    let conversation = store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, Some(dept.id));
    assert_eq!(conversation.channel, "whatsapp");
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    let case = store
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("reads the case")
        .expect("the case is opened");
    assert_eq!(case.status, RecordStatus::Open);
    assert_eq!(case.agent_id, anchor);

    assert_eq!(turns_of(&scenario, org.id, conversation.id), 0);
    assert_eq!(
        scenario.count("SELECT COUNT(*) FROM outbox"),
        0,
        "no automatic reply is queued"
    );
    let kinds = event_kinds(&scenario, org.id, conversation.id);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| *kind == "message.created")
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| *kind == "conversation.updated")
            .count(),
        1
    );
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .unwrap(),
        1
    );
}

#[test]
fn second_message_reuses_the_conversation_and_duplicate_is_ignored() {
    let scenario = Scenario::new("reuse");
    let store = scenario.store();
    let org = scenario.org("reuse");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(&org, json!({ "department_id": dept.id.to_string() }));
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let routing = no_assistant(dept.id);
    let peer = "5511999990001";

    let first = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, anchor, routing, peer, "MSG-1"))
        .expect("receives the first message");
    scenario.advance();
    let second = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, anchor, routing, peer, "MSG-2"))
        .expect("receives the second message");
    assert_eq!(
        first.message.conversation_id, second.message.conversation_id,
        "the same contact continues in the same conversation"
    );
    let conversation = second.message.conversation_id;
    assert_eq!(
        store.messages().count_rows(org.id, conversation).unwrap(),
        2
    );
    assert_eq!(turns_of(&scenario, org.id, conversation), 0);
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, Page::with_limit(50))
            .unwrap()
            .len(),
        1
    );

    let events_before = scenario.count("SELECT COUNT(*) FROM org_events");
    let duplicate = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, anchor, routing, peer, "MSG-1"))
        .expect("replies to the duplicate");
    assert_eq!(duplicate.situation, Received::Duplicate);
    assert_eq!(duplicate.message.id, first.message.id);
    assert_eq!(duplicate.message.conversation_id, conversation);
    assert_eq!(
        store.messages().count_rows(org.id, conversation).unwrap(),
        2
    );
    assert_eq!(
        scenario.count("SELECT COUNT(*) FROM org_events"),
        events_before
    );
    assert_eq!(
        scenario
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM inbox WHERE integration_id = ?1",
                [integration.to_string()],
                |row| row.get::<_, i64>(0),
            )
            .expect("counts the inbox"),
        2
    );
}

#[test]
fn archived_or_deleted_department_falls_back_to_no_department() {
    let scenario = Scenario::new("department-fallback");
    let store = scenario.store();
    let org_archived = scenario.org("archived");
    let dept_archived = scenario.department(&org_archived, "Support");
    let channel_archived = scenario.without_assistant(
        &org_archived,
        json!({ "department_id": dept_archived.id.to_string() }),
    );
    store
        .departments()
        .update(
            org_archived.id,
            dept_archived.id,
            dept_archived.version,
            DepartmentChange {
                status: Some(Status::Archived),
                ..DepartmentChange::default()
            },
        )
        .expect("archives the department");
    let received_archived = store
        .inbox()
        .receive_from_channel(
            org_archived.id,
            entry(
                id_of(&channel_archived),
                channel_archived.agent_id,
                no_assistant(dept_archived.id),
                "5511999990002",
                "MSG-ARCHIVED",
            ),
        )
        .expect("the archived department never fails the inbound");
    let archived_conversation = store
        .conversations()
        .get(org_archived.id, received_archived.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(
        archived_conversation.status,
        ConversationStatus::Transferred
    );
    assert_eq!(archived_conversation.target_department, None);

    let org_deleted = scenario.org("deleted");
    let dept_deleted = scenario.department(&org_deleted, "Support");
    let channel_deleted = scenario.without_assistant(
        &org_deleted,
        json!({ "department_id": dept_deleted.id.to_string() }),
    );
    store
        .departments()
        .delete(org_deleted.id, dept_deleted.id)
        .expect("deletes the department");
    let received_deleted = store
        .inbox()
        .receive_from_channel(
            org_deleted.id,
            entry(
                id_of(&channel_deleted),
                channel_deleted.agent_id,
                no_assistant(dept_deleted.id),
                "5511999990003",
                "MSG-DELETED",
            ),
        )
        .expect("the deleted department never fails the inbound");
    let deleted_conversation = store
        .conversations()
        .get(org_deleted.id, received_deleted.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(deleted_conversation.status, ConversationStatus::Transferred);
    assert_eq!(deleted_conversation.target_department, None);
}

#[test]
fn channel_without_a_department_stays_in_the_queue_without_one() {
    let scenario = Scenario::new("no-department");
    let store = scenario.store();
    let org = scenario.org("no-department");
    let channel = scenario.without_assistant(&org, json!({}));
    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(
                id_of(&channel),
                channel.agent_id,
                InboundRouting::NoAssistant { department: None },
                "5511999990004",
                "MSG-NO-DEPT",
            ),
        )
        .expect("receives without a department");
    let conversation = store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.target_department, None);
    assert_eq!(conversation.agent_id, channel.agent_id);
    assert_eq!(turns_of(&scenario, org.id, conversation.id), 0);
}

#[test]
fn channel_with_assistant_keeps_open_conversation_and_pending_inbox() {
    let scenario = Scenario::new("assistant-regression");
    let store = scenario.store();
    let org = scenario.org("assistant");
    let agent = scenario.agent(&org, "sales");
    let channel = scenario.with_assistant(&org, &agent, json!({}));
    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(
                id_of(&channel),
                agent.id,
                InboundRouting::Assistant,
                "5511999990005",
                "MSG-ASSIST",
            ),
        )
        .expect("receives with an assistant");
    assert_eq!(received.situation, Received::New);
    assert_eq!(received.item.processed_at, None);
    let pending = store
        .inbox()
        .list_pending(org.id, 50)
        .expect("lists pending");
    assert_eq!(pending.len(), 1);
    let conversation = store
        .conversations()
        .get(org.id, received.message.conversation_id)
        .expect("reads the conversation");
    assert_eq!(conversation.status, ConversationStatus::Open);
    assert_eq!(conversation.agent_id, agent.id);
    let case = store
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("reads the case")
        .expect("the case is opened");
    assert_eq!(case.agent_id, agent.id);
}

#[test]
fn handback_and_reopen_to_open_refuse_anchor_conversations_without_writing() {
    let scenario = Scenario::new("guards");
    let store = scenario.store();
    let org = scenario.org("guards");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(&org, json!({ "department_id": dept.id.to_string() }));
    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(
                id_of(&channel),
                channel.agent_id,
                no_assistant(dept.id),
                "5511999990006",
                "MSG-GUARD",
            ),
        )
        .expect("receives the customer message");
    let conversation = received.message.conversation_id;

    let before = scenario.snapshot(org.id, conversation);
    let error = store
        .conversations()
        .handback_audited(org.id, conversation, "token".to_owned())
        .expect_err("handback is refused on an unassigned anchor conversation");
    assert_conversation_without_assistant(error, conversation);
    scenario.assert_untouched(org.id, conversation, &before);

    let taken = store
        .conversations()
        .takeover_audited(org.id, conversation, "user:ana".to_owned())
        .expect("a human can take over the anchor conversation");
    assert_eq!(taken.status, ConversationStatus::Transferred);
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));

    let before = scenario.snapshot(org.id, conversation);
    let error = store
        .conversations()
        .handback_audited(org.id, conversation, "user:ana".to_owned())
        .expect_err("handback is refused on an assigned anchor conversation");
    assert_conversation_without_assistant(error, conversation);
    scenario.assert_untouched(org.id, conversation, &before);

    let error = store
        .conversations()
        .reopen_audited(org.id, conversation, taken.version, "token".to_owned())
        .expect_err("reopen to open is refused on an anchor conversation");
    assert_conversation_without_assistant(error, conversation);
    scenario.assert_untouched(org.id, conversation, &before);
}

#[test]
fn closed_anchor_reopens_transferred_on_customer_message_and_manual_reopen() {
    let scenario = Scenario::new("reopen");
    let store = scenario.store();
    let org = scenario.org("reopen");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(&org, json!({ "department_id": dept.id.to_string() }));
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let routing = no_assistant(dept.id);
    let peer = "5511999990007";
    let first = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(integration, anchor, routing, peer, "MSG-CLOSE-1"),
        )
        .expect("receives the first message");
    let conversation = first.message.conversation_id;
    let opened = store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the open conversation");
    scenario.advance();
    store
        .conversations()
        .close_audited(org.id, conversation, opened.version, "token".to_owned())
        .expect("closes the conversation");
    let closed = store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the closed conversation");
    assert_eq!(closed.status, ConversationStatus::Closed);
    let closed_case = store
        .cases()
        .by_conversation(org.id, conversation)
        .expect("reads the closed case")
        .expect("the case exists");
    assert_eq!(closed_case.status, RecordStatus::Closed);

    scenario.advance();
    let resumed = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(integration, anchor, routing, peer, "MSG-CLOSE-2"),
        )
        .expect("the customer message reopens the conversation");
    assert_eq!(resumed.situation, Received::New);
    assert_eq!(
        resumed.item.processed_at,
        Some(scenario.now.load(Ordering::SeqCst))
    );
    assert_eq!(resumed.message.conversation_id, conversation);
    let reopened = store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the reopened conversation");
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.agent_id, anchor);
    assert_eq!(reopened.target_department, Some(dept.id));
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let reopened_case = store
        .cases()
        .by_conversation(org.id, conversation)
        .expect("reads the reopened case")
        .expect("the case exists");
    assert_eq!(reopened_case.status, RecordStatus::Open);
    assert_eq!(turns_of(&scenario, org.id, conversation), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(store.inbox().count_pending(org.id).unwrap(), 0);

    scenario.advance();
    store
        .conversations()
        .close_audited(org.id, conversation, reopened.version, "token".to_owned())
        .expect("closes the conversation again");
    let closed_again = store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the closed conversation");
    let manual = store
        .conversations()
        .reopen_audited(
            org.id,
            conversation,
            closed_again.version,
            "token".to_owned(),
        )
        .expect("manual reopen of a closed anchor conversation");
    assert_eq!(manual.status, ConversationStatus::Transferred);
    assert_eq!(manual.agent_id, anchor);
    assert_eq!(manual.target_department, Some(dept.id));
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let manual_case = store
        .cases()
        .by_conversation(org.id, conversation)
        .expect("reads the case")
        .expect("the case exists");
    assert_eq!(manual_case.status, RecordStatus::Open);
    assert_eq!(turns_of(&scenario, org.id, conversation), 0);
    let audit = store
        .audit()
        .list(org.id, Page::with_limit(50))
        .expect("reads the audit");
    let manual_audit = audit
        .iter()
        .find(|entry| entry.action == "reopen" && entry.actor_kind == "admin_token")
        .expect("the manual reopen is audited");
    let detail: Value = serde_json::from_str(&manual_audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "manual");
}

#[test]
fn closing_without_a_case_copies_the_anchor_agent() {
    let scenario = Scenario::new("close-without-case");
    let store = scenario.store();
    let org = scenario.org("no-case");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(&org, json!({ "department_id": dept.id.to_string() }));
    let anchor = channel.agent_id;
    let conversation_id = ConversationId::generate();
    scenario
        .connection()
        .execute(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 target_department_id, summary, version, created_at, updated_at, last_message_at)
             VALUES (?1, ?2, ?3, ?4, 'whatsapp', '5511999990008', 'transferred', ?5, NULL, 1,
                     ?6, ?6, NULL)",
            rusqlite::params![
                conversation_id.to_string(),
                org.id.to_string(),
                anchor.to_string(),
                id_of(&channel).to_string(),
                dept.id.to_string(),
                NOW
            ],
        )
        .expect("inserts the anchor conversation without a case");
    assert_eq!(
        store
            .cases()
            .by_conversation(org.id, conversation_id)
            .expect("reads the case"),
        None
    );
    scenario.advance();
    store
        .conversations()
        .close_audited(org.id, conversation_id, 1, "token".to_owned())
        .expect("closes the conversation");
    let case = store
        .cases()
        .by_conversation(org.id, conversation_id)
        .expect("reads the closed case")
        .expect("closing creates the closed case");
    assert_eq!(case.status, RecordStatus::Closed);
    assert_eq!(case.agent_id, anchor);
    let conversation = store
        .conversations()
        .get(org.id, conversation_id)
        .expect("reads the closed conversation");
    assert_eq!(conversation.status, ConversationStatus::Closed);
    assert_eq!(conversation.agent_id, anchor);
}

#[test]
fn operation_by_agent_excludes_reserved_anchors() {
    let scenario = Scenario::new("operation");
    let store = scenario.store();
    let org = scenario.org("operation");
    let regular = scenario.agent(&org, "sales");
    let channel = scenario.without_assistant(&org, json!({}));
    let anchor = channel.agent_id;
    for agent in [anchor, regular.id] {
        store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(format!("peer-{agent}")),
                    target_department: None,
                },
            )
            .expect("creates the conversation");
    }
    let snapshot = store
        .conversations()
        .operation(org.id, "user:ana", Some("user:ana"), None)
        .expect("reads the operation snapshot");
    assert_eq!(snapshot.ai.by_agent.len(), 1);
    assert_eq!(snapshot.ai.by_agent[0].agent_id, regular.id);
    assert_eq!(snapshot.ai.by_agent[0].count, 1);
}

#[test]
fn queue_filter_finds_the_anchor_conversation_in_its_department() {
    let scenario = Scenario::new("queue-filter");
    let store = scenario.store();
    let org = scenario.org("queue-filter");
    let dept = scenario.department(&org, "Support");
    let channel = scenario.without_assistant(&org, json!({ "department_id": dept.id.to_string() }));
    let received = store
        .inbox()
        .receive_from_channel(
            org.id,
            entry(
                id_of(&channel),
                channel.agent_id,
                no_assistant(dept.id),
                "5511999990009",
                "MSG-QUEUE",
            ),
        )
        .expect("receives the customer message");
    let filter = FilterConversations {
        queue: true,
        department: Some(dept.id),
        ..FilterConversations::default()
    };
    let waiting = store
        .conversations()
        .list_filter(org.id, &filter, Page::with_limit(50))
        .expect("lists the queue");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, received.message.conversation_id);
}
