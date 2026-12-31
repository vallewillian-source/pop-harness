use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use poph_store::{
    AdminIntegration, Conversation, ConversationAssignment, ConversationStatus, Direction,
    IntegrationOwner, NewChannelInboxItem, NewMessage, NewOrg, Org, Origin, Role, Store,
};
use poph_types::{ConversationId, IntegrationId, OrgId};
use serde_json::json;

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
            "poph-reopen-assignee-{label}-{}-{n}",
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

    fn channel(&self, org: &Org, owner: IntegrationOwner) -> AdminIntegration {
        self.store()
            .create_org_integration(
                org.id,
                owner,
                "whatsapp".to_owned(),
                "active".to_owned(),
                json!({}),
                None,
            )
            .expect("creates the channel")
    }

    fn id_of(&self, channel: &AdminIntegration) -> IntegrationId {
        channel.id.parse().expect("integration id")
    }

    fn inbound(&self, org: OrgId, channel: &AdminIntegration, peer: &str, external: &str) {
        self.store()
            .inbox()
            .receive_from_channel(
                org,
                NewChannelInboxItem {
                    integration_id: self.id_of(channel),
                    channel: "whatsapp".to_owned(),
                    external_id: external.to_owned(),
                    peer: peer.to_owned(),
                    event_json: "{}".to_owned(),
                    text: "hello".to_owned(),
                    attachments: Vec::new(),
                    customer_name: None,
                },
            )
            .expect("receives the inbound message");
    }

    fn conversation(&self, org: OrgId, id: ConversationId) -> Conversation {
        self.store()
            .conversations()
            .get(org, id)
            .expect("reads the conversation")
    }

    fn assignment(&self, org: OrgId, id: ConversationId) -> ConversationAssignment {
        self.store()
            .conversations()
            .assignments(org, &[id])
            .expect("reads the assignment")
            .remove(&id)
            .expect("the conversation has an assignment row")
    }

    fn assign(&self, _org: OrgId, id: ConversationId, assignee: &str) {
        let conn =
            rusqlite::Connection::open(self.folder.join("harness.db")).expect("opens the database");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET assignee_id = ?1, assigned_at = ?2 WHERE id = ?3",
            rusqlite::params![assignee, self.store().now(), id.to_string()],
        )
        .expect("assigns the conversation");
    }

    fn close(&self, org: OrgId, id: ConversationId) -> Conversation {
        let current = self.conversation(org, id);
        self.advance();
        self.store()
            .conversations()
            .close_audited(org, id, current.version, "token".to_owned())
            .expect("closes the conversation")
    }

    fn customer_message(&self, org: OrgId, id: ConversationId, text: &str) {
        self.advance();
        self.store()
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: id,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the customer message");
    }

    fn agent_reply(&self, org: OrgId, id: ConversationId) {
        self.advance();
        self.store()
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: id,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Agent,
                    author_name: None,
                    text: "reply".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the agent reply");
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn anchor_conversation(s: &Scenario, org: &Org, channel: &AdminIntegration) -> ConversationId {
    s.inbound(org.id, channel, "5511999990001", "MSG-1");
    s.store()
        .conversations()
        .list_filter(
            org.id,
            &poph_store::FilterConversations::default(),
            poph_store::Page::with_limit(50),
        )
        .expect("lists the conversations")
        .into_iter()
        .find(|c| c.external_peer.as_deref() == Some("5511999990001"))
        .expect("the anchor conversation exists")
        .id
}

#[test]
fn customer_inbound_reopens_closed_anchor_conversation_to_previous_assignee() {
    let s = Scenario::new("customer");
    let org = s.org("customer");
    let channel = s.channel(&org, IntegrationOwner::None);
    let id = anchor_conversation(&s, &org, &channel);
    s.assign(org.id, id, "user:beatriz");
    let closed = s.close(org.id, id);
    assert_eq!(closed.status, ConversationStatus::Closed);
    assert_eq!(
        s.assignment(org.id, id).assignee_id.as_deref(),
        Some("user:beatriz")
    );

    s.customer_message(org.id, id, "back again");

    let reopened_at = s.now.load(Ordering::SeqCst);
    let reopened = s.conversation(org.id, id);
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    let assignment = s.assignment(org.id, id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:beatriz"));
    assert_eq!(assignment.assigned_at, Some(reopened_at));
}

#[test]
fn manual_reopen_of_closed_anchor_conversation_restores_previous_assignee() {
    let s = Scenario::new("manual");
    let org = s.org("manual");
    let channel = s.channel(&org, IntegrationOwner::None);
    let id = anchor_conversation(&s, &org, &channel);
    s.assign(org.id, id, "user:beatriz");
    let closed = s.close(org.id, id);
    s.advance();

    let reopened = s
        .store()
        .conversations()
        .reopen_audited(org.id, id, closed.version, "token".to_owned())
        .expect("manual reopen of the closed anchor conversation");

    assert_eq!(reopened.status, ConversationStatus::Transferred);
    let assignment = s.assignment(org.id, id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:beatriz"));
    assert_eq!(assignment.assigned_at, Some(s.now.load(Ordering::SeqCst)));
}

#[test]
fn agent_reopen_of_closed_anchor_conversation_stays_unassigned() {
    let s = Scenario::new("agent");
    let org = s.org("agent");
    let channel = s.channel(&org, IntegrationOwner::None);
    let id = anchor_conversation(&s, &org, &channel);
    s.assign(org.id, id, "user:beatriz");
    let closed = s.close(org.id, id);
    assert_eq!(closed.status, ConversationStatus::Closed);

    s.agent_reply(org.id, id);

    let reopened = s.conversation(org.id, id);
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    let assignment = s.assignment(org.id, id);
    assert_eq!(assignment.assignee_id, None);
    assert_eq!(assignment.assigned_at, None);
}

#[test]
fn member_owned_line_reopen_goes_to_the_channel_owner_not_the_previous_assignee() {
    let s = Scenario::new("member");
    let org = s.org("member");
    let channel = s.channel(&org, IntegrationOwner::Member("user:alice".to_owned()));
    let id = anchor_conversation(&s, &org, &channel);
    s.assign(org.id, id, "user:beatriz");
    let closed = s.close(org.id, id);
    assert_eq!(closed.status, ConversationStatus::Closed);

    s.customer_message(org.id, id, "back again");

    let reopened = s.conversation(org.id, id);
    assert_eq!(reopened.status, ConversationStatus::Transferred);
    let assignment = s.assignment(org.id, id);
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:alice"));
}
