use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use poph_store::migrations::{HARNESS_MIGRATIONS, migrate};
use poph_store::{
    Agent, AgentChange, CategoryChange, Conversation, ConversationStatus, DepartmentChange,
    Direction, ExecutionStart, ExecutionState, FlowChange, FlowFilter, FlowTransition, NewAgent,
    NewAuditEntry, NewCategory, NewConversation, NewDepartment, NewFlow, NewInboxItem, NewMessage,
    NewOrg, NewOutboxItem, NewRecord, NewRecordEvent, Org, OrgChange, OutboxState, Page, Received,
    RevisionPublication, Role, Status, Store, StoreError, TransitionEffect, TransitionExtras,
    file_version,
};
use poph_types::{
    ConversationId, DomainError, EventActor, ExecutionStatus, InboxId, IntegrationId, MessageId,
    OrgId, RecordEventKind,
};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Option<Arc<Store>>,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let folder =
            std::env::temp_dir().join(format!("poph-store-{label}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self {
            folder,
            store: Some(Arc::new(store)),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_deref().expect("live store")
    }

    fn shared(&self) -> Arc<Store> {
        Arc::clone(self.store.as_ref().expect("live store"))
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn create_org(store: &Store, slug: &str) -> Org {
    store
        .orgs()
        .create(NewOrg {
            name: format!("Org {slug}"),
            slug: slug.to_owned(),
            config_json: String::new(),
        })
        .expect("creates the org")
}

fn create_agent(store: &Store, org: &Org, slug: &str) -> Agent {
    let new = NewAgent {
        name: format!("Agent {slug}"),
        slug: slug.to_owned(),
        ..NewAgent::default()
    };
    store
        .agents()
        .create(org.id, new)
        .expect("creates the agent")
}

fn create_conversation(store: &Store, org: &Org, agent: &Agent) -> Conversation {
    store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: Some("test".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn write_message(store: &Store, org: &Org, conversation: &Conversation, text: &str) -> MessageId {
    store
        .messages()
        .write(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Inbound,
                role: Role::User,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect("records the message")
        .id
}

#[test]
fn migration_creates_prd_schema_and_is_idempotent() {
    let scenario = Scenario::new("migration");
    let store = scenario.store();

    let tables = store.tables().expect("lists tables");
    for expected in [
        "orgs",
        "admin_tokens",
        "product_categories",
        "products",
        "departments",
        "agents",
        "agent_product_categories",
        "agent_instructions",
        "knowledge_groups",
        "knowledge_items",
        "agent_knowledge_groups",
        "file_library",
        "integrations",
        "conversations",
        "messages",
        "attachments",
        "carts",
        "cart_items",
        "inbox",
        "outbox",
        "turns",
        "audit_log",
        "message_channel_refs",
        "message_reactions",
        "message_reaction_events",
        "message_reaction_pending",
        "message_reaction_dirty_chats",
        "message_replies",
        "contact_avatars",
        "matrix_orgs",
        "matrix_rooms",
        "matrix_spaces",
        "matrix_state",
        "matrix_failures",
        "schema_migrations",
    ] {
        assert!(
            tables.iter().any(|table| table == expected),
            "table {expected} not created; existing: {tables:?}"
        );
    }

    let path = store.harness_path().to_path_buf();
    assert_eq!(
        file_version(&path).expect("reads version"),
        Some(poph_store::harness_target_version())
    );
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());

    let reports = store.migrate().expect("migrates again");
    assert!(reports.already_up_to_date(), "{reports:?}");
    assert_eq!(
        file_version(&path).expect("reads version"),
        Some(poph_store::harness_target_version())
    );

    let rag_path = store.rag_path().to_path_buf();
    assert_eq!(file_version(&rag_path).expect("reads version"), Some(0));
}

#[test]
fn every_business_table_has_org_id() {
    let scenario = Scenario::new("org-id");
    let store = scenario.store();
    let without_org = [
        "conversation_participants",
        "conversation_reads",
        "orgs",
        "schema_migrations",
    ];
    let mut verified = 0;
    for table in store.tables().expect("lists tables") {
        if without_org.contains(&table.as_str()) {
            continue;
        }
        let columns = store.columns(&table).expect("reads columns");
        assert!(
            columns.iter().any(|column| column == "org_id"),
            "table {table} has no org_id; columns: {columns:?}"
        );
        verified += 1;
    }
    assert!(verified >= 20, "too few tables verified: {verified}");
}

#[test]
fn no_repository_reads_record_of_other_org() {
    let scenario = Scenario::new("isolation");
    let store = scenario.store();
    let org_a = create_org(store, "org-a");
    let org_b = create_org(store, "org-b");

    let category = store
        .categories()
        .create(
            org_a.id,
            NewCategory {
                name: "Pest control".to_owned(),
                description: String::new(),
            },
        )
        .expect("category");
    let department = store
        .departments()
        .create(
            org_a.id,
            NewDepartment {
                name: "Sales".to_owned(),
                description: String::new(),
            },
        )
        .expect("department");
    let agent = create_agent(store, &org_a, "agent-a");
    store
        .agents()
        .define_categories(org_a.id, agent.id, agent.version, &[category.id])
        .expect("links category");
    store
        .instructions()
        .save(org_a.id, agent.id, 0, "{}", "# A", true)
        .expect("instructions");
    let conversation = create_conversation(store, &org_a, &agent);
    let message = write_message(store, &org_a, &conversation, "oi");
    let turn = store
        .turns()
        .start(org_a.id, conversation.id, Some(agent.id))
        .expect("turn");
    let entry = store
        .inbox()
        .receive(
            org_a.id,
            NewInboxItem {
                integration_id: IntegrationId::generate(),
                external_id: "wamid-1".to_owned(),
                event_json: "{}".to_owned(),
            },
        )
        .expect("inbox")
        .1;
    let output = store
        .outbox()
        .enqueue(
            org_a.id,
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{}".to_owned(),
            },
        )
        .expect("outbox")
        .1;
    let token = store
        .tokens()
        .create(Some(org_a.id), "token A", "hash-a")
        .expect("token");
    store
        .audit()
        .register(
            Some(org_a.id),
            NewAuditEntry {
                actor_kind: "system".to_owned(),
                actor_id: None,
                action: "create".to_owned(),
                entity: "agent".to_owned(),
                entity_id: Some(agent.id.to_string()),
                detail_json: "{}".to_owned(),
            },
        )
        .expect("audit");

    let not_found = |result: Result<(), poph_store::StoreError>| match result {
        Err(poph_store::StoreError::Domain(DomainError::NotFound { .. })) => true,
        another => panic!("expected not found, got {another:?}"),
    };

    not_found(store.categories().get(org_b.id, category.id).map(|_| ()));
    assert!(
        store
            .categories()
            .list(org_b.id, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(store.departments().get(org_b.id, department.id).map(|_| ()));
    assert!(
        store
            .departments()
            .list(org_b.id, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(store.agents().get(org_b.id, agent.id).map(|_| ()));
    assert!(
        store
            .agents()
            .list(org_b.id, Page::default())
            .expect("list")
            .is_empty()
    );
    assert!(
        store
            .agents()
            .categories(org_b.id, agent.id)
            .expect("categories")
            .is_empty()
    );
    not_found(store.instructions().get(org_b.id, agent.id).map(|_| ()));
    not_found(
        store
            .conversations()
            .get(org_b.id, conversation.id)
            .map(|_| ()),
    );
    assert!(
        store
            .conversations()
            .list(org_b.id, None, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(
        store
            .conversations()
            .agent(org_b.id, conversation.id)
            .map(|_| ()),
    );
    assert!(
        store
            .messages()
            .list(org_b.id, conversation.id, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(
        store
            .messages()
            .get(org_b.id, conversation.id, message)
            .map(|_| ()),
    );
    assert_eq!(
        store
            .messages()
            .count_rows(org_b.id, conversation.id)
            .expect("counts"),
        0
    );
    not_found(store.turns().get(org_b.id, turn.id).map(|_| ()));
    assert!(
        store
            .turns()
            .list(org_b.id, conversation.id, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(store.inbox().get(org_b.id, entry.id).map(|_| ()));
    assert!(
        store
            .inbox()
            .list_pending(org_b.id, 100)
            .expect("list")
            .is_empty()
    );
    not_found(store.outbox().get(org_b.id, output.id).map(|_| ()));
    assert!(
        store
            .outbox()
            .list_pending(org_b.id, 100)
            .expect("list")
            .is_empty()
    );
    assert!(
        store
            .tokens()
            .list(org_b.id, Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(store.tokens().get(org_b.id, token.id).map(|_| ()));
    assert!(
        store
            .audit()
            .list(org_b.id, Page::default())
            .expect("list")
            .is_empty()
    );

    assert_eq!(
        store
            .messages()
            .count_rows(org_a.id, conversation.id)
            .expect("counts"),
        1
    );
    assert_eq!(
        store
            .inbox()
            .list_pending(org_a.id, 100)
            .expect("list")
            .len(),
        1
    );

    let flow = store
        .flows()
        .create(
            org_a.id,
            NewFlow {
                slug: "schedule_visit".to_owned(),
                name: "Schedule visit".to_owned(),
                description: String::new(),
                draft_source: String::new(),
            },
        )
        .expect("flow");
    store
        .flows()
        .release(org_a.id, agent.id, flow.id)
        .expect("releases to the agent of org A");
    not_found(store.flows().get(org_b.id, flow.id).map(|_| ()));
    assert!(
        store
            .flows()
            .by_slug(org_b.id, "schedule_visit")
            .expect("by slug")
            .is_none()
    );
    assert!(
        store
            .flows()
            .list(org_b.id, &FlowFilter::default(), Page::default())
            .expect("list")
            .is_empty()
    );
    assert!(
        store
            .flows()
            .list_from_agent(org_b.id, agent.id)
            .expect("list")
            .is_empty()
    );
    not_found(
        store
            .flows()
            .list_agents_of_flow(org_b.id, flow.id)
            .map(|_| ()),
    );
    not_found(store.flows().release(org_b.id, agent.id, flow.id));
    not_found(
        store
            .flows()
            .update(org_b.id, flow.id, 1, FlowChange::default())
            .map(|_| ()),
    );
    not_found(store.flows().delete(org_b.id, flow.id, true).map(|_| ()));
    store
        .flows()
        .get(org_a.id, flow.id)
        .expect("org A keeps seeing its flow");

    let flow_version = store
        .flows()
        .get(org_a.id, flow.id)
        .expect("flow of org A")
        .version;
    let publication = |expected: u64| RevisionPublication {
        expected,
        source: "flow(id = \"schedule_visit\")".to_owned(),
        definition_json: "{}".to_owned(),
        schema_version: Some(1),
        resolutions_json: "{}".to_owned(),
        actor_kind: "cli".to_owned(),
        actor_id: None,
    };
    let revision = store
        .revisions()
        .publish_revision(org_a.id, flow.id, publication(flow_version))
        .expect("publishes revision 1 in org A");
    not_found(store.revisions().get(org_b.id, flow.id, 1).map(|_| ()));
    not_found(
        store
            .revisions()
            .get_by_id(org_b.id, revision.id)
            .map(|_| ()),
    );
    not_found(store.revisions().current(org_b.id, flow.id).map(|_| ()));
    not_found(
        store
            .revisions()
            .list(org_b.id, flow.id, None, 10)
            .map(|_| ()),
    );
    not_found(
        store
            .revisions()
            .publish_revision(org_b.id, flow.id, publication(flow_version + 1))
            .map(|_| ()),
    );
    assert_eq!(
        store
            .revisions()
            .list(org_a.id, flow.id, None, 10)
            .expect("list of org A")
            .len(),
        1,
        "org A keeps its revision"
    );

    let case = store
        .cases()
        .create(
            org_a.id,
            NewRecord {
                conversation_id: None,
                agent_id: agent.id,
                channel: "cli".to_owned(),
                external_peer: Some("fictional-client-a".to_owned()),
            },
        )
        .expect("case of org A");
    not_found(store.cases().get(org_b.id, case.id).map(|_| ()));
    assert!(
        store
            .cases()
            .by_conversation(org_b.id, conversation.id)
            .expect("by conversation")
            .is_none()
    );
    assert!(
        store
            .cases()
            .list(org_b.id, &Default::default(), Page::default())
            .expect("list")
            .is_empty()
    );
    not_found(
        store
            .cases()
            .events(org_b.id, case.id, None, 10)
            .map(|_| ()),
    );
    not_found(
        store
            .cases()
            .register_event(
                org_b.id,
                case.id,
                NewRecordEvent {
                    execution_id: None,
                    kind: RecordEventKind::RecordOpened,
                    actor_kind: EventActor::System,
                    actor_ref: None,
                    payload_json: "{}".to_owned(),
                    idempotency_key: None,
                },
            )
            .map(|_| ()),
    );
    not_found(
        store
            .cases()
            .close_without_conversation(org_b.id, case.id, case.version, "intrusion")
            .map(|_| ()),
    );

    let state_initial = || ExecutionState {
        status: ExecutionStatus::Active,
        current_node: "collection".to_owned(),
        data_json: "{}".to_owned(),
        acting_actors: Vec::new(),
        result: None,
        reason: None,
    };
    let opening = || ExecutionStart {
        case: case.id,
        flow: flow.id,
        revision: revision.id,
        actor: EventActor::Attendant,
        actor_ref: Some("token-ficticio"),
        jev_decision: None,
        initial_state: state_initial(),
        inbound_effects: vec![TransitionEffect {
            key: "inbox/0".to_owned(),
            kind: "message_to_customer".to_owned(),
            payload_json: "{\"text\":\"hello\"}".to_owned(),
        }],
        idempotency_key: None,
    };
    let opened = store
        .executions()
        .start_execution(org_a.id, opening())
        .expect("opens the execution in org A");
    let execution = opened.execution.id;
    let effect = opened.effects[0].id;

    not_found(store.executions().get(org_b.id, execution).map(|_| ()));
    assert!(
        store
            .executions()
            .active_of_case(org_b.id, case.id)
            .expect("active")
            .is_none()
    );
    assert!(
        store
            .executions()
            .from_case(org_b.id, case.id, 10)
            .expect("of the case")
            .is_empty()
    );
    not_found(store.executions().stages(org_b.id, execution).map(|_| ()));
    not_found(store.executions().effects(org_b.id, execution).map(|_| ()));
    assert!(
        store
            .executions()
            .active_by_revision(org_b.id, flow.id)
            .expect("active by revision")
            .is_empty()
    );
    not_found(
        store
            .executions()
            .start_execution(org_b.id, opening())
            .map(|_| ()),
    );
    not_found(
        store
            .executions()
            .apply_transition(
                org_b.id,
                execution,
                opened.execution.version,
                &FlowTransition {
                    new_state: state_initial(),
                    events: Vec::new(),
                    effects: Vec::new(),
                    closes_service: false,
                    repeated: false,
                    rule_error: false,
                },
                "intruder-key",
                TransitionExtras::default(),
            )
            .map(|_| ()),
    );
    assert!(
        store
            .executions()
            .opening_already_done(org_b.id, case.id, flow.id, "intruder-key")
            .expect("opening already done")
            .is_none()
    );
    assert!(
        !store
            .executions()
            .transition_already_applied(org_b.id, execution, "intruder-key")
            .expect("transition already applied")
    );

    not_found(store.effects().get(org_b.id, effect).map(|_| ()));
    assert!(
        store
            .effects()
            .list_pending(org_b.id, 100)
            .expect("pending")
            .is_empty()
    );
    assert!(
        store.effects().start_send(org_b.id, effect).is_err(),
        "org B cannot start the delivery of an effect of org A"
    );
    store
        .effects()
        .confirm_send(org_b.id, effect)
        .expect("confirming without a row is not a database error");
    store
        .effects()
        .fail_send(org_b.id, effect, "intrusion", true, None)
        .expect("failing without a row is not a database error");
    store
        .effects()
        .adiar(org_b.id, effect, 1_700_000_000_000)
        .expect("postponing without a row is not a database error");
    let intacto = store
        .effects()
        .get(org_a.id, effect)
        .expect("the effect of org A is still there");
    assert_eq!(intacto.attempts, 0);
    assert_eq!(intacto.last_error, None);
    assert_eq!(intacto.next_attempt, None);
    assert_eq!(intacto.sent_at, None);

    assert_eq!(
        store
            .executions()
            .from_case(org_a.id, case.id, 10)
            .expect("of the case in org A")
            .len(),
        1
    );
    assert_eq!(
        store
            .cases()
            .events(org_a.id, case.id, None, 50)
            .expect("events of org A")
            .len(),
        3,
        "case opened + flow started + the entry effect created"
    );
    assert_eq!(
        store
            .effects()
            .list_pending(org_a.id, 100)
            .expect("pending of org A")
            .len(),
        1
    );
}

#[test]
fn version_conflict_returns_typed_error_in_all_editable_entities() {
    let scenario = Scenario::new("conflict");
    let store = scenario.store();
    let org = create_org(store, "conflict-org");
    let agent = create_agent(store, &org, "conflict-agent");
    let category = store
        .categories()
        .create(
            org.id,
            NewCategory {
                name: "Category".to_owned(),
                description: String::new(),
            },
        )
        .expect("category");
    let department = store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Department".to_owned(),
                description: String::new(),
            },
        )
        .expect("department");
    let conversation = create_conversation(store, &org, &agent);
    store
        .instructions()
        .save(org.id, agent.id, 0, "{}", "# v1", true)
        .expect("instructions");

    let checks_conflict = |result: Result<(), poph_store::StoreError>| match result {
        Err(error) if error.is_version_conflict() => {}
        another => panic!("expected version conflict, got {another:?}"),
    };

    checks_conflict(
        store
            .orgs()
            .update(
                org.id,
                org.version + 5,
                OrgChange {
                    name: Some("Another name".to_owned()),
                    ..OrgChange::default()
                },
            )
            .map(|_| ()),
    );
    checks_conflict(
        store
            .agents()
            .update(
                org.id,
                agent.id,
                agent.version + 5,
                AgentChange {
                    model: Some("other".to_owned()),
                    ..AgentChange::default()
                },
            )
            .map(|_| ()),
    );
    checks_conflict(
        store
            .categories()
            .update(
                org.id,
                category.id,
                category.version + 5,
                CategoryChange {
                    name: Some("Other".to_owned()),
                    ..CategoryChange::default()
                },
            )
            .map(|_| ()),
    );
    checks_conflict(
        store
            .departments()
            .update(
                org.id,
                department.id,
                department.version + 5,
                DepartmentChange {
                    name: Some("Other".to_owned()),
                    ..DepartmentChange::default()
                },
            )
            .map(|_| ()),
    );
    checks_conflict(
        store
            .conversations()
            .change_status(
                org.id,
                conversation.id,
                conversation.version + 5,
                ConversationStatus::Closed,
                None,
            )
            .map(|_| ()),
    );
    checks_conflict(
        store
            .instructions()
            .save(org.id, agent.id, 9, "{}", "# v2", true)
            .map(|_| ()),
    );

    let updated = store
        .agents()
        .update(
            org.id,
            agent.id,
            agent.version,
            AgentChange {
                model: Some("gemini-3.8-flash-tiered".to_owned()),
                status: Some(Status::Inactive),
                ..AgentChange::default()
            },
        )
        .expect("updates");
    assert_eq!(updated.version, agent.version + 1);
    assert_eq!(updated.status, Status::Inactive);
}

#[test]
fn message_repeated_by_external_id_does_not_duplicate() {
    let scenario = Scenario::new("idempotent-message");
    let store = scenario.store();
    let org = create_org(store, "org-msg");
    let agent = create_agent(store, &org, "agent-msg");
    let conversation = create_conversation(store, &org, &agent);

    let fresh = || NewMessage {
        conversation_id: conversation.id,
        direction: Direction::Inbound,
        role: Role::User,
        origin: poph_store::Origin::Agent,
        author_name: None,
        text: "good morning".to_owned(),
        attachments_json: "[]".to_owned(),
        external_id: Some("wamid-42".to_owned()),
        turn_id: None,
    };
    let first = store.messages().write(org.id, fresh()).expect("records");
    let second = store.messages().write(org.id, fresh()).expect("regrava");
    assert_eq!(first.id, second.id, "the second write returns the same");
    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts"),
        1
    );
}

#[test]
fn entry_and_output_are_idempotent_by_prd_key() {
    let scenario = Scenario::new("boxes");
    let store = scenario.store();
    let org = create_org(store, "boxes-org");
    let agent = create_agent(store, &org, "boxes-agent");
    let conversation = create_conversation(store, &org, &agent);
    let integration = IntegrationId::generate();

    let entry = || NewInboxItem {
        integration_id: integration,
        external_id: "wamid-7".to_owned(),
        event_json: "{\"text\":\"hi\"}".to_owned(),
    };
    let (first_value, item) = store.inbox().receive(org.id, entry()).expect("inbox");
    assert_eq!(first_value, Received::New);
    let (second_value, repeated_value) = store.inbox().receive(org.id, entry()).expect("reentrega");
    assert_eq!(second_value, Received::Duplicate);
    assert_eq!(repeated_value.id, item.id);
    assert_eq!(
        store.inbox().list_pending(org.id, 100).expect("list").len(),
        1
    );

    store
        .inbox()
        .mark_processed(org.id, item.id, None)
        .expect("processes");
    assert!(
        store
            .inbox()
            .list_pending(org.id, 100)
            .expect("list")
            .is_empty()
    );

    let turn = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn");
    let output = || NewOutboxItem {
        conversation_id: conversation.id,
        turn_id: turn.id,
        seq: 0,
        kind: "text".to_owned(),
        content_json: "{\"text\":\"hello\"}".to_owned(),
    };
    let (new, output_item) = store.outbox().enqueue(org.id, output()).expect("outbox");
    assert!(new);
    let (new_again, repeated_value) = store
        .outbox()
        .enqueue(org.id, output())
        .expect("repeated outbox");
    assert!(!new_again);
    assert_eq!(repeated_value.id, output_item.id);

    store
        .outbox()
        .change_state(org.id, output_item.id, OutboxState::Sending, None)
        .expect("sending");
    assert_eq!(
        store
            .outbox()
            .list_pending(org.id, 100)
            .expect("list")
            .len(),
        1
    );
    store
        .outbox()
        .change_state(org.id, output_item.id, OutboxState::Sent, None)
        .expect("sent");
    assert!(
        store
            .outbox()
            .list_pending(org.id, 100)
            .expect("list")
            .is_empty()
    );
}

#[test]
fn turn_keeps_why_and_audit_keeps_who() {
    let scenario = Scenario::new("turn");
    let store = scenario.store();
    let org = create_org(store, "turn-org");
    let agent = create_agent(store, &org, "turn-agent");
    let conversation = create_conversation(store, &org, &agent);

    let turn = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn");
    let end = poph_store::TurnFinalization {
        state: Some(poph_store::TurnState::Completed),
        times_json: Some("{\"llm_ms\":6500}".to_owned()),
        input_tokens: Some(1200),
        output_tokens: Some(80),
        ..poph_store::TurnFinalization::default()
    };
    let closed = store
        .turns()
        .finalise(org.id, turn.id, end)
        .expect("closes");
    assert_eq!(closed.state, poph_store::TurnState::Completed);
    assert!(closed.finished_at.is_some());

    let registration = store
        .audit()
        .register(
            Some(org.id),
            NewAuditEntry {
                actor_kind: "admin_token".to_owned(),
                actor_id: Some("token-1".to_owned()),
                action: "update".to_owned(),
                entity: "agent".to_owned(),
                entity_id: Some(agent.id.to_string()),
                detail_json: "{\"field\":\"model\"}".to_owned(),
            },
        )
        .expect("audit");
    assert_eq!(registration.action, "update");
    assert_eq!(
        store
            .audit()
            .list(org.id, Page::default())
            .expect("list")
            .len(),
        1
    );
}

#[test]
fn ten_thousand_concurrent_writes_without_busy_and_without_loss() {
    let scenario = Scenario::new("concurrency");
    let store = scenario.store();
    let org = create_org(store, "concurrency-org");
    let agent = create_agent(store, &org, "concurrency-agent");
    let conversation = create_conversation(store, &org, &agent);

    const THREADS: usize = 10;
    const BY_THREAD: usize = 1000;
    let barreira = Arc::new(Barrier::new(THREADS));
    let org_id: OrgId = org.id;
    let conversation_id = conversation.id;
    let mut tasks = Vec::with_capacity(THREADS);
    for thread_id in 0..THREADS {
        let store = scenario.shared();
        let barreira = Arc::clone(&barreira);
        tasks.push(thread::spawn(move || {
            barreira.wait();
            for index in 0..BY_THREAD {
                store
                    .messages()
                    .write(
                        org_id,
                        NewMessage {
                            conversation_id,
                            direction: Direction::Inbound,
                            role: Role::User,
                            text: format!("message {thread_id}-{index}"),
                            attachments_json: "[]".to_owned(),
                            external_id: None,
                            turn_id: None,
                            origin: poph_store::Origin::Agent,
                            author_name: None,
                        },
                    )
                    .expect("concurrent write cannot fail");
            }
        }));
    }
    for task in tasks {
        task.join().expect("thread concluiu");
    }

    assert_eq!(
        store
            .messages()
            .count_rows(org.id, conversation.id)
            .expect("counts"),
        (THREADS * BY_THREAD) as u64,
        "no write may be lost"
    );
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());
}

#[test]
fn invalid_entry_does_not_drop_batch() {
    let scenario = Scenario::new("error-in-batch");
    let store = scenario.store();
    let org = create_org(store, "error-org");

    let error = store
        .orgs()
        .create(NewOrg {
            name: "Repeated".to_owned(),
            slug: "error-org".to_owned(),
            config_json: String::new(),
        })
        .expect_err("a repeated slug must fail");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::Validation { .. })
        ),
        "veio {error:?}"
    );

    let other = create_org(store, "error-org-2");
    assert_eq!(other.status, Status::Active);
    assert_eq!(store.orgs().list(Page::default()).expect("list").len(), 2);

    let missing = store
        .agents()
        .get(org.id, poph_types::AgentId::generate())
        .expect_err("nonexistent agent");
    assert!(missing.is_not_found(), "veio {missing:?}");
}

#[test]
fn external_tenant_is_unique_and_looked_up() {
    let scenario = Scenario::new("external-tenant");
    let store = scenario.store();
    let created = store
        .orgs()
        .create_with_external_tenant(
            NewOrg {
                name: "Acme".to_owned(),
                slug: "acme".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some("acme-prod".to_owned()),
        )
        .expect("creates the org with an external identifier");
    assert_eq!(created.external_tenant_id.as_deref(), Some("acme-prod"));

    let found = store
        .orgs()
        .by_external_tenant("acme-prod")
        .expect("lookup by external identifier")
        .expect("the org of the identifier");
    assert_eq!(found.id, created.id);
    assert!(
        store
            .orgs()
            .by_external_tenant("unknown")
            .expect("unknown lookup")
            .is_none()
    );

    let duplicate = store
        .orgs()
        .create_with_external_tenant(
            NewOrg {
                name: "Other".to_owned(),
                slug: "other".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some("acme-prod".to_owned()),
        )
        .expect_err("a repeated identifier must fail");
    assert!(
        matches!(
            duplicate,
            poph_store::StoreError::Domain(DomainError::Conflict { .. })
        ),
        "got {duplicate:?}"
    );

    let plain = create_org(store, "no-tenant");
    assert_eq!(plain.external_tenant_id, None);
    assert_eq!(
        store
            .orgs()
            .get(plain.id)
            .expect("org without identifier")
            .external_tenant_id,
        None
    );

    let updated = store
        .orgs()
        .update_with_external_tenant(
            plain.id,
            plain.version,
            OrgChange::default(),
            Some("plain".to_owned()),
        )
        .expect("updates the identifier");
    assert_eq!(updated.external_tenant_id.as_deref(), Some("plain"));
    assert_eq!(
        store
            .orgs()
            .by_external_tenant("plain")
            .expect("lookup")
            .expect("updated org")
            .id,
        plain.id
    );

    let clash = store
        .orgs()
        .update_with_external_tenant(
            created.id,
            created.version,
            OrgChange::default(),
            Some("plain".to_owned()),
        )
        .expect_err("update with a repeated identifier must fail");
    assert!(
        matches!(
            clash,
            poph_store::StoreError::Domain(DomainError::Conflict { .. })
        ),
        "got {clash:?}"
    );
}

#[test]
fn tokens_appear_only_once_and_revoke_removes_from_authentication() {
    let scenario = Scenario::new("tokens");
    let store = scenario.store();
    let org = create_org(store, "org-token");
    let token = store
        .tokens()
        .create(Some(org.id), "CI", "unique-hash")
        .expect("token");
    assert!(
        store
            .tokens()
            .by_hash("unique-hash")
            .expect("searches")
            .is_some()
    );
    store.tokens().revoke(org.id, token.id).expect("revokes");
    assert!(
        store
            .tokens()
            .by_hash("unique-hash")
            .expect("searches")
            .is_none(),
        "a revoked token does not authenticate"
    );
    assert!(
        matches!(
            store.inbox().get(org.id, InboxId::generate()).map(|_| ()),
            Err(poph_store::StoreError::Domain(DomainError::NotFound { .. }))
        ),
        "a nonexistent inbox item must report not found"
    );
}

#[test]
fn link_between_orgs_is_refused_and_writes_nothing() {
    let scenario = Scenario::new("link-between-orgs");
    let store = scenario.store();
    let org_a = create_org(store, "org-a");
    let org_b = create_org(store, "org-b");
    let agent_a = create_agent(store, &org_a, "agent-a");
    let agent_b = create_agent(store, &org_b, "agent-b");
    let department_b = store
        .departments()
        .create(
            org_b.id,
            NewDepartment {
                name: "Department B".to_owned(),
                description: String::new(),
            },
        )
        .expect("department of B");
    let category_b = store
        .categories()
        .create(
            org_b.id,
            NewCategory {
                name: "Category B".to_owned(),
                description: String::new(),
            },
        )
        .expect("category of B");

    let refused = store
        .agents()
        .update(
            org_a.id,
            agent_a.id,
            agent_a.version,
            AgentChange {
                default_department: Some(department_b.id),
                ..AgentChange::default()
            },
        )
        .expect_err("department of another org");
    assert!(refused.is_not_found(), "veio {refused:?}");
    assert_eq!(
        store
            .agents()
            .get(org_a.id, agent_a.id)
            .expect("agent intact")
            .version,
        agent_a.version,
        "the version cannot move in a refused write"
    );

    let refused = store
        .agents()
        .define_categories(org_a.id, agent_a.id, agent_a.version, &[category_b.id])
        .expect_err("category of another org");
    assert!(refused.is_not_found(), "veio {refused:?}");
    assert!(
        store
            .agents()
            .categories(org_a.id, agent_a.id)
            .expect("categories")
            .is_empty()
    );

    let refused = store
        .conversations()
        .create(
            org_a.id,
            NewConversation {
                agent_id: agent_b.id,
                integration_id: None,
                channel: "cli".to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect_err("agent of another org");
    assert!(
        matches!(refused, poph_store::StoreError::Sqlite(_)),
        "veio {refused:?}"
    );
    assert!(
        store
            .conversations()
            .list(org_a.id, None, Page::default())
            .expect("list")
            .is_empty(),
        "a refused conversation cannot appear"
    );

    let conversation_b = create_conversation(store, &org_b, &agent_b);
    let refused = store
        .messages()
        .write(
            org_a.id,
            NewMessage {
                conversation_id: conversation_b.id,
                direction: Direction::Inbound,
                role: Role::User,
                text: "intrusion".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect_err("conversation of another org");
    assert!(
        matches!(refused, poph_store::StoreError::Sqlite(_)),
        "veio {refused:?}"
    );
    assert_eq!(
        store
            .messages()
            .count_rows(org_b.id, conversation_b.id)
            .expect("counts"),
        0
    );

    let conversation_a = create_conversation(store, &org_a, &agent_a);
    let refused = store
        .turns()
        .start(org_a.id, conversation_a.id, Some(agent_b.id))
        .expect_err("agent of another org");
    assert!(refused.is_not_found(), "veio {refused:?}");
}

#[test]
fn deleting_org_takes_its_data_along() {
    let scenario = Scenario::new("cascata");
    let store = scenario.store();
    let org = create_org(store, "org-cascata");
    let another = create_org(store, "stays-org");
    store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Dep".to_owned(),
                description: String::new(),
            },
        )
        .expect("department");
    let category = store
        .categories()
        .create(
            org.id,
            NewCategory {
                name: "Cat".to_owned(),
                description: String::new(),
            },
        )
        .expect("category");
    let agent = create_agent(store, &org, "cascade-agent");
    store
        .agents()
        .define_categories(org.id, agent.id, agent.version, &[category.id])
        .expect("link");
    store
        .instructions()
        .save(org.id, agent.id, 0, "{}", "# A", true)
        .expect("instructions");
    let conversation = create_conversation(store, &org, &agent);
    write_message(store, &org, &conversation, "oi");
    let turn = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn");

    let refusal = store
        .orgs()
        .delete(org.id)
        .expect_err("refuses with agents");
    assert!(matches!(
        refusal,
        StoreError::Domain(DomainError::Conflict { .. })
    ));
    store.orgs().get(org.id).expect("the org remains");

    let agents_deleted = store.orgs().delete_forced(org.id).expect("exclui a org");
    assert_eq!(agents_deleted, 1);
    assert!(store.orgs().get(org.id).is_err());
    assert!(
        store
            .agents()
            .list(org.id, Page::default())
            .expect("list")
            .is_empty()
    );
    assert_eq!(
        store
            .conversations()
            .list(org.id, None, Page::default())
            .expect("list")
            .len(),
        0
    );
    assert!(store.turns().get(org.id, turn.id).is_err());
    assert!(
        store
            .departments()
            .list(org.id, Page::default())
            .expect("list")
            .is_empty()
    );
    assert!(store.broken_foreign_keys().expect("fk check").is_empty());

    store.orgs().get(another.id).expect("the other org remains");
}

#[test]
fn inactive_agent_opens_no_turn_but_stays_listed_and_editable() {
    let scenario = Scenario::new("inactive-agent");
    let store = scenario.store();
    let org = create_org(store, "inactive-org");
    let agent = create_agent(store, &org, "inactive-agent");

    assert!(agent.can_open_turn());
    store
        .agents()
        .get_for_turn(org.id, agent.id)
        .expect("active agent opens a turn");

    let inactive = store
        .agents()
        .update(
            org.id,
            agent.id,
            agent.version,
            AgentChange {
                status: Some(Status::Inactive),
                ..AgentChange::default()
            },
        )
        .expect("deactivates the agent");
    assert!(
        !inactive.can_open_turn(),
        "D-05: an inactive agent does not open a turn"
    );
    match store.agents().get_for_turn(org.id, agent.id) {
        Err(StoreError::Domain(DomainError::AgentInactive { id, status })) => {
            assert_eq!(id, agent.id.to_string());
            assert_eq!(status, "inactive");
        }
        another => panic!("expected InactiveAgent, got {another:?}"),
    }

    assert!(
        store
            .agents()
            .list(org.id, Page::default())
            .expect("list")
            .iter()
            .any(|item| item.id == agent.id)
    );
    assert!(
        store
            .agents()
            .list_active(org.id)
            .expect("lists active")
            .is_empty()
    );
}

#[test]
fn instructions_of_one_org_neither_appear_nor_are_deleted_in_another() {
    let scenario = Scenario::new("instructions-org");
    let store = scenario.store();
    let org_a = create_org(store, "instructions-org-a");
    let org_b = create_org(store, "instructions-org-b");
    let agent_a = create_agent(store, &org_a, "instructions-agent-a");
    let agent_b = create_agent(store, &org_b, "instructions-agent-b");

    store
        .instructions()
        .save(org_a.id, agent_a.id, 0, "{}", "# A", true)
        .expect("instructions of org A");
    store
        .instructions()
        .save(org_b.id, agent_b.id, 0, "{}", "# B", true)
        .expect("instructions of org B");

    assert!(store.instructions().get(org_b.id, agent_a.id).is_err());
    assert!(store.instructions().get(org_a.id, agent_b.id).is_err());

    let only_b = store
        .instructions()
        .list(org_b.id, Page::default())
        .expect("list B");
    assert_eq!(only_b.len(), 1);
    assert_eq!(only_b[0].agent_id, agent_b.id);
    assert_eq!(only_b[0].markdown, "# B");

    assert!(store.instructions().delete(org_b.id, agent_a.id).is_err());
    assert!(store.instructions().get(org_a.id, agent_a.id).is_ok());

    let first = store
        .instructions()
        .get(org_a.id, agent_a.id)
        .expect("instructions of org A");
    let second = store
        .instructions()
        .save(org_a.id, agent_a.id, first.version, "{}", "# A2", true)
        .expect("updates");
    assert_eq!(second.version, first.version + 1);
    let conflict = store
        .instructions()
        .save(org_a.id, agent_a.id, first.version, "{}", "# A3", true)
        .expect_err("an old version must conflict");
    assert!(conflict.is_version_conflict(), "{conflict:?}");
}

#[test]
fn instructions_version_zero_creates_and_old_version_does_not_recreate() {
    let scenario = Scenario::new("instructions-missing-version");
    let store = scenario.store();
    let org = create_org(store, "instructions-version-org");
    let agent = create_agent(store, &org, "instructions-version-agent");
    let repo = store.instructions();
    let first = repo.save(org.id, agent.id, 0, "{}", "first", true).unwrap();
    assert!(
        repo.save(org.id, agent.id, 0, "{}", "duplicate", true)
            .unwrap_err()
            .is_version_conflict()
    );
    repo.delete(org.id, agent.id).unwrap();
    let error = repo
        .save(org.id, agent.id, first.version, "{}", "old", true)
        .unwrap_err();
    assert!(matches!(
        error,
        StoreError::Domain(DomainError::VersionConflict {
            expected: 1,
            current: 0,
            ..
        })
    ));
    assert!(repo.get(org.id, agent.id).is_err());
    assert_eq!(
        repo.save(org.id, agent.id, 0, "{}", "new", true)
            .unwrap()
            .markdown,
        "new"
    );
}

#[test]
fn orphan_turns_closes_only_those_started_before_boot() {
    let scenario = Scenario::new("orphan");
    let store = scenario.store();
    let org = create_org(store, "orphan-org");
    let agent = create_agent(store, &org, "orphan-agent");
    let conversation = create_conversation(store, &org, &agent);

    let before = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn of the previous process");
    let cutoff = store.now() + 1;
    std::thread::sleep(std::time::Duration::from_millis(5));
    let later = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn of this instance");

    let closed_rows = store
        .turns()
        .fail_orphans(org.id, "interrompido", cutoff)
        .expect("closes the orphans");
    assert_eq!(closed_rows, 1, "only the turn before the start was closed");

    let orphan = store.turns().get(org.id, before.id).expect("orphan");
    assert_eq!(orphan.state, poph_store::TurnState::Failed);
    assert_eq!(orphan.error.as_deref(), Some("interrompido"));
    assert!(orphan.finished_at.is_some());

    let live = store.turns().get(org.id, later.id).expect("live turn");
    assert_eq!(
        live.state,
        poph_store::TurnState::Running,
        "a turn started after the start is not touched"
    );

    let other = create_org(store, "neighbour-org");
    let agent_other = create_agent(store, &other, "neighbour-agent");
    let conversation_other = create_conversation(store, &other, &agent_other);
    let from_other = store
        .turns()
        .start(other.id, conversation_other.id, Some(agent_other.id))
        .expect("neighbour turn");
    assert_eq!(
        store
            .turns()
            .fail_orphans(org.id, "interrompido", i64::MAX)
            .expect("closes again"),
        1,
        "the sweep of one org does not close a turn of another"
    );
    assert_eq!(
        store
            .turns()
            .get(other.id, from_other.id)
            .expect("neighbour turn")
            .state,
        poph_store::TurnState::Running
    );
}

#[test]
fn response_and_output_item_enter_same_write() {
    let scenario = Scenario::new("joint-outbox");
    let store = scenario.store();
    let org = create_org(store, "joint-outbox-org");
    let agent = create_agent(store, &org, "joint-outbox-agent");
    let conversation = create_conversation(store, &org, &agent);
    let turn = store
        .turns()
        .start(org.id, conversation.id, Some(agent.id))
        .expect("turn");

    let (message, item) = store
        .messages()
        .write_with_output(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"agent reply\"}".to_owned(),
            },
        )
        .expect("records message and outbox together");

    assert_eq!(message.turn_id, Some(turn.id));
    assert_eq!(item.turn_id, turn.id);
    assert_eq!(item.state, OutboxState::Pending);
    assert_eq!(
        store
            .messages()
            .list(org.id, conversation.id, Page::with_limit(10))
            .expect("messages")
            .len(),
        1
    );
    assert_eq!(
        store
            .outbox()
            .list_pending(org.id, 10)
            .expect("queue")
            .len(),
        1
    );

    let (_, repeated_value) = store
        .messages()
        .write_with_output(
            org.id,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                text: "agent reply".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: "{\"text\":\"agent reply\"}".to_owned(),
            },
        )
        .expect("repete");
    assert_eq!(
        repeated_value.id, item.id,
        "the queue item is the same (turn + seq)"
    );
    assert_eq!(
        store
            .outbox()
            .list_pending(org.id, 10)
            .expect("queue")
            .len(),
        1
    );
}

#[test]
fn migration_47_to_48_backfills_active_contact_fields_and_is_idempotent() {
    let folder = std::env::temp_dir().join(format!(
        "poph-active-contact-migration-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("creates the folder");
    let path = folder.join("harness.db");
    let conn = Connection::open(&path).expect("opens the old database");
    conn.pragma_update(None, "foreign_keys", "ON")
        .expect("foreign keys pragma");
    let up_to_47: Vec<_> = HARNESS_MIGRATIONS
        .iter()
        .copied()
        .filter(|migration| migration.version <= 47)
        .collect();
    assert_eq!(up_to_47.last().expect("version 47").version, 47);
    migrate(&conn, "harness.db", &path, &up_to_47, 1).expect("migrates to 47");

    let org = "00000000-0000-7000-8000-000000000001";
    let agent = "00000000-0000-7000-8000-000000000002";
    let owned_integration = "00000000-0000-7000-8000-000000000003";
    let company_integration = "00000000-0000-7000-8000-000000000004";
    let conversation_a = "00000000-0000-7000-8000-000000000011";
    let conversation_b = "00000000-0000-7000-8000-000000000012";
    let company_conversation = "00000000-0000-7000-8000-000000000013";
    let duplicate_conversation = "00000000-0000-7000-8000-000000000014";
    let presence_only_conversation = "00000000-0000-7000-8000-000000000015";
    let presence_after_text_conversation = "00000000-0000-7000-8000-000000000016";
    conn.execute_batch(&format!(
        "INSERT INTO orgs (id, name, slug, created_at, updated_at)
            VALUES ('{org}', 'Org', 'org-old', 1, 1);
         INSERT INTO agents (id, org_id, name, slug, provider, model, created_at, updated_at)
            VALUES ('{agent}', '{org}', 'Agent', 'agent-old', 'antigravity2api', 'gemini', 1, 1);
         INSERT INTO integrations
            (id, org_id, agent_id, kind, config_json, owner_actor_id, created_at, updated_at)
            VALUES ('{owned_integration}', '{org}', '{agent}', 'whatsapp', '{{}}', 'user:ana', 1, 1),
                   ('{company_integration}', '{org}', '{agent}', 'whatsapp', '{{}}', NULL, 1, 1);
         INSERT INTO conversations
            (id, org_id, agent_id, integration_id, channel, external_peer, status, created_at,
             updated_at)
            VALUES ('{conversation_a}', '{org}', '{agent}', '{owned_integration}', 'whatsapp',
                    '5511000000000', 'open', 10, 10),
                   ('{conversation_b}', '{org}', '{agent}', '{owned_integration}', 'whatsapp',
                    '5511000000000', 'open', 10, 10),
                   ('{company_conversation}', '{org}', '{agent}', '{company_integration}',
                    'whatsapp', '5511000000001', 'open', 10, 10),
                   ('{presence_only_conversation}', '{org}', '{agent}',
                    '{company_integration}', 'whatsapp', '5511000000002', 'open', 10, 10),
                   ('{presence_after_text_conversation}', '{org}', '{agent}',
                    '{company_integration}', 'whatsapp', '5511000000003', 'open', 10, 10);
         INSERT INTO messages
            (id, org_id, conversation_id, direction, role, text, created_at, origin)
            VALUES ('msg-b-device', '{org}', '{conversation_b}', 'out', 'assistant', 'phone', 90,
                    'device'),
                   ('msg-company-agent', '{org}', '{company_conversation}', 'out', 'assistant',
                    'draft', 130, 'agent');
         INSERT INTO outbox
            (id, org_id, conversation_id, turn_id, seq, kind, state, created_at, sent_at)
            VALUES ('out-a-sent', '{org}', '{conversation_a}', 'turn-a-sent', 0, 'text', 'sent',
                    60, 75),
                   ('out-a-sending', '{org}', '{conversation_a}', 'turn-a-sending', 0, 'text',
                    'sending', 85, NULL),
                   ('out-a-failed', '{org}', '{conversation_a}', 'turn-a-failed', 0, 'text',
                    'failed', 90, NULL),
                   ('out-a-pending', '{org}', '{conversation_a}', 'turn-a-pending', 0, 'text',
                    'pending', 100, NULL),
                   ('out-b-sent', '{org}', '{conversation_b}', 'turn-b-sent', 0, 'text', 'sent',
                    20, 30),
                   ('out-b-pending', '{org}', '{conversation_b}', 'turn-b-pending', 0, 'text',
                    'pending', 120, NULL),
                   ('out-company-failed', '{org}', '{company_conversation}', 'turn-company-failed',
                    0, 'text', 'failed', 140, NULL),
                   ('out-presence-only', '{org}', '{presence_only_conversation}',
                    'turn-presence-only', 0, 'presence', 'sent', 50, 91),
                   ('out-presence-text', '{org}', '{presence_after_text_conversation}',
                    'turn-presence-text', 0, 'text', 'sent', 40, 50),
                   ('out-presence-late', '{org}', '{presence_after_text_conversation}',
                    'turn-presence-late', 0, 'presence', 'sending', 90, 99);"
    ))
    .expect("seeds version 47 with duplicates");

    let report = migrate(&conn, "harness.db", &path, HARNESS_MIGRATIONS, 2).expect("migrates");
    assert_eq!(report.version_before, 47);
    assert_eq!(report.version_after, 49);
    assert_eq!(report.applied.len(), 2);
    assert_eq!(report.applied[0].version, 48);
    assert_eq!(report.applied[0].name, "0048_active_contact");
    assert_eq!(report.applied[1].version, 49);
    assert_eq!(report.applied[1].name, "0049_push_subscription_person");

    let read_fields = |id: &str| -> (Option<String>, Option<i64>, i64) {
        conn.query_row(
            "SELECT personal_owner_id, last_outbound_at, assistant_after_first_message
               FROM conversations WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("reads the conversation fields")
    };
    assert_eq!(
        read_fields(conversation_a),
        (Some("user:ana".to_owned()), Some(85), 0)
    );
    assert_eq!(
        read_fields(conversation_b),
        (Some("user:ana".to_owned()), Some(90), 0)
    );
    assert_eq!(read_fields(company_conversation), (None, None, 0));
    assert_eq!(read_fields(presence_only_conversation), (None, None, 0));
    assert_eq!(
        read_fields(presence_after_text_conversation),
        (None, Some(50), 0)
    );

    let indexes: Vec<(String, i64)> = conn
        .prepare("PRAGMA index_list(conversations)")
        .expect("index list")
        .query_map([], |row| Ok((row.get(1)?, row.get(2)?)))
        .expect("query")
        .collect::<rusqlite::Result<Vec<_>>>()
        .expect("collect");
    for (name, columns) in [
        (
            "ix_conversations_integration_peer_status",
            vec!["org_id", "integration_id", "external_peer", "status"],
        ),
        (
            "ix_conversations_personal_owner",
            vec!["org_id", "personal_owner_id"],
        ),
    ] {
        let unique = indexes
            .iter()
            .find(|(index, _)| index == name)
            .map(|(_, unique)| *unique)
            .expect("new index exists");
        assert_eq!(unique, 0, "{name} must not be unique");
        let indexed: Vec<String> = conn
            .prepare(&format!("PRAGMA index_info({name})"))
            .expect("index info")
            .query_map([], |row| row.get(2))
            .expect("query")
            .collect::<rusqlite::Result<Vec<_>>>()
            .expect("collect");
        assert_eq!(indexed, columns, "{name} columns");
    }

    conn.execute(
        &format!(
            "INSERT INTO conversations
                (id, org_id, agent_id, integration_id, channel, external_peer, status,
                 created_at, updated_at)
             VALUES ('{duplicate_conversation}', '{org}', '{agent}', '{owned_integration}',
                     'whatsapp', '5511000000000', 'open', 11, 11)"
        ),
        [],
    )
    .expect("a duplicate peer conversation still inserts");
    conn.execute(
        &format!(
            "UPDATE conversations
                SET personal_owner_id = 'user:sentinel', last_outbound_at = 999
              WHERE id = '{conversation_a}'"
        ),
        [],
    )
    .expect("marks the conversation");
    drop(conn);

    let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
        .expect("reopens the database");
    let report = store.migrate().expect("migrates again");
    assert!(report.already_up_to_date(), "{report:?}");
    let org_id: OrgId = org.parse().expect("org id");
    let id_a: ConversationId = conversation_a.parse().expect("conversation id");
    let id_b: ConversationId = conversation_b.parse().expect("conversation id");
    let reopened_a = store
        .conversations()
        .get(org_id, id_a)
        .expect("reads the reopened conversation");
    assert_eq!(
        reopened_a.personal_owner_id.as_deref(),
        Some("user:sentinel")
    );
    assert_eq!(reopened_a.last_outbound_at, Some(999));
    assert!(!reopened_a.assistant_after_first_message);
    let reopened_b = store
        .conversations()
        .get(org_id, id_b)
        .expect("reads the other conversation");
    assert_eq!(reopened_b.personal_owner_id.as_deref(), Some("user:ana"));
    assert_eq!(reopened_b.last_outbound_at, Some(90));
    assert!(!reopened_b.assistant_after_first_message);
    drop(store);
    let _ = fs::remove_dir_all(&folder);
}
