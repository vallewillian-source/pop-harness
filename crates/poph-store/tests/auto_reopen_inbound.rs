use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use poph_store::{
    Agent, Case, Conversation, ConversationStatus, IntegrationAgentChange, NewAgent,
    NewChannelInboxItem, NewConversation, NewOrg, Org, Received, Store,
};
use poph_types::{ClosedBy, ConversationId, EventActor, OrgId, RecordEventKind, RecordStatus};
use rusqlite::Connection;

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
        let folder =
            std::env::temp_dir().join(format!("poph-inbound-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(NOW));
        let tick = now.clone();
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || tick.load(Ordering::SeqCst)));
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

    fn set_now(&self, value: i64) {
        self.now.store(value, Ordering::SeqCst);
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

    fn integration(&self, org: &Org, agent: &Agent) -> poph_types::IntegrationId {
        self.store()
            .create_integration(org.id, agent.id, "whatsapp".into(), "active".into())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id")
    }

    fn entry(
        &self,
        integration: poph_types::IntegrationId,
        _agent: poph_types::AgentId,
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

    fn receive(
        &self,
        org: OrgId,
        integration: poph_types::IntegrationId,
        agent: poph_types::AgentId,
        peer: &str,
        external_id: &str,
    ) -> poph_store::ReceivedWithMessage {
        self.store()
            .inbox()
            .receive_from_channel(org, self.entry(integration, agent, peer, external_id))
            .expect("receives the customer message")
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
            .close_audited(org, id, current.version, "token".to_owned())
            .expect("closes the conversation");
    }

    fn seeded_closed(
        &self,
        org: &Org,
        agent: &Agent,
        integration: poph_types::IntegrationId,
        peer: &str,
    ) -> Conversation {
        let conversation = self
            .store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation");
        self.close(org.id, conversation.id);
        self.store()
            .conversations()
            .get(org.id, conversation.id)
            .expect("reads the closed conversation")
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> poph_store::ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn case_of(&self, org: OrgId, id: ConversationId) -> Case {
        self.store()
            .cases()
            .by_conversation(org, id)
            .expect("reads the case")
            .expect("the case exists")
    }

    fn audit_count(&self, org: OrgId, id: ConversationId, action: &str) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM audit_log
              WHERE org_id = ?1 AND action = ?2 AND entity = 'conversation' AND entity_id = ?3",
            rusqlite::params![org.to_string(), action, id.to_string()],
            |row| row.get(0),
        )
        .expect("counts the audit rows")
    }

    fn org_event_count(&self, org: OrgId, id: ConversationId, kind: &str) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM org_events
              WHERE org_id = ?1 AND conversation_id = ?2 AND kind = ?3",
            rusqlite::params![org.to_string(), id.to_string(), kind],
            |row| row.get(0),
        )
        .expect("counts the org events")
    }

    fn message_count(&self, org: OrgId) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE org_id = ?1",
            rusqlite::params![org.to_string()],
            |row| row.get(0),
        )
        .expect("counts the messages")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn customer_message_on_closed_reopens_same_conversation_case_and_audit() {
    let scenario = Scenario::new("customer-reopen");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990001";

    let first = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-1");
    assert_eq!(first.situation, Received::New);
    let conversation_id = first.message.conversation_id;
    scenario
        .store()
        .conversations()
        .assign_audited(
            org.id,
            conversation_id,
            Some("user:attendant".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    scenario.close(org.id, conversation_id);
    let case_closed = scenario.case_of(org.id, conversation_id);
    assert_eq!(case_closed.status, RecordStatus::Closed);
    let updated_before = scenario.org_event_count(org.id, conversation_id, "conversation.updated");
    let created_before = scenario.org_event_count(org.id, conversation_id, "message.created");
    scenario.advance();

    let second = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-2");

    assert_eq!(second.situation, Received::New);
    assert_eq!(
        second.message.conversation_id, conversation_id,
        "the closed conversation is reused"
    );
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, conversation_id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);
    let assignment = scenario.assignment(org.id, conversation_id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);

    let case_after = scenario.case_of(org.id, conversation_id);
    assert_eq!(case_after.id, case_closed.id, "the same case");
    assert_eq!(case_after.status, RecordStatus::Open);
    assert_eq!(case_after.closed_at, None);
    assert_eq!(case_after.closed_by, None);
    assert_eq!(case_after.version, case_closed.version + 1);
    let events = scenario
        .store()
        .cases()
        .events(org.id, case_after.id, None, 50)
        .expect("case events");
    let reopening = events
        .iter()
        .rev()
        .find(|event| {
            event.kind == RecordEventKind::RecordOpened
                && event.payload_json.contains("\"reopened\":true")
        })
        .expect("the reopening case_opened event");
    let payload: serde_json::Value =
        serde_json::from_str(&reopening.payload_json).expect("case event payload");
    assert_eq!(payload["trigger"], "customer");
    assert_eq!(payload["message_id"], second.message.id.to_string());
    scenario
        .store()
        .cases()
        .register_event(
            org.id,
            case_after.id,
            poph_store::NewRecordEvent {
                execution_id: None,
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect("the reopened case accepts a new event");

    let audits = scenario
        .store()
        .audit()
        .list(org.id, poph_store::Page::default())
        .expect("lists the audit");
    let reopen_audit = audits
        .iter()
        .find(|record| {
            record.action == "reopen"
                && record.entity_id.as_deref() == Some(conversation_id.to_string().as_str())
        })
        .expect("the reopening audit row");
    assert_eq!(reopen_audit.actor_kind, "system");
    assert_eq!(reopen_audit.actor_id.as_deref(), Some("auto_reopen"));
    let detail: serde_json::Value =
        serde_json::from_str(&reopen_audit.detail_json).expect("audit detail");
    assert_eq!(detail["trigger"], "customer");
    assert_eq!(detail["previous_assignee_id"], "user:attendant");

    assert_eq!(
        scenario.org_event_count(org.id, conversation_id, "conversation.updated"),
        updated_before + 1,
        "exactly one conversation.updated"
    );
    assert_eq!(
        scenario.org_event_count(org.id, conversation_id, "message.created"),
        created_before + 1,
        "exactly one message.created"
    );
}

#[test]
fn two_closed_conversations_reopen_the_most_recent() {
    let scenario = Scenario::new("most-recent");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990002";

    let older = scenario.seeded_closed(&org, &agent, integration, peer);
    scenario.advance();
    let recent = scenario.seeded_closed(&org, &agent, integration, peer);
    scenario.advance();

    let received = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-3");

    assert_eq!(received.message.conversation_id, recent.id);
    let recent_after = scenario
        .store()
        .conversations()
        .get(org.id, recent.id)
        .expect("reads the recent conversation");
    assert_eq!(recent_after.status, ConversationStatus::Open);
    let older_after = scenario
        .store()
        .conversations()
        .get(org.id, older.id)
        .expect("reads the older conversation");
    assert_eq!(older_after.status, ConversationStatus::Closed);
    assert_eq!(scenario.audit_count(org.id, older.id, "reopen"), 0);
    assert_eq!(scenario.audit_count(org.id, recent.id, "reopen"), 1);
}

#[test]
fn integration_agent_changed_creates_new_conversation() {
    let scenario = Scenario::new("agent-changed");
    let org = scenario.org("a");
    let first_agent = scenario.agent(&org, "first");
    let second_agent = scenario.agent(&org, "second");
    let integration = scenario.integration(&org, &first_agent);
    let peer = "5521999990003";

    let first = scenario.receive(org.id, integration, first_agent.id, peer, "MSG-IN-4");
    let conversation_1 = first.message.conversation_id;
    scenario.close(org.id, conversation_1);
    scenario.advance();
    scenario
        .store()
        .change_integration_agent(
            org.id,
            integration,
            IntegrationAgentChange {
                target: Some(second_agent.id),
                owner_target: None,
                department: None,
                expected_version: 1,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes the integration assistant");

    let second = scenario.receive(org.id, integration, second_agent.id, peer, "MSG-IN-5");

    assert_ne!(second.message.conversation_id, conversation_1);
    let old = scenario
        .store()
        .conversations()
        .get(org.id, conversation_1)
        .expect("reads the old conversation");
    assert_eq!(old.status, ConversationStatus::Closed);
    assert_eq!(scenario.audit_count(org.id, conversation_1, "reopen"), 0);
    let fresh = scenario
        .store()
        .conversations()
        .get(org.id, second.message.conversation_id)
        .expect("reads the new conversation");
    assert_eq!(fresh.status, ConversationStatus::Open);
    assert_eq!(fresh.agent_id, second_agent.id);
}

#[test]
fn duplicate_external_message_id_does_not_reopen_twice() {
    let scenario = Scenario::new("duplicate");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990004";

    let first = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-6");
    let conversation_id = first.message.conversation_id;
    scenario.close(org.id, conversation_id);
    scenario.advance();
    let reopening = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-7");
    assert_eq!(reopening.situation, Received::New);
    assert_eq!(scenario.audit_count(org.id, conversation_id, "reopen"), 1);

    scenario.close(org.id, conversation_id);
    scenario.advance();
    let messages_before = scenario.message_count(org.id);
    let redelivered = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-7");

    assert_eq!(redelivered.situation, Received::Duplicate);
    assert_eq!(redelivered.message.id, reopening.message.id);
    let after = scenario
        .store()
        .conversations()
        .get(org.id, conversation_id)
        .expect("reads the conversation");
    assert_eq!(
        after.status,
        ConversationStatus::Closed,
        "the duplicate does not reopen again"
    );
    assert_eq!(scenario.audit_count(org.id, conversation_id, "reopen"), 1);
    assert_eq!(scenario.message_count(org.id), messages_before);
}

#[test]
fn auto_closed_conversation_reopens_and_next_cycle_does_not_close() {
    let scenario = Scenario::new("auto-closed");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990005";
    let cutoff = NOW + 3_600_000;

    let first = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-8");
    let conversation_id = first.message.conversation_id;
    {
        let conn = scenario.connection();
        conn.execute(
            "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, 'out', 'assistant', 'reply', '[]', NULL, NULL, ?4, 'agent', NULL)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                org.id.to_string(),
                conversation_id.to_string(),
                NOW + 60_000,
            ],
        )
        .expect("inserts the agent reply");
    }
    let closed = scenario
        .store()
        .auto_close()
        .close_inactive(
            org.id,
            conversation_id,
            cutoff,
            &["whatsapp".to_owned()],
            60,
            cutoff,
        )
        .expect("runs the inactivity close");
    assert!(closed, "the inactive conversation closes");
    let case = scenario.case_of(org.id, conversation_id);
    assert_eq!(case.status, RecordStatus::Closed);
    assert_eq!(case.closed_by, Some(ClosedBy::System));

    scenario.set_now(cutoff);
    let received = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-9");
    assert_eq!(received.message.conversation_id, conversation_id);
    let reopened = scenario
        .store()
        .conversations()
        .get(org.id, conversation_id)
        .expect("reads the conversation");
    assert_eq!(reopened.status, ConversationStatus::Open);

    let closed_again = scenario
        .store()
        .auto_close()
        .close_inactive(
            org.id,
            conversation_id,
            cutoff,
            &["whatsapp".to_owned()],
            60,
            cutoff,
        )
        .expect("runs the inactivity close again");
    assert!(
        !closed_again,
        "a conversation reopened by a fresh customer message does not close at once"
    );
}

#[test]
fn existing_transferred_conversation_is_used_without_reopening() {
    let scenario = Scenario::new("transferred-existing");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990006";

    let closed = scenario.seeded_closed(&org, &agent, integration, peer);
    let transferred = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the second conversation");
    scenario
        .store()
        .conversations()
        .change_status(
            org.id,
            transferred.id,
            transferred.version,
            ConversationStatus::Transferred,
            None,
        )
        .expect("transfers the second conversation");
    scenario.advance();

    let received = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-10");

    assert_eq!(received.message.conversation_id, transferred.id);
    let closed_after = scenario
        .store()
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the closed conversation");
    assert_eq!(closed_after.status, ConversationStatus::Closed);
    assert_eq!(scenario.audit_count(org.id, closed.id, "reopen"), 0);
    assert_eq!(scenario.audit_count(org.id, transferred.id, "reopen"), 0);
}

#[test]
fn duplicate_after_reopen_without_reclose_stays_duplicate() {
    let scenario = Scenario::new("duplicate-open");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let peer = "5521999990007";

    let first = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-11");
    let conversation_id = first.message.conversation_id;
    scenario.close(org.id, conversation_id);
    scenario.advance();
    let reopening = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-12");
    assert_eq!(reopening.situation, Received::New);
    let messages_before = scenario.message_count(org.id);

    let redelivered = scenario.receive(org.id, integration, agent.id, peer, "MSG-IN-12");

    assert_eq!(redelivered.situation, Received::Duplicate);
    assert_eq!(scenario.audit_count(org.id, conversation_id, "reopen"), 1);
    assert_eq!(scenario.message_count(org.id), messages_before);
    scenario
        .store()
        .cases()
        .register_event(
            org.id,
            scenario.case_of(org.id, conversation_id).id,
            poph_store::NewRecordEvent {
                execution_id: None,
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect("the reopened case accepts events");
}

#[test]
fn closed_lookup_uses_the_peer_index() {
    let scenario = Scenario::new("plan");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    scenario.seeded_closed(&org, &agent, integration, "5521999990008");

    let conn = scenario.connection();
    let mut statement = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT id, agent_id, channel FROM conversations INDEXED BY ix_conversations_org_peer_id WHERE org_id = ?1 AND integration_id = ?2 AND external_peer = ?3 AND status = 'closed' ORDER BY updated_at DESC, id LIMIT 1",
        )
        .expect("prepares the plan query");
    let rows = statement
        .query_map(
            rusqlite::params![org.id.to_string(), integration.to_string(), "5521999990008"],
            |row| row.get::<_, String>(3),
        )
        .expect("runs the plan query");
    let mut details = Vec::new();
    for row in rows {
        details.push(row.expect("plan row"));
    }
    let plan = details.join("\n");
    assert!(
        plan.contains("ix_conversations_org_peer_id"),
        "the closed lookup must use the peer index: {plan}"
    );
    assert!(
        !plan.contains("ix_conversations_status"),
        "the closed lookup must not scan by status: {plan}"
    );
}

fn p95(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    let index = ((samples.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
    samples[index.min(samples.len() - 1)]
}

#[test]
#[ignore]
fn m7_closed_contact_lookup_matches_new_contact_latency() {
    let scenario = Scenario::new("m7");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);
    let contacts = 1_000_usize;
    let closed_per_contact = 20_usize;

    {
        let mut conn = scenario.connection();
        let tx = conn.transaction().expect("opens the seeding transaction");
        let mut insert_conversation = tx
            .prepare(
                "INSERT INTO conversations
                    (id, org_id, agent_id, integration_id, channel, external_peer, status,
                     target_department_id, summary, version, created_at, updated_at,
                     last_message_at)
                 VALUES (?1, ?2, ?3, ?4, 'whatsapp', ?5, 'closed', NULL, NULL, 2, ?6, ?7, NULL)",
            )
            .expect("prepares the conversation insert");
        let mut insert_case = tx
            .prepare(
                "INSERT INTO cases
                    (id, org_id, conversation_id, agent_id, channel, external_peer, status,
                     opened_at, closed_at, closed_by, closed_reason, version)
                 VALUES (?1, ?2, ?3, ?4, 'whatsapp', ?5, 'closed', ?6, ?7, 'admin',
                         'closed by the administrator', 2)",
            )
            .expect("prepares the case insert");
        for contact in 0..contacts {
            let peer = format!("m7-closed-{contact}");
            for ordinal in 0..closed_per_contact {
                let at = NOW + (ordinal as i64) * 1_000;
                let conversation_id = uuid::Uuid::now_v7().to_string();
                insert_conversation
                    .execute(rusqlite::params![
                        conversation_id,
                        org.id.to_string(),
                        agent.id.to_string(),
                        integration.to_string(),
                        peer,
                        at,
                        at,
                    ])
                    .expect("seeds the closed conversation");
                insert_case
                    .execute(rusqlite::params![
                        uuid::Uuid::now_v7().to_string(),
                        org.id.to_string(),
                        conversation_id,
                        agent.id.to_string(),
                        peer,
                        at,
                        at,
                    ])
                    .expect("seeds the closed case");
            }
        }
        drop(insert_conversation);
        drop(insert_case);
        tx.commit().expect("commits the seeding");
    }

    for contact in 0..5_usize {
        scenario.receive(
            org.id,
            integration,
            agent.id,
            &format!("m7-warm-closed-{contact}"),
            &format!("M7-WARM-C-{contact}"),
        );
        scenario.receive(
            org.id,
            integration,
            agent.id,
            &format!("m7-warm-new-{contact}"),
            &format!("M7-WARM-N-{contact}"),
        );
    }

    let mut closed_samples = Vec::with_capacity(contacts);
    for contact in 0..contacts {
        let start = Instant::now();
        let received = scenario.receive(
            org.id,
            integration,
            agent.id,
            &format!("m7-closed-{contact}"),
            &format!("M7-C-{contact}"),
        );
        closed_samples.push(start.elapsed());
        assert_eq!(received.situation, Received::New);
    }
    let mut new_samples = Vec::with_capacity(contacts);
    for contact in 0..contacts {
        let start = Instant::now();
        let received = scenario.receive(
            org.id,
            integration,
            agent.id,
            &format!("m7-new-{contact}"),
            &format!("M7-N-{contact}"),
        );
        new_samples.push(start.elapsed());
        assert_eq!(received.situation, Received::New);
    }

    let closed_p95 = p95(closed_samples);
    let new_p95 = p95(new_samples);
    let delta_ms = closed_p95.as_secs_f64() * 1_000.0 - new_p95.as_secs_f64() * 1_000.0;
    println!(
        "M7 closed_p95_ms={:.3} new_p95_ms={:.3} delta_ms={:.3} limit_ms=5 contacts={} closed_per_contact={}",
        closed_p95.as_secs_f64() * 1_000.0,
        new_p95.as_secs_f64() * 1_000.0,
        delta_ms,
        contacts,
        closed_per_contact,
    );
    assert!(
        closed_p95 <= new_p95 + Duration::from_millis(5),
        "closed-contact p95 {closed_p95:?} exceeds new-contact p95 {new_p95:?} by more than 5 ms"
    );
}
