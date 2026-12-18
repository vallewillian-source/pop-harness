use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use poph_store::{
    Agent, Conversation, ConversationStatus, NewAgent, NewChannelInboxItem, NewConversation,
    NewOrg, NewRecord, NewRecordEvent, Org, Page, REASON_ABANDONMENT_SERVICE, Received, Store,
};
use poph_types::{
    AgentId, ClosedBy, ConversationId, DomainError, EventActor, OrgId, RecordEventKind, RecordId,
    RecordStatus,
};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Option<Store>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-cases-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(store),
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

    fn conversation(&self, org: &Org, agent: &Agent) -> Conversation {
        self.store()
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "console".to_owned(),
                    external_peer: Some("client-1".to_owned()),
                    target_department: None,
                },
            )
            .expect("opens the conversation")
    }

    fn close(&self, org: &Org, conversation: &Conversation) -> Conversation {
        self.store()
            .conversations()
            .close_audited(
                org.id,
                conversation.id,
                conversation.version,
                "test-token".to_owned(),
            )
            .expect("closes the conversation")
    }

    fn execution_active(&self, org: &Org, case: RecordId, now: i64) -> String {
        let conn = self.connection();
        let flow = uuid::Uuid::now_v7().to_string();
        let revision = uuid::Uuid::now_v7().to_string();
        let execution = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source,
                                 current_revision, version)
             VALUES (?1, ?2, 'schedule_visit', 'Schedule visit', '', 'active', '', 1, 1)",
            rusqlite::params![flow, org.id.to_string()],
        )
        .expect("flow");
        conn.execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256,
                                        definition_json, schema_version, published_at, published_by,
                                        resolutions_json)
             VALUES (?1, ?2, ?3, 1, '', 'sha', '{}', 1, ?4, 'admin_token', '{}')",
            rusqlite::params![revision, org.id.to_string(), flow, now],
        )
        .expect("revision");
        conn.execute(
            "INSERT INTO flow_executions (id, org_id, case_id, flow_id, revision_id, status,
                                         current_node, data_json, result, end_reason, started_at,
                                         completed_at, version)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', 'ask_address', '{}', NULL, NULL, ?6, NULL, 1)",
            rusqlite::params![
                execution,
                org.id.to_string(),
                case.to_string(),
                flow,
                revision,
                now
            ],
        )
        .expect("execution");
        execution
    }

    fn integration(&self, org: &Org, agent: &Agent) -> poph_types::IntegrationId {
        self.store()
            .create_integration(org.id, agent.id, "whatsapp".into(), "active".into())
            .expect("integration")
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

fn entry(
    integration: poph_types::IntegrationId,
    agent: AgentId,
    external_id: &str,
) -> NewChannelInboxItem {
    NewChannelInboxItem {
        integration_id: integration,
        agent_id: agent,
        routing: poph_store::InboundRouting::Assistant,
        channel: "whatsapp".to_owned(),
        external_id: external_id.to_owned(),
        peer: "5521999990000".to_owned(),
        event_json: "{}".to_owned(),
        text: "oi".to_owned(),
        attachments: Vec::new(),
        customer_name: None,
    }
}

#[test]
fn creating_conversation_creates_case_in_same_write() {
    let scenario = Scenario::new("create");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);

    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("the new conversation has a case");

    assert_eq!(case.status, RecordStatus::Open);
    assert_eq!(case.agent_id, agent.id);
    assert_eq!(case.channel, "console");
    assert_eq!(case.external_peer.as_deref(), Some("client-1"));
    assert_eq!(case.opened_at, conversation.created_at);
    assert_eq!(case.closed_at, None);
    assert_eq!(case.closed_by, None);
    assert_eq!(case.version, 1);

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, RecordEventKind::RecordOpened);
    assert_eq!(events[0].actor_kind, EventActor::System);
    assert_eq!(events[0].seq, 1);
}

#[test]
fn channel_reception_creates_one_case_per_conversation_and_not_per_message() {
    let scenario = Scenario::new("channel");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);

    let first = scenario
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "MSG-1"))
        .expect("receives the first");
    assert!(matches!(first.situation, Received::New));
    let conversation = first.message.conversation_id;

    let second = scenario
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "MSG-2"))
        .expect("receives the second");
    assert_eq!(
        second.message.conversation_id, conversation,
        "the second message enters the same conversation"
    );

    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation)
        .expect("query")
        .expect("the channel conversation has a case");
    assert_eq!(case.channel, "whatsapp");
    assert_eq!(case.external_peer.as_deref(), Some("5521999990000"));
    assert_eq!(case.agent_id, agent.id);

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.kind == RecordEventKind::RecordOpened)
            .count(),
        1,
        "a case has exactly one opening event"
    );

    let every = scenario
        .store()
        .cases()
        .list(org.id, &Default::default(), Page::default())
        .expect("list");
    assert_eq!(every.len(), 1);
}

#[test]
fn conversation_from_repository_and_from_channel_coexist_each_with_its_case() {
    let scenario = Scenario::new("two-paths");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);

    let do_repositorio = scenario.conversation(&org, &agent);
    let from_channel = scenario
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "MSG-1"))
        .expect("recebe")
        .message
        .conversation_id;

    for conversation in [do_repositorio.id, from_channel] {
        assert!(
            scenario
                .store()
                .cases()
                .by_conversation(org.id, conversation)
                .expect("query")
                .is_some(),
            "every conversation created by the system has a case"
        );
    }
    assert_eq!(
        scenario
            .store()
            .cases()
            .list(org.id, &Default::default(), Page::default())
            .expect("list")
            .len(),
        2
    );
}

#[test]
fn closing_conversation_closes_case_and_records_event() {
    let scenario = Scenario::new("close");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    let closed = scenario.close(&org, &conversation);
    assert_eq!(closed.status, ConversationStatus::Closed);

    let later = scenario
        .store()
        .cases()
        .get(org.id, case.id)
        .expect("a closed case remains readable");
    assert_eq!(later.status, RecordStatus::Closed);
    assert_eq!(later.closed_by, Some(ClosedBy::Admin));
    assert_eq!(later.closed_at, Some(closed.updated_at));
    assert!(later.closed_reason.is_some());
    assert_eq!(later.version, 2, "closing the case raises its version");

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    let last_value = events.last().expect("has a closing event");
    assert_eq!(last_value.kind, RecordEventKind::RecordClosed);
    assert_eq!(last_value.actor_kind, EventActor::Admin);
    assert_eq!(
        last_value.seq, 2,
        "the closing is the second event of the timeline"
    );
}

#[test]
fn changing_status_to_closed_also_closes_case() {
    let scenario = Scenario::new("change-status");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);

    scenario
        .store()
        .conversations()
        .change_status(
            org.id,
            conversation.id,
            conversation.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes by the status change");

    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");
    assert_eq!(case.status, RecordStatus::Closed);
    assert_eq!(case.closed_by, Some(ClosedBy::System));
}

#[test]
fn closing_with_active_execution_abandons_execution_in_same_write() {
    let scenario = Scenario::new("abandon");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");
    let execution = scenario.execution_active(&org, case.id, scenario.store().now());

    scenario.close(&org, &conversation);

    let conn = scenario.connection();
    let (status, reason, finalised): (String, Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT status, end_reason, completed_at FROM flow_executions WHERE id = ?1",
            rusqlite::params![execution],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("execution");
    assert_eq!(status, "abandoned");
    assert_eq!(reason.as_deref(), Some(REASON_ABANDONMENT_SERVICE));
    assert!(finalised.is_some(), "a closed execution has an end instant");

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    let abandonos: Vec<_> = events
        .iter()
        .filter(|event| event.kind == RecordEventKind::ExecutionAbandoned)
        .collect();
    assert_eq!(abandonos.len(), 1);
    assert_eq!(
        abandonos[0].execution_id.map(|id| id.to_string()),
        Some(execution)
    );
    assert_eq!(
        events.last().map(|event| event.kind),
        Some(RecordEventKind::RecordClosed),
        "the abandonment comes before the closing in the timeline"
    );
}

#[test]
fn failure_midway_through_closing_leaves_no_closed_conversation_with_open_case() {
    let scenario = Scenario::new("atomico");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    {
        let conn = scenario.connection();
        conn.execute_batch(
            "CREATE TRIGGER injected_failure BEFORE INSERT ON case_events
             WHEN NEW.kind = 'case_closed'
             BEGIN SELECT RAISE(ABORT, 'injected failure in the test'); END;",
        )
        .expect("creates the failure trigger");
    }

    let error = scenario
        .store()
        .conversations()
        .close_audited(
            org.id,
            conversation.id,
            conversation.version,
            "token".to_owned(),
        )
        .expect_err("the closing fails in the middle");
    assert!(
        format!("{error}").contains("injected failure"),
        "the trigger error appears: {error}"
    );

    scenario
        .connection()
        .execute_batch("DROP TRIGGER injected_failure;")
        .expect("removes the trigger");

    let conversation_after = scenario
        .store()
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(
        conversation_after.status,
        ConversationStatus::Open,
        "the conversation cannot stay closed if the case did not close"
    );
    assert_eq!(
        conversation_after.version, conversation.version,
        "nor did the version go up"
    );

    let case_after = scenario
        .store()
        .cases()
        .get(org.id, case.id)
        .expect("reads the case");
    assert_eq!(case_after.status, RecordStatus::Open);
    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    assert!(
        events
            .iter()
            .all(|event| event.kind != RecordEventKind::RecordClosed),
        "no partial closing event was left"
    );
}

#[test]
fn message_after_closing_reopens_conversation_and_case() {
    let scenario = Scenario::new("cycle");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let integration = scenario.integration(&org, &agent);

    let first = scenario
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "MSG-1"))
        .expect("recebe");
    let conversation_1 = first.message.conversation_id;
    let case_1 = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation_1)
        .expect("query")
        .expect("case of the first");

    let version = scenario
        .store()
        .conversations()
        .get(org.id, conversation_1)
        .expect("conversation")
        .version;
    scenario
        .store()
        .conversations()
        .close_audited(org.id, conversation_1, version, "token".to_owned())
        .expect("closes the first");

    let second = scenario
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "MSG-2"))
        .expect("receives after the closing");
    let conversation_2 = second.message.conversation_id;
    assert_eq!(
        conversation_2, conversation_1,
        "a new message reopens the same conversation"
    );

    let case_2 = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation_2)
        .expect("query")
        .expect("the reopened conversation keeps its case");
    assert_eq!(case_2.id, case_1.id, "the same case");
    assert_eq!(case_2.status, RecordStatus::Open);

    let case_1_after = scenario
        .store()
        .cases()
        .get(org.id, case_1.id)
        .expect("reads the case");
    assert_eq!(case_1_after.status, RecordStatus::Open);
    assert_eq!(case_1_after.closed_at, None);

    scenario
        .store()
        .cases()
        .register_event(
            org.id,
            case_1.id,
            NewRecordEvent {
                execution_id: None,
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect("the reopened case accepts an event");
}

#[test]
fn reopening_closed_conversation_reopens_and_transferred_keeps_reopening() {
    let scenario = Scenario::new("reopen");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");

    let transferred = scenario.conversation(&org, &agent);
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
        .expect("transfers");
    let version = scenario
        .store()
        .conversations()
        .get(org.id, transferred.id)
        .expect("conversation")
        .version;
    let reopened_transferred = scenario
        .store()
        .conversations()
        .reopen_audited(org.id, transferred.id, version, "token".to_owned())
        .expect("a transferred conversation reopens");
    assert_eq!(reopened_transferred.status, ConversationStatus::Open);

    let closed = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("client-2".to_owned()),
                target_department: None,
            },
        )
        .expect("opens the conversation");
    let after_closing = scenario.close(&org, &closed);
    let case_closed = scenario
        .store()
        .cases()
        .by_conversation(org.id, closed.id)
        .expect("query")
        .expect("Case");
    assert_eq!(case_closed.status, RecordStatus::Closed);
    let reopened = scenario
        .store()
        .conversations()
        .reopen_audited(org.id, closed.id, after_closing.version, "token".to_owned())
        .expect("a closed conversation reopens");
    assert_eq!(reopened.status, ConversationStatus::Open);
    assert_eq!(reopened.version, after_closing.version + 1);
    let case_reopened = scenario
        .store()
        .cases()
        .get(org.id, case_closed.id)
        .expect("reads the case");
    assert_eq!(case_reopened.status, RecordStatus::Open);
    assert_eq!(case_reopened.closed_at, None);
    assert_eq!(case_reopened.version, case_closed.version + 1);
    let case_events = scenario
        .store()
        .cases()
        .events(org.id, case_closed.id, None, 50)
        .expect("events");
    assert!(
        case_events.iter().any(|event| {
            event.kind == RecordEventKind::RecordOpened
                && event.payload_json.contains("\"reopened\":true")
                && event.payload_json.contains("\"trigger\":\"manual\"")
        }),
        "the reopening records a case_opened event"
    );

    let still_closed = scenario.conversation(&org, &agent);
    let after_closing_other = scenario.close(&org, &still_closed);
    let error = scenario
        .store()
        .conversations()
        .change_status(
            org.id,
            still_closed.id,
            after_closing_other.version,
            ConversationStatus::Open,
            None,
        )
        .expect_err("change_status does not reopen a closed conversation");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::ConversationClosed { .. })
    ));

    let conversation_after = scenario
        .store()
        .conversations()
        .get(org.id, still_closed.id)
        .expect("conversation");
    assert_eq!(conversation_after.status, ConversationStatus::Closed);
    assert_eq!(conversation_after.version, after_closing_other.version);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, still_closed.id)
        .expect("query")
        .expect("Case");
    assert_eq!(case.status, RecordStatus::Closed);
}

#[test]
fn reopening_conversation_with_old_version_returns_version_conflict() {
    let scenario = Scenario::new("reopen-version");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);

    let error = scenario
        .store()
        .conversations()
        .reopen_audited(
            org.id,
            conversation.id,
            conversation.version + 7,
            "token".to_owned(),
        )
        .expect_err("an old version does not reopen");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::VersionConflict { .. })
    ));
}

#[test]
fn list_filters_by_situation_agent_channel_and_instant() {
    let scenario = Scenario::new("list");
    let org = scenario.org("a");
    let agent_a = scenario.agent(&org, "a");
    let agent_b = scenario.agent(&org, "b");

    let conversation_a = scenario.conversation(&org, &agent_a);
    let conversation_b = scenario
        .store()
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent_b.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5521988887777".to_owned()),
                target_department: None,
            },
        )
        .expect("second conversation");
    scenario.close(&org, &conversation_a);

    let opened: Vec<_> = scenario
        .store()
        .cases()
        .list(
            org.id,
            &poph_store::RecordFilter {
                status: Some(RecordStatus::Open),
                ..Default::default()
            },
            Page::default(),
        )
        .expect("lists open");
    assert_eq!(opened.len(), 1);
    assert_eq!(
        opened[0].conversation_id.map(|id| id.to_string()),
        Some(conversation_b.id.to_string())
    );

    let from_agent: Vec<_> = scenario
        .store()
        .cases()
        .list(
            org.id,
            &poph_store::RecordFilter {
                agent: Some(agent_b.id),
                ..Default::default()
            },
            Page::default(),
        )
        .expect("agent list");
    assert_eq!(from_agent.len(), 1);
    assert_eq!(from_agent[0].agent_id, agent_b.id);

    let from_channel: Vec<_> = scenario
        .store()
        .cases()
        .list(
            org.id,
            &poph_store::RecordFilter {
                channel: Some("console".to_owned()),
                ..Default::default()
            },
            Page::default(),
        )
        .expect("channel list");
    assert_eq!(from_channel.len(), 1);
    assert_eq!(from_channel[0].channel, "console");

    let after_everything = scenario.store().now() + 1;
    let none = scenario
        .store()
        .cases()
        .list(
            org.id,
            &poph_store::RecordFilter {
                since: Some(after_everything),
                ..Default::default()
            },
            Page::default(),
        )
        .expect("list from the future");
    assert!(none.is_empty());

    let first_page = scenario
        .store()
        .cases()
        .list(org.id, &Default::default(), Page::with_limit(1))
        .expect("first page");
    assert_eq!(first_page.len(), 1);
    let second_page = scenario
        .store()
        .cases()
        .list(
            org.id,
            &Default::default(),
            Page {
                after: Some(first_page[0].id.as_uuid()),
                limit: 1,
            },
        )
        .expect("second page");
    assert_eq!(second_page.len(), 1);
    assert_ne!(second_page[0].id, first_page[0].id);
}

#[test]
fn case_from_other_org_neither_appears_nor_accepts_event() {
    let scenario = Scenario::new("isolation");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");
    let agent_b = scenario.agent(&org_b, "b");
    let conversation_a = scenario.conversation(&org_a, &agent_a);
    scenario.conversation(&org_b, &agent_b);
    let case_a = scenario
        .store()
        .cases()
        .by_conversation(org_a.id, conversation_a.id)
        .expect("query")
        .expect("Case A");

    let error = scenario
        .store()
        .cases()
        .get(org_b.id, case_a.id)
        .expect_err("a case of another org is not readable");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::NotFound { .. })
        ),
        "veio {error:?}"
    );

    let error = scenario
        .store()
        .cases()
        .register_event(
            org_b.id,
            case_a.id,
            NewRecordEvent {
                execution_id: None,
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect_err("an event in a case of another org is refused");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::NotFound { .. })
    ));

    let of_org_b: Vec<_> = scenario
        .store()
        .cases()
        .list(org_b.id, &Default::default(), Page::default())
        .expect("list of org B");
    assert_eq!(of_org_b.len(), 1);
    assert!(
        of_org_b.iter().all(|case| case.id != case_a.id),
        "the list does not cross orgs"
    );

    let error = scenario
        .store()
        .cases()
        .events(org_b.id, case_a.id, None, 50)
        .expect_err("the timeline of another org is not readable");
    assert!(matches!(
        error,
        poph_store::StoreError::Domain(DomainError::NotFound { .. })
    ));
}

#[test]
fn events_leave_in_order_and_paginate_by_seq() {
    let scenario = Scenario::new("events");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    for kind in [
        RecordEventKind::FlowStarted,
        RecordEventKind::StepEntered,
        RecordEventKind::FieldsFilled,
    ] {
        scenario
            .store()
            .cases()
            .register_event(
                org.id,
                case.id,
                NewRecordEvent {
                    execution_id: None,
                    kind,
                    actor_kind: EventActor::Agent,
                    actor_ref: Some("agent-1"),
                    payload_json: "{}".to_owned(),
                    idempotency_key: None,
                },
            )
            .expect("records event");
    }

    let all_rows = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    let seqs: Vec<i64> = all_rows.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, vec![1, 2, 3, 4], "opening + three events, in order");

    let second_page = scenario
        .store()
        .cases()
        .events(org.id, case.id, Some(2), 50)
        .expect("events after seq 2");
    assert_eq!(
        second_page
            .iter()
            .map(|event| event.kind)
            .collect::<Vec<_>>(),
        vec![RecordEventKind::FieldsFilled, RecordEventKind::StepEntered,]
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
    );

    let with_limit = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 2)
        .expect("events with limit");
    assert_eq!(with_limit.len(), 2);
}

#[test]
fn event_with_same_key_does_not_duplicate() {
    let scenario = Scenario::new("idempotency");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    let new = || NewRecordEvent {
        execution_id: None,
        kind: RecordEventKind::ActionExecuted,
        actor_kind: EventActor::Attendant,
        actor_ref: Some("@attendant:matrix"),
        payload_json: "{\"action\":\"inform_address\"}".to_owned(),
        idempotency_key: Some("action-1"),
    };
    let first_value = scenario
        .store()
        .cases()
        .register_event(org.id, case.id, new())
        .expect("first event");
    let second_value = scenario
        .store()
        .cases()
        .register_event(org.id, case.id, new())
        .expect("repetition returns the same event");

    assert_eq!(first_value.id, second_value.id);
    assert_eq!(first_value.seq, second_value.seq);
    assert_eq!(second_value.actor_ref.as_deref(), Some("@attendant:matrix"));

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    assert_eq!(events.len(), 2, "opening + one action, without a duplicate");
}

#[test]
fn event_of_execution_of_other_org_is_refused() {
    let scenario = Scenario::new("event-execution");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");
    let agent_b = scenario.agent(&org_b, "b");
    let conversation_b = scenario.conversation(&org_b, &agent_b);
    let case_b = scenario
        .store()
        .cases()
        .by_conversation(org_b.id, conversation_b.id)
        .expect("query")
        .expect("Case B");
    let execution_of_b = scenario.execution_active(&org_b, case_b.id, scenario.store().now());
    let execution_of_b: poph_types::ExecutionId = execution_of_b.parse().expect("id");

    let conversation_a = scenario.conversation(&org_a, &agent_a);
    let case_a = scenario
        .store()
        .cases()
        .by_conversation(org_a.id, conversation_a.id)
        .expect("query")
        .expect("Case A");

    let error = scenario
        .store()
        .cases()
        .register_event(
            org_a.id,
            case_a.id,
            NewRecordEvent {
                execution_id: Some(execution_of_b),
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect_err("an execution of another org does not enter the event");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::NotFound { .. })
        ),
        "veio {error:?}"
    );
}

#[test]
fn case_created_by_repository_starts_open_and_without_conversation() {
    let scenario = Scenario::new("detached-case");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");

    let case = scenario
        .store()
        .cases()
        .create(
            org.id,
            NewRecord {
                conversation_id: None,
                agent_id: agent.id,
                channel: "whatsapp".to_owned(),
                external_peer: None,
            },
        )
        .expect("creates the case without a conversation");
    assert_eq!(case.status, RecordStatus::Open);
    assert_eq!(case.conversation_id, None);
    assert!(
        scenario
            .store()
            .cases()
            .by_conversation(org.id, ConversationId::generate())
            .expect("query")
            .is_none()
    );
}

#[test]
fn case_survives_deleted_conversation() {
    let scenario = Scenario::new("retention");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    scenario
        .connection()
        .execute(
            "DELETE FROM conversations WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.id.to_string(), conversation.id.to_string()],
        )
        .expect("deletes the conversation");

    let later = scenario
        .store()
        .cases()
        .get(org.id, case.id)
        .expect("the case remains readable");
    assert_eq!(later.conversation_id, None);
    assert_eq!(later.agent_id, agent.id, "the interaction snapshot remains");

    let list = scenario
        .store()
        .cases()
        .list(org.id, &Default::default(), Page::default())
        .expect("list");
    assert_eq!(list.len(), 1, "an orphan case remains in the list");
}

#[test]
fn case_id_is_uuid_v7() {
    let scenario = Scenario::new("id");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    let text = case.id.to_string();
    let uuid = uuid::Uuid::parse_str(&text).expect("id is a UUID");
    assert_eq!(uuid.get_version_num(), 7);
    let _: OrgId = org.id;
    let _: AgentId = agent.id;
}

#[test]
fn event_of_execution_of_other_case_in_same_org_is_refused() {
    let scenario = Scenario::new("event-execution-case");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");

    let conversation_1 = scenario.conversation(&org, &agent);
    let case_1 = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation_1.id)
        .expect("query")
        .expect("Case 1");
    let execution = scenario.execution_active(&org, case_1.id, scenario.store().now());
    let execution: poph_types::ExecutionId = execution.parse().expect("id");

    let conversation_2 = scenario.conversation(&org, &agent);
    let case_2 = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation_2.id)
        .expect("query")
        .expect("Case 2");

    let same_service = scenario
        .store()
        .cases()
        .register_event(
            org.id,
            case_1.id,
            NewRecordEvent {
                execution_id: Some(execution),
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect("event in the execution’s own case");
    assert_eq!(
        same_service.execution_id.map(|id| id.to_string()),
        Some(execution.to_string())
    );

    let error = scenario
        .store()
        .cases()
        .register_event(
            org.id,
            case_2.id,
            NewRecordEvent {
                execution_id: Some(execution),
                kind: RecordEventKind::StepEntered,
                actor_kind: EventActor::Agent,
                actor_ref: None,
                payload_json: "{}".to_owned(),
                idempotency_key: None,
            },
        )
        .expect_err("an execution of another interaction does not enter the event");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::NotFound { .. })
        ),
        "veio {error:?}"
    );
}

#[test]
fn conversation_without_case_that_is_closed_gains_closed_case() {
    let scenario = Scenario::new("without-case");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let conversation = scenario.conversation(&org, &agent);
    let case_original = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("Case");

    scenario
        .connection()
        .execute(
            "DELETE FROM cases WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.id.to_string(), case_original.id.to_string()],
        )
        .expect("removes the case");

    let closed = scenario.close(&org, &conversation);
    assert_eq!(closed.status, ConversationStatus::Closed);

    let case = scenario
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .expect("query")
        .expect("the closed conversation got a case");
    assert_eq!(case.status, RecordStatus::Closed);
    assert_eq!(case.closed_by, Some(ClosedBy::Admin));
    assert_eq!(case.opened_at, conversation.created_at);

    let events = scenario
        .store()
        .cases()
        .events(org.id, case.id, None, 50)
        .expect("events");
    assert_eq!(
        events.last().map(|event| event.kind),
        Some(RecordEventKind::RecordClosed)
    );
}

#[test]
fn closing_by_agent_is_atomic_with_audit() {
    let c = Scenario::new("fx25-atomicidade");
    let org = c.org("fx25");
    let agent = c.agent(&org, "fx25");
    let conversation = c.conversation(&org, &agent);
    let case = c
        .store()
        .cases()
        .by_conversation(org.id, conversation.id)
        .unwrap()
        .unwrap();
    let execution = c.execution_active(&org, case.id, 1);
    let conn = c.connection();
    conn.execute_batch("CREATE TRIGGER failure_audit_fx25 BEFORE INSERT ON audit_log WHEN NEW.action = 'close' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;").unwrap();
    assert!(
        c.store()
            .conversations()
            .close_by_agent(org.id, conversation.id, agent.id, "resolvido".into())
            .is_err()
    );
    assert_eq!(
        c.store()
            .conversations()
            .get(org.id, conversation.id)
            .unwrap()
            .status,
        ConversationStatus::Open
    );
    assert_eq!(
        c.store().cases().get(org.id, case.id).unwrap().status,
        RecordStatus::Open
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM flow_executions WHERE id=?1",
            [&execution],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "active");
    assert!(
        c.store()
            .cases()
            .events(org.id, case.id, None, 50)
            .unwrap()
            .iter()
            .all(|e| e.kind != RecordEventKind::RecordClosed)
    );
    let n: i64 = conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE action='close' AND entity_id=?1",
            [conversation.id.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0);
    conn.execute_batch("DROP TRIGGER failure_audit_fx25;")
        .unwrap();
    assert!(
        c.store()
            .conversations()
            .close_by_agent(org.id, conversation.id, agent.id, "resolvido".into())
            .unwrap()
    );
    assert!(
        !c.store()
            .conversations()
            .close_by_agent(org.id, conversation.id, agent.id, "resolvido".into())
            .unwrap()
    );
}

#[test]
fn message_after_closing_by_agent_reopens_conversation_and_case() {
    let c = Scenario::new("fx25-cycle");
    let org = c.org("fx25-cycle");
    let agent = c.agent(&org, "fx25-cycle");
    let integration = c.integration(&org, &agent);
    let first = c
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "FX25-1"))
        .unwrap();
    let conversation = first.message.conversation_id;
    let case = c
        .store()
        .cases()
        .by_conversation(org.id, conversation)
        .unwrap()
        .unwrap();
    c.store()
        .conversations()
        .close_by_agent(org.id, conversation, agent.id, "resolvido".into())
        .unwrap();
    let second = c
        .store()
        .inbox()
        .receive_from_channel(org.id, entry(integration, agent.id, "FX25-2"))
        .unwrap();
    let other = second.message.conversation_id;
    assert_eq!(conversation, other, "the same conversation reopened");
    let reopened_case = c
        .store()
        .cases()
        .by_conversation(org.id, other)
        .unwrap()
        .unwrap();
    assert_eq!(case.id, reopened_case.id, "the same case reopened");
    assert_eq!(reopened_case.status, RecordStatus::Open);
    assert_eq!(reopened_case.closed_at, None);
}

#[test]
fn closing_by_agent_respects_org_and_identity() {
    let c = Scenario::new("fx25-isolation");
    let a = c.org("fx25-org-a");
    let b = c.org("fx25-org-b");
    let agent_a = c.agent(&a, "fx25-a");
    let another = c.agent(&a, "fx25-other");
    let conversation = c.conversation(&a, &agent_a);
    assert!(
        c.store()
            .conversations()
            .close_by_agent(b.id, conversation.id, agent_a.id, "end".into())
            .is_err()
    );
    assert!(
        c.store()
            .conversations()
            .close_by_agent(a.id, conversation.id, another.id, "end".into())
            .is_err()
    );
    assert_eq!(
        c.store()
            .conversations()
            .get(a.id, conversation.id)
            .unwrap()
            .status,
        ConversationStatus::Open
    );
}
