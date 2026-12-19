use std::path::PathBuf;

use poph_store::{
    EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED, NewAgent, NewConversation, NewDepartment,
    NewOrg, OrgEvent, Store,
};
use poph_types::{AgentId, ConversationId, DepartmentId, OrgId};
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
            "poph-transfer-events-{label}-{}-{}",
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
                name: "Org events".to_owned(),
                slug: "org-events".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent events".to_owned(),
                    slug: "agent-events".to_owned(),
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
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id
    }

    fn department(&self, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                self.org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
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

    fn events_after(&self, after: u64) -> Vec<OrgEvent> {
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

fn payload(event: &OrgEvent) -> Value {
    serde_json::from_str(&event.payload).expect("event payload")
}

#[test]
fn transfer_of_unassigned_conversation_publishes_both_events() {
    let scenario = Scenario::new("unassigned");
    let conversation = scenario.conversation();
    let department = scenario.department("Second line");
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .transfer(
            scenario.org,
            conversation,
            Some(department),
            Some("user:ana".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");

    let events = scenario.events_after(after);
    assert_eq!(events.len(), 2, "only the two transfer events: {events:?}");
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    assert!(
        events
            .iter()
            .all(|event| event.conversation_id == Some(conversation))
    );

    let updated = payload(&events[0]);
    assert_eq!(updated["conversation_id"], conversation.to_string());
    assert_eq!(updated["status"], "transferred");
    assert!(updated["assignee_id"].is_null());
    assert_eq!(updated["target_department_id"], department.to_string());

    let changed = payload(&events[1]);
    assert_eq!(changed["conversation_id"], conversation.to_string());
    assert_eq!(changed["status"], "transferred");
    assert!(changed["assignee_id"].is_null());
    assert!(changed["previous_assignee_id"].is_null());
    assert_eq!(changed["target_department_id"], department.to_string());
    assert_eq!(changed["actor_id"], "user:ana");
}

#[test]
fn transfer_of_assigned_conversation_publishes_previous_assignee() {
    let scenario = Scenario::new("assigned");
    let conversation = scenario.conversation();
    let department = scenario.department("Second line");
    scenario
        .store
        .conversations()
        .assign_audited(
            scenario.org,
            conversation,
            Some("user:bia".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .transfer(
            scenario.org,
            conversation,
            Some(department),
            None,
            "{}".to_owned(),
        )
        .expect("transfers the conversation");

    let events = scenario.events_after(after);
    assert_eq!(events.len(), 2, "only the two transfer events: {events:?}");
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    assert!(
        events
            .iter()
            .all(|event| event.conversation_id == Some(conversation))
    );

    let updated = payload(&events[0]);
    assert_eq!(updated["conversation_id"], conversation.to_string());
    assert_eq!(updated["status"], "transferred");
    assert!(updated["assignee_id"].is_null());
    assert_eq!(updated["target_department_id"], department.to_string());

    let changed = payload(&events[1]);
    assert_eq!(changed["conversation_id"], conversation.to_string());
    assert_eq!(changed["status"], "transferred");
    assert!(changed["assignee_id"].is_null());
    assert_eq!(changed["previous_assignee_id"], "user:bia");
    assert_eq!(changed["target_department_id"], department.to_string());
    assert!(changed["actor_id"].is_null());
}
