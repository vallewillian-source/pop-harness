use std::path::PathBuf;

use poph_store::{
    EVENT_CONVERSATION_UPDATED, NewAgent, NewConversation, NewOrg, Store,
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
            "poph-summary-events-{label}-{}-{}",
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
                name: "Org summary".to_owned(),
                slug: "org-summary".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent summary".to_owned(),
                    slug: "agent-summary".to_owned(),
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

    fn conversation(&self) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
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
fn define_summary_publishes_conversation_updated_only_when_it_changes() {
    let scenario = Scenario::new("changed");
    let conversation = scenario.conversation();
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .define_summary(scenario.org, conversation, "first summary")
        .expect("writes the summary");

    let events = scenario.events_after(after);
    assert_eq!(events.len(), 1, "one summary event: {events:?}");
    assert_eq!(events[0].kind, EVENT_CONVERSATION_UPDATED);
    assert_eq!(events[0].conversation_id, Some(conversation));
    let detail = payload(&events[0]);
    assert_eq!(detail["conversation_id"], conversation.to_string());
    assert_eq!(detail["status"], "open");

    let unchanged_after = scenario.head();
    scenario
        .store
        .conversations()
        .define_summary(scenario.org, conversation, "first summary")
        .expect("rewrites the same summary");
    assert!(
        scenario.events_after(unchanged_after).is_empty(),
        "an unchanged summary publishes nothing"
    );

    scenario
        .store
        .conversations()
        .define_summary(scenario.org, conversation, "second summary")
        .expect("writes the new summary");
    let updated = scenario.events_after(unchanged_after);
    assert_eq!(updated.len(), 1, "the changed summary publishes once");
    assert_eq!(updated[0].kind, EVENT_CONVERSATION_UPDATED);

    let stored = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    assert_eq!(stored.summary.as_deref(), Some("second summary"));
}
