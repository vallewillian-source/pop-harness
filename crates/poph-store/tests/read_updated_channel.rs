use std::path::PathBuf;

use poph_store::{
    EVENT_READ_UPDATED, Direction, NewAgent, NewConversation, NewMessage, NewOrg, Origin, Role,
    Store,
};
use poph_types::{AgentId, ConversationId, OrgId};
use serde_json::Value;

struct Scenario {
    folder: PathBuf,
    store: Store,
    org: OrgId,
    agent: AgentId,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "poph-read-channel-{label}-{}-{}",
            std::process::id(),
            AgentId::generate()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("creates the folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        let org = store
            .orgs()
            .create(NewOrg {
                name: "Org read".to_owned(),
                slug: "org-read".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent read".to_owned(),
                    slug: "agent-read".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        Self {
            folder,
            store,
            org,
            agent,
        }
    }

    fn conversation(&self, channel: &str) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn inbound(&self, conversation: ConversationId, text: &str) -> poph_types::MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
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
            .expect("writes the message")
            .id
    }

    fn head(&self) -> u64 {
        self.store
            .org_events()
            .list_since(self.org, None, 1000)
            .expect("reads the events")
            .last()
            .map(|event| event.seq)
            .unwrap_or(0)
    }

    fn events_after(&self, after: u64) -> Vec<poph_store::OrgEvent> {
        self.store
            .org_events()
            .list_since(self.org, Some(after), 1000)
            .expect("reads the events")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn payload(event: &poph_store::OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload")
}

#[test]
fn internal_mark_read_publishes_channel_in_read_updated() {
    let scenario = Scenario::new("internal");
    let conversation = scenario.conversation("internal");
    let message = scenario.inbound(conversation, "hello team");
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .mark_read(scenario.org, conversation, "user:ana".to_owned(), None)
        .expect("marks the conversation as read");

    let events = scenario.events_after(after);
    assert_eq!(events.len(), 1, "one read event: {events:?}");
    assert_eq!(events[0].kind, EVENT_READ_UPDATED);
    assert_eq!(events[0].conversation_id, Some(conversation));
    let detail = payload(&events[0]);
    assert_eq!(detail["conversation_id"], conversation.to_string());
    assert_eq!(detail["actor_id"], "user:ana");
    assert_eq!(detail["last_read_message_id"], message.to_string());
    assert_eq!(
        detail["channel"], "internal",
        "the internal inbox recognises the event by its channel"
    );
}

#[test]
fn external_mark_read_keeps_its_fields_and_carries_the_channel() {
    let scenario = Scenario::new("whatsapp");
    let conversation = scenario.conversation("whatsapp");
    let message = scenario.inbound(conversation, "hello");
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .mark_read(scenario.org, conversation, "user:ana".to_owned(), None)
        .expect("marks the conversation as read");

    let events = scenario.events_after(after);
    assert_eq!(events.len(), 1, "one read event: {events:?}");
    assert_eq!(events[0].kind, EVENT_READ_UPDATED);
    let detail = payload(&events[0]);
    assert_eq!(detail["conversation_id"], conversation.to_string());
    assert_eq!(detail["actor_id"], "user:ana");
    assert_eq!(detail["last_read_message_id"], message.to_string());
    assert_eq!(detail["channel"], "whatsapp");
}
