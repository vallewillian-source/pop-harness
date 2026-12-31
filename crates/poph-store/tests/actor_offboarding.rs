use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Agent, IntegrationOwner, NewAgent, NewConversation, NewOrg, Org, OrgEvent,
    Page, Store,
};
use poph_types::{AgentId, IntegrationId, OrgId};
use rusqlite::Connection;
use serde_json::{Value, json};

const T0: i64 = 1_700_000_000_000;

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
            "poph-actor-offboarding-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let now = Arc::new(AtomicI64::new(T0));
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

    fn connect(&self, org: OrgId, id: IntegrationId) {
        assert!(
            self.store()
                .set_integration_connection_state(org, id, "connected")
                .expect("connects")
        );
    }

    fn release_audits(&self, org: OrgId) -> Vec<poph_store::AuditEntry> {
        self.store()
            .audit()
            .list(org, Page::with_limit(200))
            .expect("lists the audit")
            .into_iter()
            .filter(|entry| entry.action == "integration.owner_released")
            .collect()
    }

    fn integration_events(&self, org: OrgId) -> Vec<OrgEvent> {
        self.store()
            .org_events()
            .list_since(org, None, 1_000)
            .expect("lists the events")
            .into_iter()
            .filter(|event| event.kind == "integration.updated")
            .collect()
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

fn parse_payload(event: &OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload")
}

#[test]
fn offboarding_releases_owned_channels_and_is_idempotent() {
    let scenario = Scenario::new("release");
    let org_a = scenario.org("release-a");
    let org_b = scenario.org("release-b");
    let agent = scenario.agent(&org_a, "seller");
    let alice_1 = scenario.member(org_a.id, "user:alice", json!({ "instance": "a1" }));
    let alice_2 = scenario.member(org_a.id, "user:alice", json!({ "instance": "a2" }));
    let bob = scenario.member(org_a.id, "user:bob", json!({ "instance": "b1" }));
    let assisted = scenario.agent_owned(org_a.id, agent.id, json!({ "instance": "g1" }));
    let assistant_less = scenario.none_owned(org_a.id, json!({ "instance": "n1" }));
    let foreign = scenario.member(org_b.id, "user:alice", json!({ "instance": "f1" }));
    let alice_anchor = scenario
        .store()
        .agents()
        .no_assistant_anchor(org_a.id)
        .expect("reads anchor")
        .expect("anchor exists");
    scenario.connect(org_a.id, id_of(&alice_1));
    scenario.connect(org_a.id, id_of(&alice_2));
    let offboarded_at = scenario.advance();
    let receipt = scenario
        .store()
        .actor_offboarding()
        .apply(org_a.id, "evt-release", "user:alice", 5_000)
        .expect("applies the offboarding");
    assert!(receipt.applied);

    for channel in [&alice_1, &alice_2] {
        let released = scenario
            .store()
            .get_org_integration(org_a.id, id_of(channel))
            .expect("reads released channel");
        assert_eq!(released.owner_actor_id, None);
        assert_eq!(released.owner_kind(), "none");
        assert!(!released.has_assistant);
        assert_eq!(released.agent_id, alice_anchor);
        assert_eq!(released.version, channel.version + 1);
        assert_eq!(released.status, "active");
        assert_eq!(released.connection_state, "connected");
        assert_eq!(released.configuration, channel.configuration);
        let updated_at: i64 = scenario
            .connection()
            .query_row(
                "SELECT updated_at FROM integrations WHERE id = ?1",
                [id_of(channel).to_string()],
                |row| row.get(0),
            )
            .expect("updated_at");
        assert_eq!(updated_at, offboarded_at);
        let read = scenario
            .store()
            .channel_integration(org_a.id, id_of(channel))
            .expect("reads channel")
            .expect("channel exists");
        assert_eq!(read.owner_actor_id, None);
        assert_eq!(read.owner_kind(), "none");
        assert!(!read.has_assistant);
    }

    let audits = scenario.release_audits(org_a.id);
    assert_eq!(audits.len(), 2);
    let expected_ids: BTreeSet<String> = [id_of(&alice_1).to_string(), id_of(&alice_2).to_string()]
        .into_iter()
        .collect();
    assert_eq!(
        audits
            .iter()
            .filter_map(|entry| entry.entity_id.clone())
            .collect::<BTreeSet<_>>(),
        expected_ids
    );
    for entry in &audits {
        assert_eq!(entry.actor_kind, "system");
        assert_eq!(entry.actor_id, None);
        assert_eq!(entry.entity, "integration");
        let detail: Value = serde_json::from_str(&entry.detail_json).expect("audit detail");
        assert_eq!(detail["previous_owner_actor_id"], "user:alice");
        assert!(detail["owner_actor_id"].is_null());
        assert_eq!(detail["event_id"], "evt-release");
    }

    let events = scenario.integration_events(org_a.id);
    assert_eq!(events.len(), 2);
    for event in &events {
        assert_eq!(event.conversation_id, None);
        let payload = parse_payload(event);
        assert_eq!(payload["owner_kind"], "none");
        assert!(payload["owner_actor_id"].is_null());
        assert_eq!(payload["previous_owner_actor_id"], "user:alice");
        assert_eq!(payload["event_id"], "evt-release");
        let integration_id = payload["integration_id"]
            .as_str()
            .expect("integration id in payload");
        assert!(expected_ids.contains(integration_id));
    }
    assert_eq!(
        events
            .iter()
            .map(|event| parse_payload(event)["integration_id"]
                .as_str()
                .expect("integration id")
                .to_owned())
            .collect::<BTreeSet<_>>(),
        expected_ids
    );

    let untouched = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&bob))
        .expect("reads bob channel");
    assert_eq!(untouched.owner_actor_id.as_deref(), Some("user:bob"));
    assert_eq!(untouched.owner_kind(), "member");
    assert_eq!(untouched.version, bob.version);
    let untouched = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&assisted))
        .expect("reads assisted channel");
    assert_eq!(untouched.owner_actor_id, None);
    assert_eq!(untouched.owner_kind(), "agent");
    assert_eq!(untouched.version, assisted.version);
    let untouched = scenario
        .store()
        .get_org_integration(org_a.id, id_of(&assistant_less))
        .expect("reads unowned channel");
    assert_eq!(untouched.owner_actor_id, None);
    assert_eq!(untouched.owner_kind(), "none");
    assert_eq!(untouched.version, assistant_less.version);
    let other_org = scenario
        .store()
        .get_org_integration(org_b.id, id_of(&foreign))
        .expect("reads org B channel");
    assert_eq!(other_org.owner_actor_id.as_deref(), Some("user:alice"));
    assert_eq!(other_org.version, foreign.version);
    assert!(scenario.release_audits(org_b.id).is_empty());
    assert!(scenario.integration_events(org_b.id).is_empty());

    let replay = scenario
        .store()
        .actor_offboarding()
        .apply(org_a.id, "evt-release", "user:alice", 5_000)
        .expect("replays the offboarding");
    assert!(!replay.applied);
    assert_eq!(scenario.release_audits(org_a.id).len(), 2);
    assert_eq!(scenario.integration_events(org_a.id).len(), 2);
    for channel in [&alice_1, &alice_2] {
        let unchanged = scenario
            .store()
            .get_org_integration(org_a.id, id_of(channel))
            .expect("reads channel");
        assert_eq!(unchanged.version, channel.version + 1);
        assert_eq!(unchanged.owner_actor_id, None);
    }

    let repeated = scenario
        .store()
        .actor_offboarding()
        .apply(org_a.id, "evt-release-again", "user:alice", 6_000)
        .expect("applies a newer offboarding event");
    assert!(repeated.applied);
    assert_eq!(scenario.release_audits(org_a.id).len(), 2);
    assert_eq!(scenario.integration_events(org_a.id).len(), 2);
    for channel in [&alice_1, &alice_2] {
        let unchanged = scenario
            .store()
            .get_org_integration(org_a.id, id_of(channel))
            .expect("reads channel");
        assert_eq!(unchanged.version, channel.version + 1);
        assert_eq!(unchanged.owner_actor_id, None);
    }
}

#[test]
fn offboarding_leaves_personal_conversations_with_the_previous_owner() {
    let scenario = Scenario::new("personal");
    let org = scenario.org("personal");
    let channel = scenario.member(org.id, "user:ana", json!({}));
    let integration = id_of(&channel);
    let personal = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: channel.agent_id,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990201".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the personal conversation");
    let company = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: channel.agent_id,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990202".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the company conversation");
    scenario
        .connection()
        .execute(
            "UPDATE conversations
                SET personal_owner_id = 'user:ana', status = 'transferred',
                    assignee_id = 'user:ana', assigned_at = ?2
              WHERE id = ?1",
            rusqlite::params![personal.id.to_string(), T0],
        )
        .expect("sets the personal conversation");
    scenario
        .store()
        .conversations()
        .assign_audited(
            org.id,
            company.id,
            Some("user:ana".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the company conversation");
    let personal_before = scenario
        .store()
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    let personal_events_before = scenario
        .store()
        .org_events()
        .list_since(org.id, None, 1_000)
        .expect("reads the events")
        .into_iter()
        .filter(|event| event.conversation_id == Some(personal.id))
        .count();

    let receipt = scenario
        .store()
        .actor_offboarding()
        .apply(org.id, "evt-personal", "user:ana", 5_000)
        .expect("applies the offboarding");
    assert!(receipt.applied);
    assert_eq!(receipt.conversations_unassigned, 1);

    let personal_after = scenario
        .store()
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    assert_eq!(personal_after, personal_before);
    assert_eq!(
        personal_after.personal_owner_id.as_deref(),
        Some("user:ana")
    );
    let personal_assignment = scenario
        .store()
        .conversations()
        .assignments(org.id, std::slice::from_ref(&personal.id))
        .expect("reads the personal assignment")
        .remove(&personal.id)
        .expect("personal assignment");
    assert_eq!(personal_assignment.assignee_id.as_deref(), Some("user:ana"));
    assert_eq!(personal_assignment.assigned_at, Some(T0));
    assert_eq!(
        scenario
            .store()
            .org_events()
            .list_since(org.id, None, 1_000)
            .expect("reads the events")
            .into_iter()
            .filter(|event| event.conversation_id == Some(personal.id))
            .count(),
        personal_events_before
    );

    let company_assignment = scenario
        .store()
        .conversations()
        .assignments(org.id, std::slice::from_ref(&company.id))
        .expect("reads the company assignment")
        .remove(&company.id)
        .expect("company assignment");
    assert_eq!(company_assignment.assignee_id, None);
    assert_eq!(company_assignment.assigned_at, None);
}
