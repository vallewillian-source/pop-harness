use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, Case, Conversation, ConversationAssignment, ConversationStatus,
    Department, FilterConversations, HumanMessageOutcome, IntegrationOwner, NewAgent,
    NewChannelInboxItem, NewDepartment, NewDeviceMessage, NewHumanMessage, NewOrg, Org, Page,
    Received, Store,
};
use poph_types::{ConversationId, IntegrationId, OrgId, RecordStatus};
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
            "poph-member-inbound-{label}-{}-{n}",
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

    fn member(&self, org: &Org, actor: &str) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org.id,
                IntegrationOwner::Member(actor.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the member-owned channel")
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn conversation(&self, org: OrgId, id: ConversationId) -> Conversation {
        self.store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation")
    }

    fn case(&self, org: OrgId, id: ConversationId) -> Case {
        self.store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case")
            .expect("the case exists")
    }

    fn turns_of(&self, org: OrgId, id: ConversationId) -> i64 {
        self.connection()
            .query_row(
                "SELECT COUNT(*) FROM turns WHERE org_id = ?1 AND conversation_id = ?2",
                rusqlite::params![org.to_string(), id.to_string()],
                |row| row.get(0),
            )
            .expect("counts the turns")
    }

    fn events_of(&self, org: OrgId, id: ConversationId) -> Vec<poph_store::OrgEvent> {
        self.store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("reads the org events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(id))
            .collect()
    }

    fn close(&self, org: OrgId, id: ConversationId) -> Conversation {
        let current = self.conversation(org, id);
        let closed = self
            .store()
            .conversations()
            .close_audited(org, id, current.version, "token".to_owned())
            .expect("closes the conversation");
        assert_eq!(closed.status, ConversationStatus::Closed);
        closed
    }

    fn set_inactive(&self, org: OrgId, actor: &str) {
        self.connection()
            .execute(
                "INSERT INTO actor_offboarding_state
                    (org_id, actor_id, cutoff_at, inactive_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3, ?3)",
                rusqlite::params![org.to_string(), actor, NOW],
            )
            .expect("records the actor as inactive");
    }

    fn set_owner(&self, org: OrgId, integration: IntegrationId, actor: &str) {
        self.connection()
            .execute(
                "UPDATE integrations
                    SET owner_actor_id = ?3, version = version + 1
                  WHERE org_id = ?1 AND id = ?2",
                rusqlite::params![org.to_string(), integration.to_string(), actor],
            )
            .expect("repoints the channel owner");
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

fn entry(integration: IntegrationId, peer: &str, external_id: &str) -> NewChannelInboxItem {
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

fn device(
    integration: IntegrationId,
    peer: &str,
    external_id: &str,
    text: &str,
) -> NewDeviceMessage {
    NewDeviceMessage {
        integration_id: integration,
        channel: "whatsapp".to_owned(),
        peer: peer.to_owned(),
        external_id: external_id.to_owned(),
        text: text.to_owned(),
        media: None,
        occurred_at: 1_795_177_000_000,
    }
}

fn kind_count(events: &[poph_store::OrgEvent], kind: &str) -> usize {
    events.iter().filter(|event| event.kind == kind).count()
}

fn reopen_audit_count(scenario: &Scenario) -> i64 {
    scenario
        .count("SELECT COUNT(*) FROM audit_log WHERE action = 'reopen' AND entity = 'conversation'")
}

#[test]
fn new_inbound_on_member_channel_assigns_the_owner_without_a_turn() {
    let scenario = Scenario::new("new");
    let store = scenario.store();
    let org = scenario.org("new");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    assert!(!channel.has_assistant);
    assert_eq!(channel.owner_kind(), "member");

    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990100", "MSG-1"))
        .expect("receives the customer message");
    assert_eq!(received.situation, Received::New);
    assert_eq!(received.item.received_at, NOW);
    assert_eq!(received.item.processed_at, Some(NOW));
    assert!(store.inbox().list_pending(org.id, 50).unwrap().is_empty());
    assert_eq!(store.inbox().count_pending(org.id).unwrap(), 0);

    let conversation = scenario.conversation(org.id, received.message.conversation_id);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, None);
    assert_eq!(conversation.channel, "whatsapp");
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
    assert_eq!(assignment.assigned_at, Some(NOW));

    let case = scenario.case(org.id, conversation.id);
    assert_eq!(case.status, RecordStatus::Open);
    assert_eq!(case.agent_id, anchor);

    assert_eq!(scenario.turns_of(org.id, conversation.id), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .unwrap(),
        1
    );

    let events = scenario.events_of(org.id, conversation.id);
    assert_eq!(kind_count(&events, "message.created"), 1);
    assert_eq!(kind_count(&events, "conversation.updated"), 1);
    let updated = events
        .iter()
        .find(|event| event.kind == "conversation.updated")
        .expect("conversation.updated event");
    let payload: Value = serde_json::from_str(&updated.payload).expect("event payload");
    assert_eq!(payload["status"], "transferred");
    assert_eq!(payload["assignee_id"], "user:alice");
    assert!(payload["target_department_id"].is_null());
}

#[test]
fn duplicate_delivery_does_not_create_a_second_conversation_or_message() {
    let scenario = Scenario::new("duplicate");
    let store = scenario.store();
    let org = scenario.org("duplicate");
    let channel = scenario.member(&org, "user:alice");
    let integration = id_of(&channel);
    let peer = "5511999990101";
    let first = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("receives the first message");
    let conversation = first.message.conversation_id;
    let events_before = scenario.events_of(org.id, conversation).len();

    let duplicate = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("answers the duplicate");
    assert_eq!(duplicate.situation, Received::Duplicate);
    assert_eq!(duplicate.message.id, first.message.id);
    assert_eq!(duplicate.message.conversation_id, conversation);
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, Page::with_limit(50))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store.messages().count_rows(org.id, conversation).unwrap(),
        1
    );
    assert_eq!(
        scenario.events_of(org.id, conversation).len(),
        events_before
    );
    assert_eq!(
        scenario
            .assignment(org.id, conversation)
            .assignee_id
            .as_deref(),
        Some("user:alice")
    );
    assert_eq!(scenario.turns_of(org.id, conversation), 0);
}

#[test]
fn open_conversation_is_reused_and_keeps_a_prior_reassignment() {
    let scenario = Scenario::new("reuse");
    let store = scenario.store();
    let org = scenario.org("reuse");
    let channel = scenario.member(&org, "user:alice");
    let integration = id_of(&channel);
    let peer = "5511999990102";
    let first = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("receives the first message");
    let conversation = first.message.conversation_id;
    scenario.advance();
    let assigned_at = scenario.advance();
    scenario
        .connection()
        .execute(
            "UPDATE conversations SET assignee_id = 'user:bob', assigned_at = ?1 WHERE id = ?2",
            rusqlite::params![assigned_at, conversation.to_string()],
        )
        .expect("reassigns the conversation");

    scenario.advance();
    let second = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-2"))
        .expect("receives the second message");
    assert_eq!(second.message.conversation_id, conversation);
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, Page::with_limit(50))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store.messages().count_rows(org.id, conversation).unwrap(),
        2
    );
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:bob"));
    assert_eq!(assignment.assigned_at, Some(assigned_at));
    let conversation_row = scenario.conversation(org.id, conversation);
    assert_eq!(conversation_row.status, ConversationStatus::Transferred);
    assert_eq!(conversation_row.target_department, None);
    assert_eq!(scenario.turns_of(org.id, conversation), 0);
}

#[test]
fn closed_personal_of_previous_owner_stays_closed_and_new_owner_gets_a_new_personal() {
    let scenario = Scenario::new("customer-owner-change");
    let store = scenario.store();
    let org = scenario.org("customer-owner-change");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let peer = "5511999990103";
    let first = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("receives the first message");
    let previous = first.message.conversation_id;
    assert_eq!(
        scenario
            .conversation(org.id, previous)
            .personal_owner_id
            .as_deref(),
        Some("user:alice")
    );
    scenario.close(org.id, previous);
    assert_eq!(scenario.case(org.id, previous).status, RecordStatus::Closed);
    let audits_before = reopen_audit_count(&scenario);

    scenario.set_owner(org.id, integration, "user:bob");
    let received_at = scenario.advance();
    let second = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-2"))
        .expect("creates the new owner personal");
    assert_eq!(second.situation, Received::New);
    assert_eq!(second.item.processed_at, Some(received_at));
    let current = second.message.conversation_id;
    assert_ne!(current, previous);

    let previous_after = scenario.conversation(org.id, previous);
    assert_eq!(previous_after.status, ConversationStatus::Closed);
    assert_eq!(
        previous_after.personal_owner_id.as_deref(),
        Some("user:alice")
    );
    assert_eq!(scenario.case(org.id, previous).status, RecordStatus::Closed);
    assert_eq!(store.messages().count_rows(org.id, previous).unwrap(), 1);

    let created = scenario.conversation(org.id, current);
    assert_eq!(created.status, ConversationStatus::Transferred);
    assert_eq!(created.agent_id, anchor);
    assert_eq!(created.personal_owner_id.as_deref(), Some("user:bob"));
    assert_eq!(created.target_department, None);
    let assignment = scenario.assignment(org.id, current);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:bob"));
    assert_eq!(assignment.assigned_at, Some(received_at));
    let case = scenario.case(org.id, current);
    assert_eq!(case.status, RecordStatus::Open);
    assert_eq!(case.agent_id, anchor);
    assert_eq!(reopen_audit_count(&scenario), audits_before);
    assert_eq!(scenario.turns_of(org.id, current), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(store.inbox().count_pending(org.id).unwrap(), 0);
    assert_eq!(store.messages().count_rows(org.id, current).unwrap(), 1);
}

#[test]
fn manual_reopen_of_closed_member_conversation_assigns_the_conversation_owner() {
    let scenario = Scenario::new("manual-reopen");
    let store = scenario.store();
    let org = scenario.org("manual-reopen");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990104", "MSG-1"))
        .expect("receives the message");
    let conversation = received.message.conversation_id;
    let closed = scenario.close(org.id, conversation);
    scenario.set_owner(org.id, integration, "user:bob");
    let reopened_at = scenario.advance();
    let reopened = store
        .conversations()
        .reopen_audited(org.id, conversation, closed.version, "token".to_owned())
        .expect("manual reopen");
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.agent_id, anchor);
    assert_eq!(reopened.target_department, None);
    assert_eq!(
        reopened.personal_owner_id.as_deref(),
        Some("user:alice"),
        "the previous owner keeps the conversation"
    );
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
    assert_eq!(assignment.assigned_at, Some(reopened_at));
    assert_eq!(
        scenario.case(org.id, conversation).status,
        RecordStatus::Open
    );
    assert_eq!(scenario.turns_of(org.id, conversation), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
}

#[test]
fn human_message_reopens_closed_member_conversation_to_the_sender() {
    let scenario = Scenario::new("human-reopen");
    let store = scenario.store();
    let org = scenario.org("human-reopen");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990105", "MSG-1"))
        .expect("receives the message");
    let conversation = received.message.conversation_id;
    scenario.close(org.id, conversation);
    let reopened_at = scenario.advance();
    let outcome = store
        .messages()
        .register_response_human_message(
            org.id,
            conversation,
            NewHumanMessage {
                client_message_id: "human-1",
                raw_text: "I am taking this one",
                sent_text: "**[Ana]**: I am taking this one",
                author_id: "user:ana",
                author_name: "Ana",
                attachment_ids: &[],
            },
            None,
        )
        .expect("records the human message");
    let HumanMessageOutcome::Stored(recording) = outcome else {
        panic!("expected a stored human message, got {outcome:?}");
    };
    assert!(recording.reopened);
    let reopened = scenario.conversation(org.id, conversation);
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.agent_id, anchor);
    assert_eq!(reopened.target_department, None);
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));
    assert_eq!(assignment.assigned_at, Some(reopened_at));
    assert_eq!(
        scenario.case(org.id, conversation).status,
        RecordStatus::Open
    );
    assert_eq!(scenario.turns_of(org.id, conversation), 0);
}

#[test]
fn owner_offboarded_before_inbound_lands_unassigned_and_succeeds() {
    let scenario = Scenario::new("offboarded");
    let store = scenario.store();
    let org = scenario.org("offboarded");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    scenario
        .store()
        .actor_offboarding()
        .apply(org.id, "offboard-1", "user:alice", NOW + 100)
        .expect("offboards the owner");
    let owner_after: Option<String> = scenario
        .connection()
        .query_row(
            "SELECT owner_actor_id FROM integrations WHERE id = ?1",
            [integration.to_string()],
            |row| row.get(0),
        )
        .expect("reads the released owner");
    assert_eq!(owner_after, None);

    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990106", "MSG-1"))
        .expect("the inbound still succeeds");
    assert_eq!(received.situation, Received::New);
    assert_eq!(received.item.processed_at, Some(NOW));
    let conversation = scenario.conversation(org.id, received.message.conversation_id);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.target_department, None);
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    assert_eq!(scenario.case(org.id, conversation.id).agent_id, anchor);
    assert_eq!(scenario.turns_of(org.id, conversation.id), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
}

#[test]
fn offboarded_owner_personal_stays_closed_and_customer_message_creates_company_conversation() {
    let scenario = Scenario::new("released-reopen");
    let store = scenario.store();
    let org = scenario.org("released-reopen");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let peer = "5511999990107";
    let first = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("receives the first message");
    let previous = first.message.conversation_id;
    scenario.close(org.id, previous);
    scenario
        .store()
        .actor_offboarding()
        .apply(org.id, "offboard-2", "user:alice", NOW + 100)
        .expect("offboards the owner");

    scenario.advance();
    let second = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-2"))
        .expect("creates the company conversation");
    let current = second.message.conversation_id;
    assert_ne!(current, previous);
    let previous_after = scenario.conversation(org.id, previous);
    assert_eq!(previous_after.status, ConversationStatus::Closed);
    assert_eq!(
        previous_after.personal_owner_id.as_deref(),
        Some("user:alice")
    );
    let reopened = scenario.conversation(org.id, current);
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    assert_eq!(reopened.agent_id, anchor);
    assert_eq!(reopened.personal_owner_id, None);
    assert_eq!(reopened.target_department, None);
    let assignment = scenario.assignment(org.id, current);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    assert_eq!(scenario.turns_of(org.id, current), 0);

    let closed = scenario.close(org.id, current);
    let manual = store
        .conversations()
        .reopen_audited(org.id, current, closed.version, "token".to_owned())
        .expect("manual reopen still succeeds");
    assert_eq!(manual.status, ConversationStatus::Transferred);
    assert_eq!(scenario.assignment(org.id, current).assignee_id, None);
    assert_eq!(scenario.turns_of(org.id, current), 0);
}

#[test]
fn inactive_owner_still_named_by_the_channel_falls_back_to_unassigned() {
    let scenario = Scenario::new("inactive");
    let store = scenario.store();
    let org = scenario.org("inactive");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    scenario.set_inactive(org.id, "user:alice");
    let stored_owner: Option<String> = scenario
        .connection()
        .query_row(
            "SELECT owner_actor_id FROM integrations WHERE id = ?1",
            [integration.to_string()],
            |row| row.get(0),
        )
        .expect("reads the integration owner");
    assert_eq!(stored_owner.as_deref(), Some("user:alice"));

    let peer = "5511999990108";
    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-1"))
        .expect("the inbound never fails on an inactive owner");
    let conversation = received.message.conversation_id;
    let row = scenario.conversation(org.id, conversation);
    assert_eq!(row.status, ConversationStatus::Transferred);
    assert_eq!(row.agent_id, anchor);
    assert_eq!(row.target_department, None);
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    scenario.close(org.id, conversation);
    scenario.advance();
    let reopened = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, peer, "MSG-2"))
        .expect("reopens the conversation");
    assert_eq!(reopened.message.conversation_id, conversation);
    assert_eq!(
        scenario.conversation(org.id, conversation).status,
        ConversationStatus::Transferred
    );
    let assignment = scenario.assignment(org.id, conversation);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    assert_eq!(scenario.turns_of(org.id, conversation), 0);

    let device = store
        .inbox()
        .receive_from_device(
            org.id,
            device(integration, "5511999990109", "MSG-DEV-1", "typed"),
        )
        .expect("records the device message");
    assert_eq!(device.situation, Received::New);
    let device_conversation = scenario.conversation(org.id, device.conversation);
    assert_eq!(device_conversation.status, ConversationStatus::Transferred);
    assert_eq!(
        scenario.assignment(org.id, device.conversation).assignee_id,
        None
    );
    assert_eq!(scenario.turns_of(org.id, device.conversation), 0);
}

#[test]
fn device_message_on_member_channel_keeps_the_owner_assignee_and_zero_turns() {
    let scenario = Scenario::new("device");
    let store = scenario.store();
    let org = scenario.org("device");
    let channel = scenario.member(&org, "user:alice");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let peer = "5511999990110";

    let received = store
        .inbox()
        .receive_from_device(
            org.id,
            device(integration, peer, "MSG-DEV-1", "typed on the phone"),
        )
        .expect("records the device message");
    assert_eq!(received.situation, Received::New);
    assert!(!received.echo);
    assert_eq!(received.message.direction.as_text(), "out");
    assert_eq!(received.message.origin.as_text(), "device");
    let conversation = scenario.conversation(org.id, received.conversation);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.integration_id, Some(integration));
    assert_eq!(conversation.target_department, None);
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
    assert_eq!(assignment.assigned_at, Some(NOW));
    assert_eq!(scenario.case(org.id, conversation.id).agent_id, anchor);
    assert_eq!(scenario.turns_of(org.id, conversation.id), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM inbox"), 0);

    scenario.advance();
    let second = store
        .inbox()
        .receive_from_device(org.id, device(integration, peer, "MSG-DEV-2", "another"))
        .expect("records the second device message");
    assert_eq!(second.conversation, conversation.id);
    assert_eq!(
        scenario
            .assignment(org.id, conversation.id)
            .assignee_id
            .as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .unwrap(),
        2
    );

    let repeated = store
        .inbox()
        .receive_from_device(org.id, device(integration, peer, "MSG-DEV-2", "another"))
        .expect("answers the repeated device message");
    assert_eq!(repeated.situation, Received::Duplicate);
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .unwrap(),
        2
    );
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, Page::with_limit(50))
            .unwrap()
            .len(),
        1
    );

    scenario.close(org.id, conversation.id);
    let reopened_at = scenario.advance();
    let reopened = store
        .inbox()
        .receive_from_device(
            org.id,
            device(integration, peer, "MSG-DEV-3", "after closing"),
        )
        .expect("the device message reopens the conversation");
    assert_eq!(reopened.situation, Received::New);
    assert_eq!(reopened.conversation, conversation.id);
    let row = scenario.conversation(org.id, conversation.id);
    assert_eq!(row.status, ConversationStatus::Transferred);
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
    assert_eq!(assignment.assigned_at, Some(reopened_at));
    assert_eq!(scenario.turns_of(org.id, conversation.id), 0);
    assert_eq!(scenario.count("SELECT COUNT(*) FROM outbox"), 0);
}

#[test]
fn assistant_channel_keeps_open_conversation_and_pending_inbox() {
    let scenario = Scenario::new("assistant-regression");
    let store = scenario.store();
    let org = scenario.org("assistant-regression");
    let agent = scenario.agent(&org, "sales");
    let channel = store
        .create_org_integration(
            org.id,
            IntegrationOwner::Agent(agent.id),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the assistant channel");
    let integration = id_of(&channel);
    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990111", "MSG-A-1"))
        .expect("receives with an assistant");
    assert_eq!(received.situation, Received::New);
    assert_eq!(received.item.processed_at, None);
    assert_eq!(store.inbox().list_pending(org.id, 50).unwrap().len(), 1);
    let conversation = scenario.conversation(org.id, received.message.conversation_id);
    assert_eq!(conversation.status, ConversationStatus::Open);
    assert_eq!(conversation.agent_id, agent.id);
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let case = scenario.case(org.id, conversation.id);
    assert_eq!(case.agent_id, agent.id);
}

#[test]
fn ownerless_anchor_channel_keeps_transferred_unassigned_and_queue_filter() {
    let scenario = Scenario::new("ownerless-regression");
    let store = scenario.store();
    let org = scenario.org("ownerless-regression");
    let department = scenario.department(&org, "Support");
    let channel = store
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "department_id": department.id.to_string() }),
            None,
        )
        .expect("creates the channel without an assistant");
    let anchor = channel.agent_id;
    let integration = id_of(&channel);
    let received = store
        .inbox()
        .receive_from_channel(org.id, entry(integration, "5511999990112", "MSG-N-1"))
        .expect("receives on the ownerless channel");
    assert_eq!(received.item.processed_at, Some(NOW));
    let conversation = scenario.conversation(org.id, received.message.conversation_id);
    assert_eq!(conversation.status, ConversationStatus::Transferred);
    assert_eq!(conversation.agent_id, anchor);
    assert_eq!(conversation.target_department, Some(department.id));
    let assignment = scenario.assignment(org.id, conversation.id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
    let filter = FilterConversations {
        queue: true,
        department: Some(department.id),
        ..FilterConversations::default()
    };
    let waiting = store
        .conversations()
        .list_filter(org.id, &filter, Page::with_limit(50))
        .expect("lists the queue");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, conversation.id);
    assert_eq!(scenario.turns_of(org.id, conversation.id), 0);
}
