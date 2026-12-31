use std::path::PathBuf;

use poph_store::{
    ConversationVisibility, EVENT_ASSIGNMENT_CHANGED, EVENT_CONVERSATION_UPDATED,
    FilterConversations, IntegrationAgentChange, IntegrationOwner, NewAgent, NewConversation,
    NewDepartment, NewInternalConversation, NewOrg, NewOrgEvent, OrgEvent, Page,
    ParticipantRemoval, Store,
};
use poph_types::{AgentId, ConversationId, DepartmentId, IntegrationId, OrgId};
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
            "poph-visibility-loss-{label}-{}-{}",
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
                name: "Org visibility".to_owned(),
                slug: "org-visibility".to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("creates the org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Agent visibility".to_owned(),
                    slug: "agent-visibility".to_owned(),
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

    fn conversation(&self, department: Option<DepartmentId>) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: department,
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

    fn events_after(&self, after: u64) -> Vec<OrgEvent> {
        self.store
            .org_events()
            .list_since(self.org, Some(after), 1000)
            .expect("reads the events")
    }

    fn visible_after(&self, viewer: &str, after: u64) -> Vec<OrgEvent> {
        self.store
            .org_events()
            .list_visible_since(self.org, Some(viewer), Some(after), 1000)
            .expect("reads the visible events")
    }

    fn visible_conversations(&self, actor: &str, departments: Vec<DepartmentId>) -> Vec<String> {
        self.store
            .conversations()
            .list_filter(
                self.org,
                &FilterConversations {
                    visibility: Some(ConversationVisibility {
                        actor_id: actor.to_owned(),
                        departments,
                    }),
                    ..FilterConversations::default()
                },
                Page::with_limit(50),
            )
            .expect("lists the conversations")
            .into_iter()
            .map(|conversation| conversation.id.to_string())
            .collect()
    }

    fn set_personal_owner(&self, conversation: ConversationId, owner: &str) {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database file");
        conn.execute_batch("PRAGMA busy_timeout = 5000;")
            .expect("sets the busy timeout");
        conn.execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params![owner, conversation.to_string()],
        )
        .expect("sets the personal owner");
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
fn assign_and_unassign_events_reach_the_previous_assignee() {
    let scenario = Scenario::new("assign");
    let department = scenario.department("Second line");
    let conversation = scenario.conversation(Some(department));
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
    assert!(
        scenario
            .visible_conversations("user:bia", Vec::new())
            .contains(&conversation.to_string()),
        "the assignee sees the conversation before the unassignment"
    );
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .assign_audited(scenario.org, conversation, None, "user:manager".to_owned())
        .expect("unassigns the conversation");

    let events = scenario.events_after(after);
    let kinds: Vec<&str> = events.iter().map(|event| event.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    for event in &events {
        let detail = payload(event);
        assert_eq!(detail["assignee_id"], Value::Null);
        assert_eq!(detail["previous_assignee_id"], "user:bia");
    }
    assert!(
        scenario
            .visible_conversations("user:bia", Vec::new())
            .is_empty(),
        "the previous assignee no longer sees the conversation"
    );

    let visible = scenario.visible_after("user:bia", after);
    assert_eq!(
        visible.iter().map(|event| event.seq).collect::<Vec<_>>(),
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        "the previous assignee receives the events that removed the conversation"
    );
    assert!(
        scenario.visible_after("user:caio", after).is_empty(),
        "an unrelated operator receives nothing"
    );
}

#[test]
fn assume_and_handback_events_reach_the_previous_assignee() {
    let scenario = Scenario::new("assume");
    let department = scenario.department("Second line");
    let conversation = scenario.conversation(Some(department));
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
    let before_takeover = scenario.head();

    scenario
        .store
        .conversations()
        .takeover_audited(scenario.org, conversation, "user:ana".to_owned())
        .expect("takes the conversation over");

    let takeover_events = scenario.events_after(before_takeover);
    let kinds: Vec<&str> = takeover_events
        .iter()
        .map(|event| event.kind.as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    for event in &takeover_events {
        let detail = payload(event);
        assert_eq!(detail["assignee_id"], "user:ana");
        assert_eq!(detail["previous_assignee_id"], "user:bia");
    }
    assert!(
        scenario
            .visible_conversations("user:bia", Vec::new())
            .is_empty(),
        "the previous assignee no longer sees the conversation"
    );
    assert_eq!(
        scenario
            .visible_after("user:bia", before_takeover)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        takeover_events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        "the previous assignee receives the takeover events"
    );

    let before_handback = scenario.head();
    scenario
        .store
        .conversations()
        .handback_audited(scenario.org, conversation, "user:ana".to_owned())
        .expect("hands the conversation back");
    let handback_events = scenario.events_after(before_handback);
    for event in &handback_events {
        let detail = payload(event);
        assert_eq!(detail["assignee_id"], Value::Null);
        assert_eq!(detail["previous_assignee_id"], "user:ana");
    }
    assert!(
        scenario
            .visible_conversations("user:ana", Vec::new())
            .is_empty(),
        "the handing operator no longer sees the conversation"
    );
    assert_eq!(
        scenario
            .visible_after("user:ana", before_handback)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        handback_events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        "the previous assignee receives the handback events"
    );
}

#[test]
fn offboarding_unassign_events_reach_the_offboarded_actor() {
    let scenario = Scenario::new("offboarding");
    let department = scenario.department("Second line");
    let conversation = scenario.conversation(Some(department));
    scenario
        .store
        .conversations()
        .assign_audited(
            scenario.org,
            conversation,
            Some("user:alice".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
    let after = scenario.head();

    scenario
        .store
        .actor_offboarding()
        .apply(scenario.org, "evt-visibility-loss", "user:alice", 5_000)
        .expect("applies the offboarding");

    let events = scenario.events_after(after);
    assert!(
        !events.is_empty(),
        "the offboarding publishes the unassignment"
    );
    for event in &events {
        let detail = payload(event);
        assert_eq!(detail["assignee_id"], Value::Null);
        assert_eq!(detail["previous_assignee_id"], "user:alice");
    }
    assert!(
        scenario
            .visible_conversations("user:alice", Vec::new())
            .is_empty(),
        "the offboarded actor no longer sees the conversation"
    );
    assert_eq!(
        scenario
            .visible_after("user:alice", after)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        "the offboarded actor receives the events that removed the conversation"
    );
}

#[test]
fn internal_removal_and_leave_events_reach_the_actor_who_lost_access() {
    let scenario = Scenario::new("internal");
    let participants = vec!["user:bob".to_owned(), "user:carol".to_owned()];
    let group = scenario
        .store
        .internal_chat()
        .create(
            scenario.org,
            NewInternalConversation {
                title: Some("Team".to_owned()).as_deref(),
                created_by: "user:alice",
                participant_ids: &participants,
            },
        )
        .expect("creates the internal group");
    let conversation = group.id;
    let before_removal = scenario.head();

    let removal = scenario
        .store
        .internal_chat()
        .remove_participant(
            scenario.org,
            conversation,
            "user:alice",
            false,
            "user:carol",
        )
        .expect("removes the participant");
    assert_eq!(removal, ParticipantRemoval::Removed);

    let removal_events = scenario.events_after(before_removal);
    assert_eq!(
        removal_events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        vec![EVENT_CONVERSATION_UPDATED]
    );
    let detail = payload(&removal_events[0]);
    assert_eq!(detail["channel"], "internal");
    assert_eq!(detail["actor_id"], "user:alice");
    assert_eq!(detail["removed_id"], "user:carol");
    assert_eq!(
        scenario
            .visible_after("user:carol", before_removal)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![removal_events[0].seq],
        "the removed participant receives the removal event"
    );
    assert_eq!(
        scenario
            .visible_after("user:bob", before_removal)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![removal_events[0].seq],
        "a remaining participant still receives the removal event"
    );
    assert!(
        scenario
            .visible_after("user:dave", before_removal)
            .is_empty(),
        "a third non-participant receives nothing"
    );

    let before_leave = scenario.head();
    scenario
        .store
        .internal_chat()
        .leave(scenario.org, conversation, "user:bob")
        .expect("leaves the internal group");

    let leave_events = scenario.events_after(before_leave);
    assert_eq!(
        leave_events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        vec![EVENT_CONVERSATION_UPDATED]
    );
    let detail = payload(&leave_events[0]);
    assert_eq!(detail["channel"], "internal");
    assert_eq!(detail["actor_id"], "user:bob");
    assert!(detail.get("removed_id").is_none());
    assert_eq!(detail["participants"], serde_json::json!(["user:alice"]));
    assert_eq!(
        scenario
            .visible_after("user:bob", before_leave)
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![leave_events[0].seq],
        "the participant who left receives their own leave event"
    );
    assert!(
        scenario.visible_after("user:dave", before_leave).is_empty(),
        "a third non-participant receives nothing"
    );
}

#[test]
fn repointing_member_line_owner_events_reach_the_previous_owner_only() {
    let scenario = Scenario::new("repoint");
    let integration = scenario
        .store
        .create_org_integration(
            scenario.org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            serde_json::json!({}),
            None,
        )
        .expect("creates the member integration");
    let integration_id: IntegrationId = integration.id.parse().expect("integration id");
    let conversation = scenario
        .store
        .conversations()
        .create(
            scenario.org,
            NewConversation {
                agent_id: integration.agent_id,
                integration_id: Some(integration_id),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990300".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
        .id;
    assert!(
        scenario
            .visible_conversations("user:alice", Vec::new())
            .contains(&conversation.to_string()),
        "the previous owner sees the member-line conversation before the transfer"
    );
    let after = scenario.head();

    scenario
        .store
        .change_integration_agent(
            scenario.org,
            integration_id,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bob".to_owned())),
                department: None,
                expected_version: integration.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "user:manager",
            },
        )
        .expect("changes the member owner");

    let events: Vec<OrgEvent> = scenario
        .events_after(after)
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .collect();
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    for event in &events {
        let detail = payload(event);
        assert_eq!(detail["previous_assignee_id"], "user:alice");
        assert_eq!(detail["assignee_id"], "user:bob");
        assert_eq!(detail["status"], "transferred");
    }
    assert_eq!(payload(&events[1])["actor_id"], "user:manager");

    let visible: Vec<OrgEvent> = scenario
        .visible_after("user:alice", after)
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .collect();
    assert_eq!(
        visible.iter().map(|event| event.seq).collect::<Vec<_>>(),
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        "the previous owner receives the events that removed the conversation"
    );
    let unrelated: Vec<OrgEvent> = scenario
        .visible_after("user:carol", after)
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .collect();
    assert!(
        unrelated.is_empty(),
        "an unrelated operator receives nothing"
    );
    assert!(
        scenario
            .visible_conversations("user:alice", Vec::new())
            .is_empty(),
        "the previous owner no longer sees the conversation"
    );
}

#[test]
fn reopen_events_reach_the_previous_assignee() {
    let scenario = Scenario::new("reopen");
    let department = scenario.department("Second line");
    let conversation = scenario
        .store
        .conversations()
        .create(
            scenario.org,
            NewConversation {
                agent_id: scenario.agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990400".to_owned()),
                target_department: Some(department),
            },
        )
        .expect("opens the conversation")
        .id;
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
    let current = scenario
        .store
        .conversations()
        .get(scenario.org, conversation)
        .expect("reads the conversation");
    let closed = scenario
        .store
        .conversations()
        .close_audited(
            scenario.org,
            conversation,
            current.version,
            "user:manager".to_owned(),
        )
        .expect("closes the conversation");
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .reopen_audited(
            scenario.org,
            conversation,
            closed.version,
            "user:ana".to_owned(),
        )
        .expect("reopens the conversation");

    let assignment = scenario
        .events_after(after)
        .into_iter()
        .find(|event| {
            event.conversation_id == Some(conversation) && event.kind == EVENT_ASSIGNMENT_CHANGED
        })
        .expect("the reopen publishes assignment.changed");
    let detail = payload(&assignment);
    assert_eq!(detail["previous_assignee_id"], "user:bia");
    assert!(detail["assignee_id"].is_null());
    assert_eq!(detail["status"], "open");
    assert_eq!(detail["actor_id"], "user:ana");
    assert!(
        scenario
            .visible_after("user:bia", after)
            .into_iter()
            .any(|event| event.seq == assignment.seq),
        "the previous assignee receives the assignment.changed event"
    );
    let unrelated: Vec<OrgEvent> = scenario
        .visible_after("user:carol", after)
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .collect();
    assert!(
        unrelated.is_empty(),
        "an unrelated operator receives nothing"
    );
    assert!(
        scenario
            .visible_conversations("user:bia", Vec::new())
            .is_empty(),
        "the previous assignee no longer sees the conversation"
    );
}

#[test]
fn transfer_between_departments_reaches_the_previous_department_members() {
    let scenario = Scenario::new("department-transfer");
    let first = scenario.department("First line");
    let second = scenario.department("Second line");
    let third = scenario.department("Other line");
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, first, &["user:ana".to_owned()])
        .expect("adds the first line member");
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, second, &["user:diego".to_owned()])
        .expect("adds the second line member");
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, third, &["user:caio".to_owned()])
        .expect("adds the other line member");
    let conversation = scenario.conversation(Some(first));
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
    assert!(
        scenario
            .visible_conversations("user:ana", vec![first])
            .contains(&conversation.to_string()),
        "the first line operator sees the conversation before the transfer"
    );
    assert!(
        scenario.events_after(0).iter().all(|event| payload(event)
            .get("previous_target_department_id")
            .is_none()),
        "an assignment carries no previous department"
    );
    let after = scenario.head();

    scenario
        .store
        .conversations()
        .transfer_audited(
            scenario.org,
            conversation,
            Some(second),
            Some("user:manager".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers the conversation");

    let events = scenario.events_after(after);
    assert_eq!(
        events
            .iter()
            .map(|event| event.kind.as_str())
            .collect::<Vec<_>>(),
        vec![EVENT_CONVERSATION_UPDATED, EVENT_ASSIGNMENT_CHANGED]
    );
    for event in &events {
        assert_eq!(event.conversation_id, Some(conversation));
        let detail = payload(event);
        assert_eq!(detail["target_department_id"], second.to_string());
        assert_eq!(detail["previous_target_department_id"], first.to_string());
    }
    assert_eq!(
        payload(&events[1])["previous_assignee_id"],
        "user:bia",
        "the assignment event keeps the previous assignee"
    );
    assert!(
        scenario
            .visible_conversations("user:ana", vec![first])
            .is_empty(),
        "the first line operator no longer sees the conversation"
    );
    let ana_visible: Vec<u64> = scenario
        .visible_after("user:ana", after)
        .into_iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(
        ana_visible,
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        "the previous department member receives the removal events"
    );
    let caio_visible: Vec<OrgEvent> = scenario
        .visible_after("user:caio", after)
        .into_iter()
        .filter(|event| event.conversation_id == Some(conversation))
        .collect();
    assert!(
        caio_visible.is_empty(),
        "an operator in another department receives nothing"
    );
    let bia_visible: Vec<u64> = scenario
        .visible_after("user:bia", after)
        .into_iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(
        bia_visible,
        vec![events[1].seq],
        "the previous assignee still receives the removal event"
    );
    let manager_visible: Vec<u64> = scenario
        .store
        .org_events()
        .list_visible_since(scenario.org, None, Some(after), 1000)
        .expect("reads the manager feed")
        .into_iter()
        .map(|event| event.seq)
        .collect();
    assert_eq!(
        manager_visible,
        events.iter().map(|event| event.seq).collect::<Vec<_>>(),
        "managers receive every event"
    );

    let message = scenario
        .store
        .org_events()
        .record(
            scenario.org,
            NewOrgEvent {
                conversation_id: Some(conversation),
                kind: "message.created",
                payload: serde_json::json!({
                    "conversation_id": conversation.to_string(),
                    "message_id": "message-1",
                    "direction": "in",
                    "role": "customer",
                    "origin": "customer",
                    "author_id": null,
                })
                .to_string(),
            },
        )
        .expect("records a message event");
    let ana_after_message = scenario.visible_after("user:ana", after);
    assert!(
        !ana_after_message
            .iter()
            .any(|event| event.seq == message.seq),
        "the previous department member receives no message event for the conversation"
    );
    assert_eq!(
        ana_after_message
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        events.iter().map(|event| event.seq).collect::<Vec<_>>()
    );
    assert!(
        !scenario
            .visible_after("user:bia", after)
            .iter()
            .any(|event| event.seq == message.seq)
    );
    assert!(
        !scenario
            .visible_after("user:caio", after)
            .iter()
            .any(|event| event.seq == message.seq)
    );
    let manager_after_message: Vec<u64> = scenario
        .store
        .org_events()
        .list_visible_since(scenario.org, None, Some(after), 1000)
        .expect("reads the manager feed")
        .into_iter()
        .map(|event| event.seq)
        .collect();
    assert!(
        manager_after_message.contains(&message.seq),
        "managers receive the message event"
    );

    let after_same_department = scenario.head();
    scenario
        .store
        .conversations()
        .transfer_audited(
            scenario.org,
            conversation,
            Some(second),
            Some("user:manager".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers within the same department");
    let same_department_events = scenario.events_after(after_same_department);
    assert!(
        same_department_events.iter().all(|event| payload(event)
            .get("previous_target_department_id")
            .is_none()),
        "a transfer within the same department carries no previous department"
    );

    let without_department = scenario.conversation(None);
    let after_without_department = scenario.head();
    scenario
        .store
        .conversations()
        .transfer(
            scenario.org,
            without_department,
            Some(first),
            Some("user:manager".to_owned()),
            "{}".to_owned(),
        )
        .expect("transfers from no department into the first line");
    let without_department_events = scenario.events_after(after_without_department);
    assert_eq!(without_department_events.len(), 2);
    for event in &without_department_events {
        let detail = payload(event);
        assert!(
            detail.get("previous_target_department_id").is_some(),
            "moving from no department emits the field as null"
        );
        assert!(detail["previous_target_department_id"].is_null());
    }
}

#[test]
fn personal_conversation_events_reach_only_the_owner_on_live_and_resumed_feed() {
    let scenario = Scenario::new("personal-events");
    let department = scenario.department("Second line");
    scenario
        .store
        .department_memberships()
        .replace(scenario.org, department, &["user:bob".to_owned()])
        .expect("adds bob to the department");
    let conversation = scenario.conversation(Some(department));
    scenario
        .store
        .conversations()
        .assign_audited(
            scenario.org,
            conversation,
            Some("user:ana".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns ana");
    scenario.set_personal_owner(conversation, "user:ana");
    let after = scenario.head();
    let message = scenario
        .store
        .org_events()
        .record(
            scenario.org,
            NewOrgEvent {
                conversation_id: Some(conversation),
                kind: "message.created",
                payload: serde_json::json!({
                    "conversation_id": conversation.to_string(),
                    "message_id": "message-personal",
                    "direction": "in",
                    "role": "customer",
                    "origin": "customer",
                    "author_id": null,
                })
                .to_string(),
            },
        )
        .expect("records the message event");

    let visible = |viewer: Option<&str>, actor: Option<&str>, cursor: u64| {
        scenario
            .store
            .org_events()
            .list_visible_since_as(scenario.org, viewer, actor, actor, Some(cursor), 1000)
            .expect("reads the visible events")
            .into_iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        visible(Some("user:ana"), Some("user:ana"), after),
        vec![message.seq],
        "the owner receives her personal event"
    );
    assert_eq!(
        visible(Some("user:ana"), Some("user:ana"), message.seq),
        Vec::<u64>::new(),
        "resuming after the delivered event does not repeat it"
    );
    assert_eq!(
        visible(Some("user:ana"), Some("user:ana"), after),
        vec![message.seq],
        "resuming from an older cursor replays the personal event to its owner"
    );
    for (label, viewer, actor) in [
        ("assignee", Some("user:ana"), Some("user:bob")),
        (
            "operator in the department",
            Some("user:bob"),
            Some("user:bob"),
        ),
        ("manager", None, Some("user:manager")),
        ("viewer", Some("user:reader"), Some("user:reader")),
        ("org token", None, Some("token:org")),
        ("no person", None, None),
    ] {
        assert!(
            visible(viewer, actor, after).is_empty(),
            "an event of a personal conversation does not reach {label}"
        );
        assert!(
            visible(viewer, actor, 0).is_empty(),
            "reconnecting from the beginning does not deliver a personal event to {label}"
        );
    }
}
