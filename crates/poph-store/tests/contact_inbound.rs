use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::Duration;

use poph_store::{
    ContactAccess, ContactListFilter, Direction, EVENT_WINDOW_MS, IntegrationOwner, NewAgent,
    NewChannelInboxItem, NewConversation, NewDeviceMessage, NewMessage, NewOrg, Origin, Received,
    Role, Store,
};
use poph_types::{AgentId, IntegrationId, OrgId};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

const T0: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

struct Scenario {
    folder: PathBuf,
    store: Option<Arc<Store>>,
    clock: Arc<AtomicI64>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-contact-inbound-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let clock = Arc::new(AtomicI64::new(T0));
        let clock_handle = Arc::clone(&clock);
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database")
            .with_clock(Arc::new(move || clock_handle.load(Ordering::SeqCst)));
        Self {
            folder,
            store: Some(Arc::new(store)),
            clock,
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().expect("live store").as_ref()
    }

    fn store_arc(&self) -> &Arc<Store> {
        self.store.as_ref().expect("live store")
    }

    fn advance(&self, when: i64) {
        self.clock.store(when, Ordering::SeqCst);
    }

    fn db(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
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

    fn company_channel(
        &self,
        org: OrgId,
        agent: AgentId,
        instance: &str,
        phone: Option<&str>,
    ) -> IntegrationId {
        let mut configuration = json!({ "evolution_instance_name": instance });
        if let Some(phone) = phone {
            configuration["phone"] = Value::String(phone.to_owned());
        }
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                "whatsapp".to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the company channel")
            .id
            .parse()
            .expect("integration id")
    }

    fn personal_channel(&self, org: OrgId, owner: &str) -> IntegrationId {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Member(owner.to_owned()),
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the personal channel")
            .id
            .parse()
            .expect("integration id")
    }

    fn channel_of(&self, org: OrgId, agent: AgentId, kind: &str) -> IntegrationId {
        self.store()
            .create_org_integration(
                org,
                IntegrationOwner::Agent(agent),
                kind.to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the channel")
            .id
            .parse()
            .expect("integration id")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn count(scenario: &Scenario, sql: &str, params: &[&str]) -> i64 {
    scenario
        .db()
        .query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
            row.get(0)
        })
        .expect("counts")
}

fn text(scenario: &Scenario, sql: &str, params: &[&str]) -> Option<String> {
    scenario
        .db()
        .query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
            row.get::<_, Option<String>>(0)
        })
        .optional()
        .expect("reads the text")
        .flatten()
}

fn number(scenario: &Scenario, sql: &str, params: &[&str]) -> Option<i64> {
    scenario
        .db()
        .query_row(sql, rusqlite::params_from_iter(params.iter()), |row| {
            row.get::<_, Option<i64>>(0)
        })
        .optional()
        .expect("reads the number")
        .flatten()
}

fn event_json(
    integration: IntegrationId,
    external_id: &str,
    peer: &str,
    occurred_at: i64,
    remote_jid: &str,
    from_me: bool,
    push_name: Option<&str>,
) -> String {
    let mut metadata = json!({
        "canal": "whatsapp",
        "remote_jid": remote_jid,
        "from_me": from_me,
        "grupo": false,
        "instance": "fictitious-line",
    });
    if let Some(name) = push_name {
        metadata["push_name"] = Value::String(name.to_owned());
    }
    json!({
        "integration": integration.to_string(),
        "external_id": external_id,
        "peer": peer,
        "sender": null,
        "text": "fictitious message",
        "attachments": [],
        "occurred_at": occurred_at,
        "metadata": metadata,
    })
    .to_string()
}

#[allow(clippy::too_many_arguments)]
fn channel_inbound(
    integration: IntegrationId,
    channel: &str,
    external_id: &str,
    peer: &str,
    occurred_at: i64,
    remote_jid: &str,
    push_name: Option<&str>,
    from_me: bool,
) -> NewChannelInboxItem {
    NewChannelInboxItem {
        integration_id: integration,
        channel: channel.to_owned(),
        external_id: external_id.to_owned(),
        peer: peer.to_owned(),
        event_json: event_json(
            integration,
            external_id,
            peer,
            occurred_at,
            remote_jid,
            from_me,
            push_name,
        ),
        text: "fictitious message".to_owned(),
        attachments: Vec::new(),
        customer_name: if from_me {
            None
        } else {
            push_name.map(str::to_owned)
        },
    }
}

fn inbound(
    integration: IntegrationId,
    external_id: &str,
    peer: &str,
    occurred_at: i64,
    remote_jid: &str,
    push_name: Option<&str>,
) -> NewChannelInboxItem {
    channel_inbound(
        integration,
        "whatsapp",
        external_id,
        peer,
        occurred_at,
        remote_jid,
        push_name,
        false,
    )
}

fn contact_events(scenario: &Scenario, org: OrgId) -> Vec<poph_store::OrgEvent> {
    scenario
        .store()
        .org_events()
        .list_since(org, None, 100)
        .expect("reads the events")
        .into_iter()
        .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
        .collect()
}

fn with_chat_alias(mut item: NewChannelInboxItem, alias: &str) -> NewChannelInboxItem {
    let mut value: Value = serde_json::from_str(&item.event_json).expect("event json");
    value["metadata"]["chat_alias"] = Value::String(alias.to_owned());
    item.event_json = value.to_string();
    item
}

#[test]
fn first_inbound_on_company_channel_creates_channel_and_org_contact() {
    let scenario = Scenario::new("company-first");
    let org = scenario.org("company-first");
    let agent = scenario.agent(org, "fictitious-agent");
    let line = "5511000009000";
    let integration = scenario.company_channel(org, agent, "fictitious-line", Some(line));
    let peer = "5511000000011";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-FIRST-1",
                peer,
                T0,
                &remote_jid,
                Some("Fictitious Alice"),
            ),
        )
        .expect("receives the first message");

    assert_eq!(received.situation, Received::New);
    assert_eq!(received.message.text, "fictitious message");
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 1);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    assert_eq!(
        text(&scenario, "SELECT external_key FROM channel_contacts", &[]).as_deref(),
        Some(peer)
    );
    assert_eq!(
        text(&scenario, "SELECT phone FROM channel_contacts", &[]).as_deref(),
        Some(peer)
    );
    assert_eq!(
        text(&scenario, "SELECT display_name FROM channel_contacts", &[]).as_deref(),
        Some("Fictitious Alice")
    );
    assert_eq!(
        text(&scenario, "SELECT line_phone FROM channel_contacts", &[]).as_deref(),
        Some(line)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0)
    );
    let identity = format!("phone:{peer}");
    assert_eq!(
        text(&scenario, "SELECT identity FROM org_contacts", &[]).as_deref(),
        Some(identity.as_str())
    );
    assert_eq!(
        text(&scenario, "SELECT name FROM org_contacts", &[]).as_deref(),
        Some("Fictitious Alice")
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(T0)
    );

    let access = ContactAccess::wide("user:fictitious-manager");
    let channel_list = scenario
        .store()
        .contacts()
        .list(
            org,
            &access,
            &ContactListFilter {
                integration_id: Some(integration),
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists the channel contacts");
    assert_eq!(channel_list.total, 1);
    assert_eq!(channel_list.items[0].phone.as_deref(), Some(peer));
    let org_list = scenario
        .store()
        .contacts()
        .list(
            org,
            &access,
            &ContactListFilter {
                limit: 200,
                ..ContactListFilter::default()
            },
        )
        .expect("lists the org contacts");
    assert_eq!(org_list.total, 1);
    assert_eq!(org_list.items[0].origins.len(), 1);
    assert_eq!(
        org_list.items[0].origins[0].integration_id,
        Some(integration)
    );

    let events = contact_events(&scenario, org);
    assert_eq!(events.len(), 1);
    let payload: Value = serde_json::from_str(&events[0].payload).expect("payload");
    assert_eq!(payload["scope"], "org");
    assert!(payload["integration_id"].is_null());
}

#[test]
fn first_inbound_on_personal_channel_creates_only_channel_contact() {
    let scenario = Scenario::new("personal-first");
    let org = scenario.org("personal-first");
    let owner = "user:fictitious-owner";
    let integration = scenario.personal_channel(org, owner);
    let peer = "5511000000022";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-PERSONAL-1",
                peer,
                T0,
                &remote_jid,
                Some("Fictitious Personal"),
            ),
        )
        .expect("receives the personal message");

    assert_eq!(received.situation, Received::New);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        0
    );
    let channel_filter = ContactListFilter {
        integration_id: Some(integration),
        limit: 200,
        ..ContactListFilter::default()
    };
    let owner_list = scenario
        .store()
        .contacts()
        .list(org, &ContactAccess::wide(owner), &channel_filter)
        .expect("lists for the owner");
    assert_eq!(owner_list.total, 1);
    let manager_list = scenario
        .store()
        .contacts()
        .list(
            org,
            &ContactAccess::wide("user:fictitious-manager"),
            &channel_filter,
        )
        .expect("lists for the manager");
    assert_eq!(manager_list.total, 0);
    let org_list = scenario
        .store()
        .contacts()
        .list(
            org,
            &ContactAccess::wide(owner),
            &ContactListFilter::default(),
        )
        .expect("lists the org contacts");
    assert_eq!(org_list.total, 0);

    let events = contact_events(&scenario, org);
    assert_eq!(events.len(), 1);
    let payload: Value = serde_json::from_str(&events[0].payload).expect("payload");
    assert_eq!(payload["scope"], "channel");
    assert_eq!(payload["integration_id"], integration.to_string());
    let visible_to_owner = scenario
        .store()
        .org_events()
        .list_visible_since(org, Some(owner), None, 100)
        .expect("owner events")
        .into_iter()
        .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
        .count();
    assert_eq!(visible_to_owner, 1);
    let visible_to_manager = scenario
        .store()
        .org_events()
        .list_visible_since(org, Some("user:fictitious-manager"), None, 100)
        .expect("manager events")
        .into_iter()
        .filter(|event| event.kind == poph_store::EVENT_CONTACTS_CHANGED)
        .count();
    assert_eq!(visible_to_manager, 0);
}

#[test]
fn outbound_messages_do_not_create_org_contact_until_the_person_replies() {
    let scenario = Scenario::new("outbound-first");
    let org = scenario.org("outbound-first");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000033";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    let conversation = scenario
        .store()
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    scenario
        .store()
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: Origin::Agent,
                author_name: None,
                text: "we write first".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the outbound message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );

    let device = scenario
        .store()
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                peer: peer.to_owned(),
                external_id: "DEV-FIRST-1".to_owned(),
                text: "sent from the phone".to_owned(),
                media: None,
                occurred_at: T0 + 1_000,
            },
        )
        .expect("records the device message");
    assert_eq!(device.situation, Received::New);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );

    let reply_at = T0 + HOUR;
    scenario.advance(reply_at);
    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-REPLY-1",
                peer,
                reply_at,
                &remote_jid,
                Some("Fictitious Bob"),
            ),
        )
        .expect("receives the reply");
    assert_eq!(received.situation, Received::New);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(reply_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(reply_at)
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(reply_at)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(reply_at)
    );

    let later = T0 + 2 * HOUR;
    scenario.advance(later);
    let later_device = scenario
        .store()
        .inbox()
        .receive_from_device(
            org,
            NewDeviceMessage {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                peer: peer.to_owned(),
                external_id: "DEV-FIRST-2".to_owned(),
                text: "another one from the phone".to_owned(),
                media: None,
                occurred_at: later,
            },
        )
        .expect("records the later device message");
    assert_eq!(later_device.situation, Received::New);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(reply_at)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(reply_at)
    );
}

#[test]
fn messages_marked_from_me_do_not_create_or_touch_contacts() {
    let scenario = Scenario::new("from-me");
    let org = scenario.org("from-me");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000044";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    let echo = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            channel_inbound(
                integration,
                "whatsapp",
                "MSG-FROM-ME-1",
                peer,
                T0,
                &remote_jid,
                Some("Fictitious Echo"),
                true,
            ),
        )
        .expect("records the outgoing message");
    assert_eq!(echo.situation, Received::New);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );

    let reply_at = T0 + HOUR;
    scenario.advance(reply_at);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-FROM-ME-2",
                peer,
                reply_at,
                &remote_jid,
                Some("Fictitious Person"),
            ),
        )
        .expect("receives the person's reply");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(reply_at)
    );

    let later = T0 + 2 * HOUR;
    scenario.advance(later);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            channel_inbound(
                integration,
                "whatsapp",
                "MSG-FROM-ME-3",
                peer,
                later,
                &remote_jid,
                Some("Fictitious Person"),
                true,
            ),
        )
        .expect("records another outgoing message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(reply_at)
    );
}

#[test]
fn lid_followed_by_phone_keeps_a_single_channel_and_org_contact() {
    let scenario = Scenario::new("lid-then-phone");
    let org = scenario.org("lid-then-phone");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let lid = "900000000000001@lid";
    let phone = "5511000000055";
    let phone_jid = format!("{phone}@s.whatsapp.net");
    scenario.advance(T0);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-LID-1",
                lid,
                T0,
                lid,
                Some("Fictitious Lid"),
            ),
        )
        .expect("receives the first LID message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        text(&scenario, "SELECT external_key FROM channel_contacts", &[]).as_deref(),
        Some(lid)
    );
    assert_eq!(
        text(&scenario, "SELECT phone FROM channel_contacts", &[]),
        None
    );

    let second_at = T0 + 60_000;
    scenario.advance(second_at);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-LID-2",
                phone,
                second_at,
                lid,
                Some("Fictitious Lid"),
            ),
        )
        .expect("receives the phone message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    assert_eq!(
        text(&scenario, "SELECT external_key FROM channel_contacts", &[]).as_deref(),
        Some(phone)
    );
    assert_eq!(
        text(&scenario, "SELECT alias FROM channel_contacts", &[]).as_deref(),
        Some(lid)
    );
    assert_eq!(
        text(&scenario, "SELECT phone FROM channel_contacts", &[]).as_deref(),
        Some(phone)
    );
    let identity = format!("phone:{phone}");
    assert_eq!(
        text(&scenario, "SELECT identity FROM org_contacts", &[]).as_deref(),
        Some(identity.as_str())
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(second_at)
    );

    let third_at = T0 + 120_000;
    scenario.advance(third_at);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-LID-3",
                phone,
                third_at,
                &phone_jid,
                Some("Fictitious Lid"),
            ),
        )
        .expect("receives another phone message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(third_at)
    );
}

#[test]
fn simultaneous_messages_from_the_same_number_create_one_contact() {
    let scenario = Scenario::new("concurrent");
    let org = scenario.org("concurrent");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000066";
    scenario.advance(T0);
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for external_id in ["MSG-CONCURRENT-1", "MSG-CONCURRENT-2"] {
        let store = Arc::clone(scenario.store_arc());
        let barrier = Arc::clone(&barrier);
        let remote_jid = format!("{peer}@s.whatsapp.net");
        handles.push(std::thread::spawn(move || {
            barrier.wait();
            store
                .inbox()
                .receive_from_channel(
                    org,
                    inbound(
                        integration,
                        external_id,
                        peer,
                        T0,
                        &remote_jid,
                        Some("Fictitious Pair"),
                    ),
                )
                .expect("receives the concurrent message")
        }));
    }
    for handle in handles {
        let received = handle.join().expect("joins the writer thread");
        assert_eq!(received.situation, Received::New);
    }
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        1
    );
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 2);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM conversations", &[]),
        1
    );
}

#[test]
fn repeated_message_does_not_change_dates_or_counts() {
    let scenario = Scenario::new("repeated");
    let org = scenario.org("repeated");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000077";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    let first = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-REPEAT-1",
                peer,
                T0,
                &remote_jid,
                Some("Fictitious Repeat"),
            ),
        )
        .expect("receives the first message");
    assert_eq!(first.situation, Received::New);
    assert_eq!(contact_events(&scenario, org).len(), 1);

    let repeat_at = T0 + HOUR;
    scenario.advance(repeat_at);
    let repeated = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-REPEAT-1",
                peer,
                repeat_at,
                &remote_jid,
                Some("Fictitious Repeat"),
            ),
        )
        .expect("receives the duplicate");
    assert_eq!(repeated.situation, Received::Duplicate);
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 1);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(contact_events(&scenario, org).len(), 1);
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT first_seen_at FROM channel_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT last_seen_at FROM channel_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(T0)
    );

    let second_at = T0 + 2 * HOUR;
    scenario.advance(second_at);
    let second = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-REPEAT-2",
                peer,
                second_at,
                &remote_jid,
                Some("Fictitious Repeat"),
            ),
        )
        .expect("receives the second distinct message");
    assert_eq!(second.situation, Received::New);
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 2);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(second_at)
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(T0)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(second_at)
    );
}

#[test]
fn message_time_comes_from_the_event_and_falls_back_to_receive_time() {
    let scenario = Scenario::new("event-time");
    let org = scenario.org("event-time");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000088";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    let occurred_at = T0 - HOUR;
    scenario.advance(T0);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-TIME-1",
                peer,
                occurred_at,
                &remote_jid,
                Some("Fictitious Time"),
            ),
        )
        .expect("receives the first message");
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );

    let fallback_at = T0 + HOUR;
    scenario.advance(fallback_at);
    let mut item = inbound(
        integration,
        "MSG-TIME-2",
        peer,
        occurred_at,
        &remote_jid,
        Some("Fictitious Time"),
    );
    item.event_json = "{}".to_owned();
    scenario
        .store()
        .inbox()
        .receive_from_channel(org, item)
        .expect("receives the fallback message");
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(fallback_at)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(fallback_at)
    );
}

#[test]
fn contact_failure_keeps_the_message_and_the_channel_usable() {
    let scenario = Scenario::new("contact-failure");
    let org = scenario.org("contact-failure");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000099";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    {
        let conn = scenario.db();
        conn.execute_batch(
            "CREATE TRIGGER reject_org_contact BEFORE INSERT ON org_contacts
             BEGIN
                 SELECT RAISE(ABORT, 'fictitious contact failure');
             END;",
        )
        .expect("creates the failure trigger");
    }
    let received = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-FAIL-1",
                peer,
                T0,
                &remote_jid,
                Some("Fictitious Failure"),
            ),
        )
        .expect("the message survives the contact failure");

    assert_eq!(received.situation, Received::New);
    assert_eq!(received.message.text, "fictitious message");
    assert!(received.item.processed_at.is_none());
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 1);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM conversations", &[]),
        1
    );
    let processed = scenario
        .db()
        .query_row(
            "SELECT processed_at FROM inbox WHERE external_message_id = 'MSG-FAIL-1'",
            [],
            |row| row.get::<_, Option<i64>>(0),
        )
        .expect("reads the inbox item");
    assert!(
        processed.is_none(),
        "the assistant turn is triggered as before"
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contact_sync", &[]),
        0
    );

    scenario
        .db()
        .execute_batch("DROP TRIGGER reject_org_contact;")
        .expect("drops the failure trigger");
    let recovery_at = T0 + HOUR;
    scenario.advance(recovery_at);
    let recovered = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-FAIL-2",
                peer,
                recovery_at,
                &remote_jid,
                Some("Fictitious Failure"),
            ),
        )
        .expect("records the next message");
    assert_eq!(recovered.situation, Received::New);
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 2);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
}

#[test]
fn channels_without_the_contacts_capability_are_skipped() {
    let scenario = Scenario::new("capability");
    let org = scenario.org("capability");
    let agent = scenario.agent(org, "fictitious-agent");
    let site = scenario.channel_of(org, agent, "site");
    let test_line = scenario.channel_of(org, agent, "test");
    let whatsapp = scenario.company_channel(org, agent, "fictitious-line", None);
    scenario.advance(T0);
    for item in [
        channel_inbound(
            site,
            "whatsapp",
            "MSG-WRONG-KIND-1",
            "5511000000113",
            T0,
            "5511000000113@s.whatsapp.net",
            Some("Fictitious Wrong Kind"),
            false,
        ),
        channel_inbound(
            test_line,
            "whatsapp",
            "MSG-TEST-KIND-1",
            "5511000000111",
            T0,
            "5511000000111@s.whatsapp.net",
            Some("Fictitious Test Kind"),
            false,
        ),
        channel_inbound(
            whatsapp,
            "test",
            "MSG-WRONG-CHANNEL-1",
            "5511000000112",
            T0,
            "5511000000112@s.whatsapp.net",
            Some("Fictitious Wrong Channel"),
            false,
        ),
    ] {
        scenario
            .store()
            .inbox()
            .receive_from_channel(org, item)
            .expect("receives the message");
    }
    let (site_conversation, _) = scenario
        .store()
        .site_chat()
        .create(org, agent, "fictitious-site-ref".to_owned())
        .expect("creates the site conversation");
    scenario
        .store()
        .site_chat()
        .submit(
            org,
            site_conversation,
            "fictitious-site-key".to_owned(),
            "fictitious site message".to_owned(),
        )
        .expect("submits the site message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contact_origins", &[]),
        0
    );
    assert_eq!(contact_events(&scenario, org).len(), 0);

    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            channel_inbound(
                whatsapp,
                "whatsapp",
                "MSG-WHATSAPP-1",
                "5511000000114",
                T0,
                "5511000000114@s.whatsapp.net",
                Some("Fictitious WhatsApp"),
                false,
            ),
        )
        .expect("receives the WhatsApp message");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
}

#[test]
fn remote_jid_alt_alias_merges_lid_and_phone_in_both_orders() {
    let lid = "900000000000001@lid";
    let phone = "5511000000056";
    let phone_jid = format!("{phone}@s.whatsapp.net");

    let first_order = Scenario::new("alt-alias-lid-first");
    let org = first_order.org("alt-alias-lid-first");
    let agent = first_order.agent(org, "fictitious-agent");
    let integration = first_order.company_channel(org, agent, "fictitious-line", None);
    first_order.advance(T0);
    first_order
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-ALT-LID-1",
                lid,
                T0,
                lid,
                Some("Fictitious Alias"),
            ),
        )
        .expect("receives the LID alone");
    assert_eq!(
        count(&first_order, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&first_order, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    let second_at = T0 + 60_000;
    first_order.advance(second_at);
    first_order
        .store()
        .inbox()
        .receive_from_channel(
            org,
            with_chat_alias(
                inbound(
                    integration,
                    "MSG-ALT-LID-2",
                    phone,
                    second_at,
                    &phone_jid,
                    Some("Fictitious Alias"),
                ),
                lid,
            ),
        )
        .expect("receives the phone with the LID alias");
    assert_eq!(
        count(&first_order, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&first_order, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(
            &first_order,
            "SELECT COUNT(*) FROM org_contact_origins",
            &[]
        ),
        1
    );
    assert_eq!(
        text(
            &first_order,
            "SELECT external_key FROM channel_contacts",
            &[]
        )
        .as_deref(),
        Some(phone)
    );
    assert_eq!(
        text(&first_order, "SELECT alias FROM channel_contacts", &[]).as_deref(),
        Some(lid)
    );
    let identity = format!("phone:{phone}");
    assert_eq!(
        text(&first_order, "SELECT identity FROM org_contacts", &[]).as_deref(),
        Some(identity.as_str())
    );

    let reverse_order = Scenario::new("alt-alias-phone-first");
    let org = reverse_order.org("alt-alias-phone-first");
    let agent = reverse_order.agent(org, "fictitious-agent");
    let integration = reverse_order.company_channel(org, agent, "fictitious-line", None);
    reverse_order.advance(T0);
    reverse_order
        .store()
        .inbox()
        .receive_from_channel(
            org,
            with_chat_alias(
                inbound(
                    integration,
                    "MSG-ALT-PHONE-1",
                    phone,
                    T0,
                    &phone_jid,
                    Some("Fictitious Alias"),
                ),
                lid,
            ),
        )
        .expect("receives the phone with the LID alias first");
    assert_eq!(
        count(&reverse_order, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&reverse_order, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    let later = T0 + 60_000;
    reverse_order.advance(later);
    reverse_order
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-ALT-PHONE-2",
                lid,
                later,
                lid,
                Some("Fictitious Alias"),
            ),
        )
        .expect("receives the LID alone later");
    assert_eq!(
        count(&reverse_order, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&reverse_order, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        count(
            &reverse_order,
            "SELECT COUNT(*) FROM org_contact_origins",
            &[]
        ),
        1
    );
    assert_eq!(
        text(
            &reverse_order,
            "SELECT external_key FROM channel_contacts",
            &[]
        )
        .as_deref(),
        Some(phone)
    );
    assert_eq!(
        text(&reverse_order, "SELECT alias FROM channel_contacts", &[]).as_deref(),
        Some(lid)
    );
    assert_eq!(
        text(&reverse_order, "SELECT identity FROM org_contacts", &[]).as_deref(),
        Some(identity.as_str())
    );
}

#[test]
fn broadcast_and_newsletter_do_not_create_contacts_but_keep_messages() {
    let scenario = Scenario::new("broadcast");
    let org = scenario.org("broadcast");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    scenario.advance(T0);
    for (external_id, peer, remote_jid) in [
        (
            "MSG-BROADCAST-1",
            "1700000000000",
            "1700000000000@broadcast",
        ),
        (
            "MSG-NEWSLETTER-1",
            "1800000000000",
            "1800000000000@newsletter",
        ),
    ] {
        let received = scenario
            .store()
            .inbox()
            .receive_from_channel(
                org,
                inbound(
                    integration,
                    external_id,
                    peer,
                    T0,
                    remote_jid,
                    Some("Fictitious Broadcast"),
                ),
            )
            .expect("receives the message");
        assert_eq!(received.situation, Received::New);
    }
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 2);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(contact_events(&scenario, org).len(), 0);
}

#[test]
fn contacts_changed_uses_the_database_clock_at_write_time() {
    let scenario = Scenario::new("database-clock-window");
    let org = scenario.org("database-clock-window");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000121";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    let occurred_at = 1_000_000;
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-RATE-0",
                peer,
                occurred_at,
                &remote_jid,
                Some("Fictitious Rate"),
            ),
        )
        .expect("receives the first message");
    let events = contact_events(&scenario, org);
    assert_eq!(events.len(), 1);
    let first_event_at = events[0].created_at;
    assert!(
        first_event_at > 1_500_000_000_000,
        "the event timestamp comes from the database clock"
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );

    let blocker = scenario.db();
    blocker
        .execute_batch("BEGIN IMMEDIATE")
        .expect("holds the writer");
    let store = Arc::clone(scenario.store_arc());
    let queued_jid = remote_jid.clone();
    let queued = std::thread::spawn(move || {
        store.inbox().receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-RATE-1",
                peer,
                occurred_at + 60_000,
                &queued_jid,
                Some("Fictitious Rate"),
            ),
        )
    });
    std::thread::sleep(Duration::from_millis(300));
    blocker
        .execute_batch("ROLLBACK")
        .expect("releases the writer");
    let queued = queued
        .join()
        .expect("joins the receive thread")
        .expect("receives after the writer wait");
    assert_eq!(queued.situation, Received::New);
    assert_eq!(contact_events(&scenario, org).len(), 1);
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at + 60_000)
    );

    let elapsed = poph_store::system_now() - first_event_at;
    let required = EVENT_WINDOW_MS + 200;
    if elapsed < required {
        std::thread::sleep(Duration::from_millis((required - elapsed) as u64));
    }
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-RATE-2",
                peer,
                occurred_at + 120_000,
                &remote_jid,
                Some("Fictitious Rate"),
            ),
        )
        .expect("receives the message after the database window");
    let events = contact_events(&scenario, org);
    assert_eq!(events.len(), 2);
    assert!(events[1].created_at - first_event_at >= EVENT_WINDOW_MS);
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(occurred_at + 120_000)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(occurred_at + 120_000)
    );
}

#[test]
fn out_of_order_messages_keep_real_contact_dates_and_newest_name() {
    let scenario = Scenario::new("out-of-order");
    let org = scenario.org("out-of-order");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000131";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-OOO-NEWER",
                peer,
                T0 + 120_000,
                &remote_jid,
                Some("Fictitious Newer"),
            ),
        )
        .expect("receives the newer message first");
    scenario.advance(T0 + 1_000);
    scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-OOO-OLDER",
                peer,
                T0 - 60_000,
                &remote_jid,
                Some("Fictitious Older"),
            ),
        )
        .expect("receives the older message later");
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT first_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0 - 60_000)
    );
    assert_eq!(
        number(
            &scenario,
            "SELECT last_contact_at FROM channel_contacts",
            &[]
        ),
        Some(T0 + 120_000)
    );
    assert_eq!(
        number(&scenario, "SELECT first_contact_at FROM org_contacts", &[]),
        Some(T0 - 60_000)
    );
    assert_eq!(
        number(&scenario, "SELECT last_contact_at FROM org_contacts", &[]),
        Some(T0 + 120_000)
    );
    assert_eq!(
        text(&scenario, "SELECT display_name FROM channel_contacts", &[]).as_deref(),
        Some("Fictitious Newer")
    );
    assert_eq!(contact_events(&scenario, org).len(), 1);
}

#[test]
fn external_rollback_fails_the_delivery_and_redelivery_enters_after_the_cause_is_gone() {
    let scenario = Scenario::new("external-rollback");
    let org = scenario.org("external-rollback");
    let agent = scenario.agent(org, "fictitious-agent");
    let integration = scenario.company_channel(org, agent, "fictitious-line", None);
    let peer = "5511000000141";
    let remote_jid = format!("{peer}@s.whatsapp.net");
    scenario.advance(T0);
    {
        let conn = scenario.db();
        conn.execute_batch(
            "CREATE TRIGGER rollback_org_contact BEFORE INSERT ON org_contacts
             BEGIN
                 SELECT RAISE(ROLLBACK, 'fictitious rollback');
             END;",
        )
        .expect("creates the rollback trigger");
    }
    let first = scenario.store().inbox().receive_from_channel(
        org,
        inbound(
            integration,
            "MSG-ROLLBACK-1",
            peer,
            T0,
            &remote_jid,
            Some("Fictitious Rollback"),
        ),
    );
    assert!(first.is_err());
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 0);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        0
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        0
    );
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM inbox", &[]), 0);

    scenario
        .db()
        .execute_batch("DROP TRIGGER rollback_org_contact;")
        .expect("drops the rollback trigger");
    let retry_at = T0 + HOUR;
    scenario.advance(retry_at);
    let second = scenario
        .store()
        .inbox()
        .receive_from_channel(
            org,
            inbound(
                integration,
                "MSG-ROLLBACK-1",
                peer,
                retry_at,
                &remote_jid,
                Some("Fictitious Rollback"),
            ),
        )
        .expect("the redelivery enters after the cause is gone");
    assert_eq!(second.situation, Received::New);
    assert_eq!(count(&scenario, "SELECT COUNT(*) FROM messages", &[]), 1);
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM channel_contacts", &[]),
        1
    );
    assert_eq!(
        count(&scenario, "SELECT COUNT(*) FROM org_contacts", &[]),
        1
    );
}
