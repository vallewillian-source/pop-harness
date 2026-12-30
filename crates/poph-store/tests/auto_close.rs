use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    Agent, Conversation, ConversationStatus, IntegrationOwner, NewAgent, NewChannelInboxItem,
    NewConversation, NewOrg, Org, REASON_CLOSING_INACTIVITY, Store, StoreError,
};
use poph_types::{ConversationId, DomainError, OrgId};
use rusqlite::{Connection, params};

const NOW: i64 = 1_700_000_000_000;
const INACTIVITY_MINUTES: u32 = 60;
const CUTOFF: i64 = NOW - 3_600_000;
const CUSTOMER_AT: i64 = CUTOFF - 120_000;
const REPLY_AT: i64 = CUTOFF - 60_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-autoclose-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(NOW));
        let shared = clock.clone();
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || shared.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(store),
            clock,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store")
    }

    fn set_now(&self, value: i64) {
        self.clock.store(value, Ordering::SeqCst);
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

    fn conversation(&self, org: &Org, agent: &Agent, channel: &str, peer: &str) -> Conversation {
        self.store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn message(
        &self,
        org: OrgId,
        conversation: ConversationId,
        direction: &str,
        role: &str,
        origin: &str,
        at: i64,
    ) {
        let conn = self.connection();
        conn.execute(
            "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                   attachments_json, external_id, turn_id, created_at, origin,
                                   author_name)
             VALUES (?1, ?2, ?3, ?4, ?5, 'hello', '[]', NULL, NULL, ?6, ?7, NULL)",
            params![
                uuid::Uuid::now_v7().to_string(),
                org.to_string(),
                conversation.to_string(),
                direction,
                role,
                at,
                origin,
            ],
        )
        .expect("inserts the message");
    }

    fn eligible(&self, org: &Org, agent: &Agent, channel: &str, peer: &str) -> Conversation {
        let conversation = self.conversation(org, agent, channel, peer);
        self.message(org.id, conversation.id, "in", "user", "agent", CUSTOMER_AT);
        self.message(
            org.id,
            conversation.id,
            "out",
            "assistant",
            "agent",
            REPLY_AT,
        );
        conversation
    }

    fn candidates(&self, org: OrgId, channels: &[String], limit: u32) -> Vec<ConversationId> {
        self.store()
            .auto_close()
            .candidates(org, CUTOFF, channels, limit)
            .expect("lists candidates")
            .into_iter()
            .map(|candidate| candidate.id)
            .collect()
    }

    fn close_inactive(&self, org: OrgId, conversation: ConversationId) -> bool {
        self.store()
            .auto_close()
            .close_inactive(
                org,
                conversation,
                CUTOFF,
                &whatsapp_channels(),
                INACTIVITY_MINUTES,
                NOW,
            )
            .expect("closes inactive")
    }

    fn status_of(&self, org: OrgId, conversation: ConversationId) -> String {
        let conn = self.connection();
        conn.query_row(
            "SELECT status FROM conversations WHERE org_id = ?1 AND id = ?2",
            params![org.to_string(), conversation.to_string()],
            |row| row.get(0),
        )
        .expect("reads the status")
    }

    fn close_audits(
        &self,
        org: OrgId,
        conversation: ConversationId,
    ) -> Vec<(String, Option<String>, String)> {
        let conn = self.connection();
        let mut statement = conn
            .prepare(
                "SELECT actor_kind, actor_id, detail_json FROM audit_log
                  WHERE org_id = ?1 AND entity_id = ?2 AND action = 'close'
                  ORDER BY created_at, id",
            )
            .expect("prepares the audit query");
        let rows = statement
            .query_map(params![org.to_string(), conversation.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .expect("reads the audit");
        rows.map(|row| row.expect("audit row")).collect()
    }

    fn updated_payloads(&self, org: OrgId, conversation: ConversationId) -> Vec<String> {
        let conn = self.connection();
        let mut statement = conn
            .prepare(
                "SELECT payload FROM org_events
                  WHERE org_id = ?1 AND conversation_id = ?2 AND kind = 'conversation.updated'
                  ORDER BY seq",
            )
            .expect("prepares the event query");
        let rows = statement
            .query_map(params![org.to_string(), conversation.to_string()], |row| {
                row.get(0)
            })
            .expect("reads the events");
        rows.map(|row| row.expect("event row")).collect()
    }

    fn case_state(&self, conversation: ConversationId) -> (String, Option<String>, Option<String>) {
        let conn = self.connection();
        conn.query_row(
            "SELECT status, closed_by, closed_reason FROM cases WHERE conversation_id = ?1",
            params![conversation.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the case")
    }

    fn outbox_count(&self, conversation: ConversationId) -> i64 {
        let conn = self.connection();
        conn.query_row(
            "SELECT COUNT(*) FROM outbox WHERE conversation_id = ?1",
            params![conversation.to_string()],
            |row| row.get(0),
        )
        .expect("counts outbox")
    }

    fn execution_active(&self, org: &Org, conversation: ConversationId) -> String {
        let conn = self.connection();
        let case_id: String = conn
            .query_row(
                "SELECT id FROM cases WHERE conversation_id = ?1",
                params![conversation.to_string()],
                |row| row.get(0),
            )
            .expect("reads the case id");
        let flow = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        let execution = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                                 current_revision, version)
             VALUES (?1, ?2, ?3, 'Auto close flow', '', 'active', '', 1, 1)",
            params![flow, org.id.to_string(), format!("flow_{}", &flow[..8])],
        )
        .expect("inserts the flow");
        conn.execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                        definition_json, schema_version, published_at, published_by,
                                        resolutions_json)
             VALUES (?1, ?2, ?3, 1, '', 'sha', '{}', 1, ?4, 'admin_token', '{}')",
            params![revision, org.id.to_string(), flow, NOW],
        )
        .expect("inserts the revision");
        conn.execute(
            "INSERT INTO flow_executions (id, org_id, case_id, flow_id, revision_id, status,
                                         current_node, data_json, result, end_reason, started_at,
                                         completed_at, version)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'ask_address', '{}', NULL, NULL, ?6, NULL, 1)",
            params![execution, org.id.to_string(), case_id, flow, revision, NOW,],
        )
        .expect("inserts the execution");
        execution
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn whatsapp_channels() -> Vec<String> {
    vec!["whatsapp".to_owned()]
}

#[test]
fn eligible_conversation_closes_with_case_audit_and_one_event() {
    let scenario = Scenario::new("eligible");
    let org = scenario.org("eligible");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.eligible(&org, &agent, "whatsapp", "peer-1");

    let candidates = scenario
        .store()
        .auto_close()
        .candidates(org.id, CUTOFF, &whatsapp_channels(), 100)
        .expect("lists candidates");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].id, conversation.id);
    assert_eq!(candidates[0].last_customer_at, CUSTOMER_AT);
    assert_eq!(candidates[0].version, 1);

    assert!(scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.status_of(org.id, conversation.id), "closed");
    let stored = scenario
        .store()
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(stored.status, ConversationStatus::Closed);
    assert_eq!(stored.version, 2);
    assert_eq!(stored.updated_at, NOW);

    let (case_status, closed_by, closed_reason) = scenario.case_state(conversation.id);
    assert_eq!(case_status, "closed");
    assert_eq!(closed_by.as_deref(), Some("system"));
    assert_eq!(closed_reason.as_deref(), Some(REASON_CLOSING_INACTIVITY));

    let audits = scenario.close_audits(org.id, conversation.id);
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].0, "system");
    assert_eq!(audits[0].1.as_deref(), Some("auto_close"));
    let detail: serde_json::Value =
        serde_json::from_str(&audits[0].2).expect("audit detail is JSON");
    assert_eq!(detail["reason"], "inactivity");
    assert_eq!(detail["inactivity_minutes"], INACTIVITY_MINUTES);
    assert_eq!(detail["last_customer_message_at"], CUSTOMER_AT);

    let payloads = scenario.updated_payloads(org.id, conversation.id);
    assert_eq!(payloads.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&payloads[0]).expect("payload is JSON");
    assert_eq!(payload["status"], "closed");
    assert_eq!(payload["conversation_id"], conversation.id.to_string());

    assert_eq!(scenario.outbox_count(conversation.id), 0);
    assert!(
        scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .is_empty()
    );
}

#[test]
fn recent_customer_message_stays() {
    let scenario = Scenario::new("recent-customer");
    let org = scenario.org("recent-customer");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.conversation(&org, &agent, "whatsapp", "peer-1");
    scenario.message(
        org.id,
        conversation.id,
        "in",
        "user",
        "agent",
        CUTOFF + 1_000,
    );
    scenario.message(
        org.id,
        conversation.id,
        "out",
        "assistant",
        "agent",
        CUTOFF + 2_000,
    );

    assert!(
        scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .is_empty()
    );
    assert!(!scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.status_of(org.id, conversation.id), "open");
    assert!(scenario.close_audits(org.id, conversation.id).is_empty());
}

#[test]
fn recent_human_or_device_message_stays() {
    let scenario = Scenario::new("recent-human");
    let org = scenario.org("recent-human");
    let agent = scenario.agent(&org, "bia");
    for (peer, origin) in [("peer-human", "human"), ("peer-device", "device")] {
        let conversation = scenario.eligible(&org, &agent, "whatsapp", peer);
        scenario.message(
            org.id,
            conversation.id,
            "out",
            "assistant",
            origin,
            CUTOFF + 1_000,
        );
        assert!(
            !scenario
                .candidates(org.id, &whatsapp_channels(), 100)
                .contains(&conversation.id),
            "{origin} activity inside the window keeps the conversation"
        );
        assert!(!scenario.close_inactive(org.id, conversation.id));
        assert_eq!(scenario.status_of(org.id, conversation.id), "open");
    }
}

#[test]
fn recent_assignment_stays_and_old_assignment_closes() {
    let scenario = Scenario::new("assignment");
    let org = scenario.org("assignment");
    let agent = scenario.agent(&org, "bia");
    let recent = scenario.eligible(&org, &agent, "whatsapp", "peer-recent");
    let old = scenario.eligible(&org, &agent, "whatsapp", "peer-old");

    scenario.set_now(CUTOFF + 1_000);
    scenario
        .store()
        .conversations()
        .takeover_audited(org.id, recent.id, "user:ana".to_owned())
        .expect("takes the recent conversation");
    scenario.set_now(CUTOFF - 1_000);
    scenario
        .store()
        .conversations()
        .takeover_audited(org.id, old.id, "user:ana".to_owned())
        .expect("takes the old conversation");
    scenario.set_now(NOW);

    let candidates = scenario.candidates(org.id, &whatsapp_channels(), 100);
    assert!(!candidates.contains(&recent.id));
    assert!(candidates.contains(&old.id));
    assert!(!scenario.close_inactive(org.id, recent.id));
    assert_eq!(scenario.status_of(org.id, recent.id), "transferred");
    assert!(scenario.close_inactive(org.id, old.id));
    assert_eq!(scenario.status_of(org.id, old.id), "closed");
}

#[test]
fn awaiting_response_stays() {
    let scenario = Scenario::new("awaiting");
    let org = scenario.org("awaiting");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.conversation(&org, &agent, "whatsapp", "peer-1");
    scenario.message(org.id, conversation.id, "in", "user", "agent", CUSTOMER_AT);

    assert!(
        scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .is_empty()
    );
    assert!(!scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.status_of(org.id, conversation.id), "open");
}

#[test]
fn excluded_channels_stay_even_when_forced() {
    let scenario = Scenario::new("excluded");
    let org = scenario.org("excluded");
    let agent = scenario.agent(&org, "bia");
    let forced = vec![
        "whatsapp".to_owned(),
        "internal".to_owned(),
        "assistant".to_owned(),
        "test".to_owned(),
        "site".to_owned(),
    ];
    let whatsapp = scenario.eligible(&org, &agent, "whatsapp", "peer-wa");
    let mut excluded = Vec::new();
    for channel in ["internal", "assistant", "test"] {
        excluded.push(scenario.eligible(&org, &agent, channel, &format!("peer-{channel}")));
    }
    let site_id = ConversationId::generate();
    scenario.connection().execute(
        "INSERT INTO conversations (id, org_id, agent_id, integration_id, channel, external_peer,
                                    status, target_department_id, summary, version, created_at,
                                    updated_at, last_message_at)
         VALUES (?1, ?2, ?3, NULL, 'site', 'peer-site', 'open', NULL, NULL, 1, ?4, ?4, NULL)",
        params![
            site_id.to_string(),
            org.id.to_string(),
            agent.id.to_string(),
            CUSTOMER_AT - 200_000,
        ],
    ).expect("inserts the site conversation");
    scenario.message(org.id, site_id, "in", "user", "agent", CUSTOMER_AT);
    scenario.message(org.id, site_id, "out", "assistant", "agent", REPLY_AT);
    excluded.push(Conversation {
        id: site_id,
        org_id: org.id,
        agent_id: agent.id,
        integration_id: None,
        channel: "site".to_owned(),
        external_peer: Some("peer-site".to_owned()),
        status: ConversationStatus::Open,
        target_department: None,
        summary: None,
        version: 1,
        created_at: CUSTOMER_AT - 200_000,
        updated_at: CUSTOMER_AT - 200_000,
        last_message_at: None,
        customer_name: None,
        personal_owner_id: None,
        last_outbound_at: None,
        assistant_after_first_message: false,
    });

    let candidates = scenario.candidates(org.id, &forced, 100);
    assert_eq!(candidates, vec![whatsapp.id]);
    for conversation in &excluded {
        assert_eq!(scenario.status_of(org.id, conversation.id), "open");
        let closed = scenario
            .store()
            .auto_close()
            .close_inactive(
                org.id,
                conversation.id,
                CUTOFF,
                &forced,
                INACTIVITY_MINUTES,
                NOW,
            )
            .expect("rechecks the excluded channel");
        assert!(!closed);
        assert_eq!(scenario.status_of(org.id, conversation.id), "open");
        assert!(scenario.close_audits(org.id, conversation.id).is_empty());
    }
}

#[test]
fn without_customer_message_stays() {
    let scenario = Scenario::new("no-customer");
    let org = scenario.org("no-customer");
    let agent = scenario.agent(&org, "bia");
    let only_out = scenario.conversation(&org, &agent, "whatsapp", "peer-out");
    scenario.message(org.id, only_out.id, "out", "assistant", "agent", REPLY_AT);
    let assistant_in = scenario.conversation(&org, &agent, "whatsapp", "peer-assistant");
    scenario.message(
        org.id,
        assistant_in.id,
        "in",
        "assistant",
        "agent",
        CUSTOMER_AT,
    );
    scenario.message(
        org.id,
        assistant_in.id,
        "out",
        "assistant",
        "agent",
        REPLY_AT,
    );

    assert!(
        scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .is_empty()
    );
    assert!(!scenario.close_inactive(org.id, only_out.id));
    assert!(!scenario.close_inactive(org.id, assistant_in.id));
}

#[test]
fn running_turn_stays() {
    let scenario = Scenario::new("running-turn");
    let org = scenario.org("running-turn");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.eligible(&org, &agent, "whatsapp", "peer-1");
    let conn = scenario.connection();
    conn.execute(
        "INSERT INTO turns (id, org_id, conversation_id, state, started_at)
         VALUES (?1, ?2, ?3, 'running', ?4)",
        params![
            uuid::Uuid::now_v7().to_string(),
            org.id.to_string(),
            conversation.id.to_string(),
            REPLY_AT,
        ],
    )
    .expect("inserts the running turn");

    assert!(
        scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .is_empty()
    );
    assert!(!scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.status_of(org.id, conversation.id), "open");
}

#[test]
fn pending_or_sending_outbox_stays() {
    let scenario = Scenario::new("outbox");
    let org = scenario.org("outbox");
    let agent = scenario.agent(&org, "bia");
    for (peer, state) in [("peer-pending", "pending"), ("peer-sending", "sending")] {
        let conversation = scenario.eligible(&org, &agent, "whatsapp", peer);
        let conn = scenario.connection();
        conn.execute(
            "INSERT INTO outbox (id, org_id, conversation_id, turn_id, seq, kind, payload_json,
                                 state, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, 'text', '{}', ?5, ?6)",
            params![
                uuid::Uuid::now_v7().to_string(),
                org.id.to_string(),
                conversation.id.to_string(),
                uuid::Uuid::now_v7().to_string(),
                state,
                REPLY_AT,
            ],
        )
        .expect("inserts the outbox row");
        assert!(
            !scenario
                .candidates(org.id, &whatsapp_channels(), 100)
                .contains(&conversation.id),
            "{state} outbox keeps the conversation"
        );
        assert!(!scenario.close_inactive(org.id, conversation.id));
        assert_eq!(scenario.status_of(org.id, conversation.id), "open");
    }
}

#[test]
fn already_closed_and_second_close_produce_no_duplicate() {
    let scenario = Scenario::new("twice");
    let org = scenario.org("twice");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.eligible(&org, &agent, "whatsapp", "peer-auto");

    assert!(scenario.close_inactive(org.id, conversation.id));
    assert!(!scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.close_audits(org.id, conversation.id).len(), 1);
    assert_eq!(scenario.updated_payloads(org.id, conversation.id).len(), 1);

    let manual = scenario.eligible(&org, &agent, "whatsapp", "peer-manual");
    let stored = scenario
        .store()
        .conversations()
        .get(org.id, manual.id)
        .expect("reads the conversation");
    scenario
        .store()
        .conversations()
        .close_audited(org.id, manual.id, stored.version, "token-1".to_owned())
        .expect("closes manually");
    assert!(
        !scenario
            .candidates(org.id, &whatsapp_channels(), 100)
            .contains(&manual.id)
    );
    assert!(!scenario.close_inactive(org.id, manual.id));
    assert_eq!(scenario.close_audits(org.id, manual.id).len(), 1);
    assert_eq!(scenario.updated_payloads(org.id, manual.id).len(), 1);
}

#[test]
fn customer_message_after_selection_blocks_close() {
    let scenario = Scenario::new("race");
    let org = scenario.org("race");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.eligible(&org, &agent, "whatsapp", "peer-1");

    let candidates = scenario.candidates(org.id, &whatsapp_channels(), 100);
    assert_eq!(candidates, vec![conversation.id]);

    scenario.message(org.id, conversation.id, "in", "user", "agent", NOW);
    assert!(!scenario.close_inactive(org.id, conversation.id));
    assert_eq!(scenario.status_of(org.id, conversation.id), "open");
    assert!(scenario.close_audits(org.id, conversation.id).is_empty());
    assert!(
        scenario
            .updated_payloads(org.id, conversation.id)
            .is_empty()
    );
}

#[test]
fn org_isolation_holds() {
    let scenario = Scenario::new("isolation");
    let org_a = scenario.org("org-a");
    let org_b = scenario.org("org-b");
    let agent_a = scenario.agent(&org_a, "bia");
    let agent_b = scenario.agent(&org_b, "bia");
    let conversation_a = scenario.eligible(&org_a, &agent_a, "whatsapp", "peer-a");
    let conversation_b = scenario.eligible(&org_b, &agent_b, "whatsapp", "peer-b");

    assert_eq!(
        scenario.candidates(org_a.id, &whatsapp_channels(), 100),
        vec![conversation_a.id]
    );
    assert!(!scenario.close_inactive(org_a.id, conversation_b.id));
    assert_eq!(scenario.status_of(org_b.id, conversation_b.id), "open");

    assert!(scenario.close_inactive(org_a.id, conversation_a.id));
    assert_eq!(scenario.status_of(org_b.id, conversation_b.id), "open");
    assert!(!scenario.close_inactive(org_b.id, conversation_a.id));
    assert_eq!(
        scenario.candidates(org_b.id, &whatsapp_channels(), 100),
        vec![conversation_b.id]
    );
    assert!(
        scenario
            .updated_payloads(org_b.id, conversation_b.id)
            .is_empty()
    );
}

#[test]
fn active_flow_execution_is_abandoned_on_close() {
    let scenario = Scenario::new("abandoned");
    let org = scenario.org("abandoned");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.eligible(&org, &agent, "whatsapp", "peer-1");
    let execution = scenario.execution_active(&org, conversation.id);

    assert!(scenario.close_inactive(org.id, conversation.id));

    let conn = scenario.connection();
    let execution_status: String = conn
        .query_row(
            "SELECT status FROM flow_executions WHERE id = ?1",
            params![execution],
            |row| row.get(0),
        )
        .expect("reads the execution");
    assert_eq!(execution_status, "abandoned");
    let (_, closed_by, _) = scenario.case_state(conversation.id);
    assert_eq!(closed_by.as_deref(), Some("system"));
}

#[test]
fn close_audited_publishes_event_and_keeps_errors() {
    let scenario = Scenario::new("audited");
    let org = scenario.org("audited");
    let agent = scenario.agent(&org, "bia");
    let conversation = scenario.conversation(&org, &agent, "whatsapp", "peer-1");

    let wrong_version = scenario.store().conversations().close_audited(
        org.id,
        conversation.id,
        99,
        "token-1".to_owned(),
    );
    assert!(matches!(
        wrong_version,
        Err(StoreError::Domain(DomainError::VersionConflict { .. }))
    ));

    let closed = scenario
        .store()
        .conversations()
        .close_audited(org.id, conversation.id, 1, "token-1".to_owned())
        .expect("closes the conversation");
    assert_eq!(closed.status, ConversationStatus::Closed);
    assert_eq!(closed.version, 2);

    let audits = scenario.close_audits(org.id, conversation.id);
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].0, "admin_token");
    assert_eq!(audits[0].1.as_deref(), Some("token-1"));
    let (_, closed_by, closed_reason) = scenario.case_state(conversation.id);
    assert_eq!(closed_by.as_deref(), Some("admin"));
    assert_eq!(
        closed_reason.as_deref(),
        Some("closed by the administrator")
    );

    let payloads = scenario.updated_payloads(org.id, conversation.id);
    assert_eq!(payloads.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&payloads[0]).expect("payload is JSON");
    assert_eq!(payload["status"], "closed");

    let again = scenario.store().conversations().close_audited(
        org.id,
        conversation.id,
        2,
        "token-1".to_owned(),
    );
    assert!(matches!(
        again,
        Err(StoreError::Domain(DomainError::Conflict { .. }))
    ));
    assert_eq!(scenario.updated_payloads(org.id, conversation.id).len(), 1);
    assert_eq!(scenario.close_audits(org.id, conversation.id).len(), 1);
}

#[test]
fn close_by_agent_publishes_once_and_repeats_false() {
    let scenario = Scenario::new("by-agent");
    let org = scenario.org("by-agent");
    let agent = scenario.agent(&org, "bia");
    let other_agent = scenario.agent(&org, "caio");
    let conversation = scenario.conversation(&org, &agent, "whatsapp", "peer-1");

    let wrong_agent = scenario.store().conversations().close_by_agent(
        org.id,
        conversation.id,
        other_agent.id,
        "resolved".to_owned(),
    );
    assert!(matches!(
        wrong_agent,
        Err(StoreError::Domain(DomainError::NotFound { .. }))
    ));
    assert!(
        scenario
            .updated_payloads(org.id, conversation.id)
            .is_empty()
    );

    let closed = scenario
        .store()
        .conversations()
        .close_by_agent(org.id, conversation.id, agent.id, "resolved".to_owned())
        .expect("closes by agent");
    assert!(closed);

    let audits = scenario.close_audits(org.id, conversation.id);
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].0, "system");
    assert_eq!(audits[0].1.as_deref(), Some(agent.id.to_string().as_str()));
    let detail: serde_json::Value =
        serde_json::from_str(&audits[0].2).expect("audit detail is JSON");
    assert_eq!(detail["reason"], "resolved");
    assert_eq!(detail["actor"], "agent");
    let (_, closed_by, closed_reason) = scenario.case_state(conversation.id);
    assert_eq!(closed_by.as_deref(), Some("agent"));
    assert_eq!(closed_reason.as_deref(), Some("resolved"));

    let payloads = scenario.updated_payloads(org.id, conversation.id);
    assert_eq!(payloads.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&payloads[0]).expect("payload is JSON");
    assert_eq!(payload["status"], "closed");

    let repeated = scenario
        .store()
        .conversations()
        .close_by_agent(org.id, conversation.id, agent.id, "resolved".to_owned())
        .expect("repeats the close");
    assert!(!repeated);
    assert_eq!(scenario.updated_payloads(org.id, conversation.id).len(), 1);
    assert_eq!(scenario.close_audits(org.id, conversation.id).len(), 1);
}

#[test]
fn candidates_order_oldest_first_and_limit() {
    let scenario = Scenario::new("order");
    let org = scenario.org("order");
    let agent = scenario.agent(&org, "bia");
    let mut expected = Vec::new();
    for (peer, customer_at) in [
        ("peer-newest", CUTOFF - 100_000),
        ("peer-oldest", CUTOFF - 300_000),
        ("peer-middle", CUTOFF - 200_000),
    ] {
        let conversation = scenario.conversation(&org, &agent, "whatsapp", peer);
        scenario.message(org.id, conversation.id, "in", "user", "agent", customer_at);
        scenario.message(
            org.id,
            conversation.id,
            "out",
            "assistant",
            "agent",
            customer_at + 1_000,
        );
        expected.push((customer_at, conversation.id));
    }
    expected.sort_by_key(|(at, _)| *at);
    let ordered: Vec<ConversationId> = expected.into_iter().map(|(_, id)| id).collect();

    let candidates = scenario
        .store()
        .auto_close()
        .candidates(org.id, CUTOFF, &whatsapp_channels(), 100)
        .expect("lists candidates");
    assert_eq!(
        candidates
            .iter()
            .map(|candidate| candidate.id)
            .collect::<Vec<_>>(),
        ordered
    );
    assert_eq!(
        scenario.candidates(org.id, &whatsapp_channels(), 2),
        ordered[..2]
    );
}

#[test]
fn selection_uses_status_and_message_indexes() {
    let scenario = Scenario::new("plan");
    let org = scenario.org("plan");
    let agent = scenario.agent(&org, "bia");
    let _ = scenario.eligible(&org, &agent, "whatsapp", "peer-1");

    let conn = scenario.connection();
    let sql = format!(
        "EXPLAIN QUERY PLAN WITH last_in AS MATERIALIZED (
           SELECT c.id, c.version,
                  (SELECT m.created_at FROM messages m
                    WHERE m.org_id = c.org_id AND m.conversation_id = c.id
                      AND m.direction = 'in' AND m.role = 'user'
                    ORDER BY m.created_at DESC LIMIT 1) AS last_customer_at
             FROM conversations c INDEXED BY ix_conversations_status
            WHERE c.org_id = '{}'
              AND c.status IN ('open', 'transferred')
              AND c.channel IN ('whatsapp')
              AND c.channel NOT IN ('internal', 'assistant', 'test', 'site')
              AND (c.assigned_at IS NULL OR c.assigned_at < {})
         )
         SELECT l.id, l.version, l.last_customer_at
           FROM last_in l
          WHERE l.last_customer_at IS NOT NULL
            AND l.last_customer_at < {}
            AND EXISTS (SELECT 1 FROM messages m WHERE m.org_id = '{}' AND m.conversation_id = l.id
                          AND m.direction = 'out' AND m.created_at >= l.last_customer_at)
            AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.org_id = '{}' AND m.conversation_id = l.id
                          AND m.direction = 'out' AND m.origin IN ('human', 'device')
                          AND m.created_at >= {})
            AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.org_id = '{}' AND t.conversation_id = l.id
                          AND t.state = 'running')
            AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.org_id = '{}' AND o.conversation_id = l.id
                          AND o.state IN ('pending', 'sending'))
          ORDER BY l.last_customer_at ASC, l.id ASC
          LIMIT 10",
        org.id,
        CUTOFF,
        CUTOFF,
        org.id,
        org.id,
        CUTOFF,
        org.id,
        org.id
    );
    let mut statement = conn.prepare(&sql).expect("prepares the explain");
    let rows = statement
        .query_map([], |row| row.get::<_, String>(3))
        .expect("runs the explain");
    let details: Vec<String> = rows.map(|row| row.expect("plan row")).collect();
    let joined = details.join("\n");
    assert!(
        joined.contains("ix_conversations_status"),
        "plan uses the status index:\n{joined}"
    );
    assert!(
        joined.contains("ix_messages_conversation"),
        "plan uses the message index:\n{joined}"
    );
    assert!(
        !details
            .iter()
            .any(|detail| detail.starts_with("SCAN messages") && !detail.contains("USING INDEX")),
        "plan does not scan messages without an index:\n{joined}"
    );
}

/// Load proof: 5,000 open whatsapp conversations with 100 messages each.
/// Run with: cargo test --release --locked -p poph-store --test auto_close load_selection_and_close_within_budget -- --ignored --nocapture
/// The budget assertions target the release profile, which is the production binary; the dev profile measures
/// unoptimized SQLite and its numbers are reported in the pull request for transparency.
#[test]
#[ignore]
fn load_selection_and_close_within_budget() {
    let scenario = Scenario::new("load");
    let org = scenario.org("load");
    let agent = scenario.agent(&org, "bia");
    let mut conversation_ids: Vec<ConversationId> = Vec::with_capacity(5_000);
    {
        let mut conn = scenario.connection();
        let tx = conn.transaction().expect("opens the seed transaction");
        {
            let mut insert_conversation = tx
                .prepare(
                    "INSERT INTO conversations (id, org_id, agent_id, integration_id, channel,
                                                external_peer, status, target_department_id,
                                                summary, version, created_at, updated_at,
                                                last_message_at)
                     VALUES (?1, ?2, ?3, NULL, 'whatsapp', ?4, 'open', NULL, NULL, 1, ?5, ?5, NULL)",
                )
                .expect("prepares the conversation insert");
            let mut insert_message = tx
                .prepare(
                    "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,
                                           attachments_json, external_id, turn_id, created_at,
                                           origin, author_name)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'load', '[]', NULL, NULL, ?6, 'agent', NULL)",
                )
                .expect("prepares the message insert");
            for index in 0..5_000_i64 {
                let conversation = ConversationId::generate();
                conversation_ids.push(conversation);
                insert_conversation
                    .execute(params![
                        conversation.to_string(),
                        org.id.to_string(),
                        agent.id.to_string(),
                        format!("peer-{index}"),
                        CUSTOMER_AT - 200_000,
                    ])
                    .expect("inserts the conversation");
                for step in 0..100_i64 {
                    let (direction, role, at) = if step % 2 == 0 {
                        ("in", "user", CUSTOMER_AT - step * 1_000)
                    } else {
                        ("out", "assistant", REPLY_AT - step * 1_000)
                    };
                    insert_message
                        .execute(params![
                            uuid::Uuid::now_v7().to_string(),
                            org.id.to_string(),
                            conversation.to_string(),
                            direction,
                            role,
                            at,
                        ])
                        .expect("inserts the message");
                }
            }
        }
        tx.commit().expect("commits the seed");
    }

    let warmup = scenario
        .store()
        .auto_close()
        .candidates(org.id, CUTOFF, &whatsapp_channels(), 5_000)
        .expect("warms the selection");
    assert_eq!(warmup.len(), 5_000);

    let mut selection_ms: Vec<f64> = Vec::with_capacity(50);
    for _ in 0..50 {
        let started = std::time::Instant::now();
        let candidates = scenario
            .store()
            .auto_close()
            .candidates(org.id, CUTOFF, &whatsapp_channels(), 5_000)
            .expect("runs the selection");
        assert_eq!(candidates.len(), 5_000);
        selection_ms.push(started.elapsed().as_secs_f64() * 1_000.0);
    }
    selection_ms.sort_by(|a, b| a.partial_cmp(b).expect("comparable durations"));
    let p95 = selection_ms[(0.95_f64 * selection_ms.len() as f64).ceil() as usize - 1];
    let selection_max = *selection_ms.last().expect("selection ran");
    println!(
        "load selection runs={} p95_ms={p95:.1} max_ms={selection_max:.1}",
        selection_ms.len()
    );
    assert!(
        p95 <= 250.0,
        "selection p95 must stay within 250 ms, got {p95:.1} ms"
    );

    let mut close_max_ms = 0.0_f64;
    let mut close_total_ms = 0.0_f64;
    for conversation in conversation_ids.iter().take(100) {
        let started = std::time::Instant::now();
        let closed = scenario
            .store()
            .auto_close()
            .close_inactive(
                org.id,
                *conversation,
                CUTOFF,
                &whatsapp_channels(),
                INACTIVITY_MINUTES,
                NOW,
            )
            .expect("closes inactive");
        let elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0;
        assert!(closed);
        close_total_ms += elapsed_ms;
        close_max_ms = close_max_ms.max(elapsed_ms);
    }
    println!(
        "load close runs=100 avg_ms={:.1} max_ms={close_max_ms:.1}",
        close_total_ms / 100.0
    );
    assert!(
        close_max_ms <= 50.0,
        "close must stay within 50 ms, got {close_max_ms:.1} ms"
    );
}

#[test]
fn no_assistant_waiting_customer_stays() {
    let scenario = Scenario::new("no-assistant-waiting");
    let org = scenario.org("no-assistant-waiting");
    let channel = scenario
        .store()
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            serde_json::json!({}),
            None,
        )
        .expect("creates the channel without an assistant");
    let integration: poph_types::IntegrationId = channel.id.parse().expect("integration id");
    scenario.set_now(CUSTOMER_AT);
    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-NO-CLOSE".to_owned(),
                peer: "5511999990000".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer message");
    scenario.set_now(NOW);
    let conversation = received.message.conversation_id;
    assert_eq!(scenario.status_of(org.id, conversation), "transferred");
    assert!(
        !scenario
            .candidates(org.id, &whatsapp_channels(), 50)
            .contains(&conversation)
    );
    assert!(!scenario.close_inactive(org.id, conversation));
    assert_eq!(scenario.status_of(org.id, conversation), "transferred");
}
