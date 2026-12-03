use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use poph_store::{
    Agent, ExecutionStart, ExecutionState, FlowTransition, NewAgent, NewConversation, NewOrg, Org,
    Store, StoredExecution, TransitionEffect, TransitionEvent, TransitionExtras,
};
use poph_types::{
    ActionActor, ClosedBy, DomainError, EffectState, EventActor, ExecutionStatus, FlowId,
    RecordEventKind, RecordId, RecordStatus, RevisionId, StepStatus,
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
        let folder = std::env::temp_dir().join(format!(
            "poph-executions-{label}-{}-{n}",
            std::process::id()
        ));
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
        self.store.as_ref().expect("live store")
    }

    fn shared(&self) -> Arc<Store> {
        Arc::clone(self.store.as_ref().expect("live store"))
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

    fn case(&self, org: &Org, agent: &Agent) -> (poph_store::Conversation, RecordId) {
        let conversation = self
            .store()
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
            .expect("opens the conversation");
        let case = self
            .store()
            .cases()
            .by_conversation(org.id, conversation.id)
            .expect("query")
            .expect("the conversation has a case")
            .id;
        (conversation, case)
    }

    fn flow(&self, org: &Org, slug: &str) -> (FlowId, RevisionId) {
        let conn = self.connection();
        let flow: FlowId = uuid::Uuid::now_v7().to_string().parse().expect("flow");
        let revision: RevisionId = uuid::Uuid::now_v7().to_string().parse().expect("revision");
        conn.execute(
            "INSERT INTO flows (id, org_id, slug, nome, descricao, status, draft_source,
                                 current_revision, version)
             VALUES (?1, ?2, ?3, ?4, '', 'active', '', 1, 1)",
            rusqlite::params![
                flow.to_string(),
                org.id.to_string(),
                slug,
                format!("Flow {slug}")
            ],
        )
        .expect("flow");
        conn.execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, fonte, source_sha256,
                                        definition_json, schema_versao, published_at, published_by,
                                        resolutions_json)
             VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
            rusqlite::params![revision.to_string(), org.id.to_string(), flow.to_string()],
        )
        .expect("revision");
        (flow, revision)
    }

    fn open(
        &self,
        org: &Org,
        agent: &Agent,
        case: RecordId,
        flow: FlowId,
        revision: RevisionId,
    ) -> StoredExecution {
        self.store()
            .flows()
            .release(org.id, agent.id, flow)
            .expect("releases the flow");
        self.store()
            .executions()
            .start_execution(
                org.id,
                ExecutionStart {
                    idempotency_key: None,
                    case,
                    flow,
                    revision,
                    actor: EventActor::Agent,
                    actor_ref: Some("test-agent"),
                    jev_decision: None,
                    initial_state: state_initial("collection"),
                    inbound_effects: Vec::new(),
                },
            )
            .expect("opens the execution")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = self.store.take();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn state_initial(step: &str) -> ExecutionState {
    ExecutionState {
        status: ExecutionStatus::Active,
        current_node: step.to_owned(),
        data_json: "{}".to_owned(),
        acting_actors: Vec::new(),
        result: None,
        reason: None,
    }
}

fn transition_partial(step: &str) -> FlowTransition {
    FlowTransition {
        new_state: ExecutionState {
            status: ExecutionStatus::Active,
            current_node: step.to_owned(),
            data_json: format!("{{\"{step}\":{{\"endereco\":\"10 Flower Street\"}}}}"),
            acting_actors: vec![ActionActor::Agent],
            result: None,
            reason: None,
        },
        events: vec![
            TransitionEvent {
                tipo: RecordEventKind::FieldsFilled,
                actor_kind: EventActor::Agent,
                payload_json: format!(
                    "{{\"etapa\":\"{step}\",\"campos\":{{\"endereco\":\"x\"}}}}"
                ),
            },
            TransitionEvent {
                tipo: RecordEventKind::ActionExecuted,
                actor_kind: EventActor::Agent,
                payload_json: format!(
                    "{{\"etapa\":\"{step}\",\"acao\":\"register\",\"parcial\":true}}"
                ),
            },
        ],
        effects: vec![TransitionEffect {
            key: format!("acao:{step}.register/0"),
            tipo: "mensagem_ao_cliente".to_owned(),
            payload_json: "{\"texto\":\"I received your address\"}".to_owned(),
        }],
        closes_service: false,
        repeated: false,
        rule_error: false,
    }
}

fn transition_advance(of: &str, to: &str) -> FlowTransition {
    FlowTransition {
        new_state: ExecutionState {
            status: ExecutionStatus::Active,
            current_node: to.to_owned(),
            data_json: format!("{{\"{of}\":{{\"endereco\":\"10 Flower Street\"}},\"{to}\":{{}}}}"),
            acting_actors: Vec::new(),
            result: None,
            reason: None,
        },
        events: vec![
            TransitionEvent {
                tipo: RecordEventKind::ActionExecuted,
                actor_kind: EventActor::Attendant,
                payload_json: format!("{{\"etapa\":\"{of}\",\"acao\":\"confirm\"}}"),
            },
            TransitionEvent {
                tipo: RecordEventKind::StepCompleted,
                actor_kind: EventActor::System,
                payload_json: format!("{{\"etapa\":\"{of}\",\"acao\":\"confirm\"}}"),
            },
            TransitionEvent {
                tipo: RecordEventKind::StepEntered,
                actor_kind: EventActor::System,
                payload_json: format!("{{\"etapa\":\"{to}\"}}"),
            },
        ],
        effects: Vec::new(),
        closes_service: false,
        repeated: false,
        rule_error: false,
    }
}

fn transition_completes(of: &str) -> FlowTransition {
    FlowTransition {
        new_state: ExecutionState {
            status: ExecutionStatus::Completed,
            current_node: "completed".to_owned(),
            data_json: format!("{{\"{of}\":{{\"endereco\":\"10 Flower Street\"}}}}"),
            acting_actors: Vec::new(),
            result: Some("Visit scheduled".to_owned()),
            reason: None,
        },
        events: vec![
            TransitionEvent {
                tipo: RecordEventKind::StepCompleted,
                actor_kind: EventActor::System,
                payload_json: format!("{{\"etapa\":\"{of}\"}}"),
            },
            TransitionEvent {
                tipo: RecordEventKind::ExecutionCompleted,
                actor_kind: EventActor::System,
                payload_json: "{\"resultado\":\"Visit scheduled\"}".to_owned(),
            },
        ],
        effects: Vec::new(),
        closes_service: true,
        repeated: false,
        rule_error: false,
    }
}

fn without_extras() -> TransitionExtras<'static> {
    TransitionExtras::default()
}

fn status_of_case(scenario: &Scenario, org: &Org, case: RecordId) -> RecordStatus {
    let conn = scenario.connection();
    let text: String = conn
        .query_row(
            "SELECT status FROM cases WHERE org_id = ?1 AND id = ?2",
            rusqlite::params![org.id.to_string(), case.to_string()],
            |row| row.get(0),
        )
        .expect("case status");
    RecordStatus::from_text(&text).expect("known situation")
}

fn total(scenario: &Scenario, table: &str, org: &Org) -> i64 {
    let conn = scenario.connection();
    conn.query_row(
        &format!("SELECT COUNT(*) FROM {table} WHERE org_id = ?1"),
        rusqlite::params![org.id.to_string()],
        |row| row.get(0),
    )
    .expect("counts")
}

#[test]
fn start_writes_execution_first_step_event_and_entry_effects() {
    let scenario = Scenario::new("start");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    scenario
        .store()
        .flows()
        .release(org.id, agent.id, flow)
        .expect("releases");

    let stored = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Jev,
                actor_ref: Some("jev"),
                jev_decision: Some(poph_store::JevDecision {
                    choice: "schedule_visit",
                    confidence: Some(0.93),
                }),
                initial_state: state_initial("collection"),
                inbound_effects: vec![TransitionEffect {
                    key: "etapa:collection/0".to_owned(),
                    tipo: "mensagem_ao_cliente".to_owned(),
                    payload_json: "{\"texto\":\"Let us schedule your visit\"}".to_owned(),
                }],
            },
        )
        .expect("starts");

    assert_eq!(stored.execution.status, ExecutionStatus::Active);
    assert_eq!(stored.execution.current_node, "collection");
    assert_eq!(stored.execution.case_id, case);
    assert_eq!(stored.execution.revision_id, revision);
    assert_eq!(stored.execution.version, 1);
    assert_eq!(stored.execution.finished_at, None);
    assert!(!stored.closed_service);
    assert!(!stored.repeated);

    assert_eq!(stored.events.len(), 1);
    assert_eq!(stored.events[0].tipo, RecordEventKind::FlowStarted);
    assert_eq!(stored.events[0].actor_kind, EventActor::Jev);
    assert_eq!(stored.events[0].actor_ref.as_deref(), Some("jev"));
    assert!(
        stored.events[0].payload_json.contains("schedule_visit"),
        "the event mentions the flow: {}",
        stored.events[0].payload_json
    );
    assert!(
        stored.events[0].payload_json.contains("0.93"),
        "the event mentions the Jev confidence: {}",
        stored.events[0].payload_json
    );

    let stages = scenario
        .store()
        .executions()
        .stages(org.id, stored.execution.id)
        .expect("stages");
    assert_eq!(stages.len(), 1);
    assert_eq!(stages[0].no_id, "collection");
    assert_eq!(stages[0].order, 1);
    assert_eq!(stages[0].status, StepStatus::Pending);
    assert_eq!(stages[0].concluiu_em, None);

    assert_eq!(stored.effects.len(), 1);
    let effects = scenario
        .store()
        .executions()
        .effects(org.id, stored.execution.id)
        .expect("effects");
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "etapa:collection/0");
    assert_eq!(effects[0].state, EffectState::Pending);
    assert_eq!(effects[0].attempts, 0);
}

#[test]
fn transition_writes_state_step_event_and_effect_in_one_write() {
    let scenario = Scenario::new("transition");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let partial = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition_partial("collection"),
            "partial-key",
            without_extras(),
        )
        .expect("applies the partial");
    assert_eq!(partial.execution.current_node, "collection");
    assert_eq!(partial.execution.version, 2);
    assert_eq!(partial.execution.status, ExecutionStatus::Active);
    assert_eq!(partial.events.len(), 2);
    assert!(!partial.repeated);

    let stages = scenario
        .store()
        .executions()
        .stages(org.id, opened.execution.id)
        .expect("stages");
    assert_eq!(stages.len(), 1, "did not enter a new stage");
    assert_eq!(stages[0].status, StepStatus::Partial);
    assert_eq!(stages[0].acting_actors, vec![ActionActor::Agent]);
    assert!(
        stages[0].data_json.contains("10 Flower Street"),
        "stage fields"
    );

    let effects = scenario
        .store()
        .executions()
        .effects(org.id, opened.execution.id)
        .expect("effects");
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "acao:collection.register/0");
    assert_eq!(effects[0].tipo, "mensagem_ao_cliente");
    assert_eq!(effects[0].state, EffectState::Pending);

    let advanced = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            partial.execution.version,
            &transition_advance("collection", "confirmation"),
            "advance-key",
            without_extras(),
        )
        .expect("applies the advance");
    assert_eq!(advanced.execution.current_node, "confirmation");
    assert_eq!(advanced.execution.version, 3);

    let stages = scenario
        .store()
        .executions()
        .stages(org.id, opened.execution.id)
        .expect("stages");
    assert_eq!(stages.len(), 2, "the new stage opens an entry");
    assert_eq!(stages[0].no_id, "collection");
    assert_eq!(stages[0].status, StepStatus::Completed);
    assert!(
        stages[0].concluiu_em.is_some(),
        "completed stage has a stamp"
    );
    assert_eq!(stages[1].no_id, "confirmation");
    assert_eq!(stages[1].order, 2);
    assert_eq!(stages[1].status, StepStatus::Pending);

    let events = scenario
        .store()
        .cases()
        .events(org.id, case, None, 100)
        .expect("events");
    let seqs: Vec<i64> = events.iter().map(|event| event.seq).collect();
    let expected_value: Vec<i64> = (1..=seqs.len() as i64).collect();
    assert_eq!(
        seqs, expected_value,
        "sequence continuous from 1 to the end"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.tipo == RecordEventKind::StepCompleted)
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.tipo == RecordEventKind::StepEntered)
            .count(),
        1
    );
}

#[test]
fn failure_midway_leaves_no_event_without_state() {
    let scenario = Scenario::new("atomic");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let events_before = total(&scenario, "case_events", &org);
    let steps_before = total(&scenario, "flow_execution_steps", &org);
    let effects_before = total(&scenario, "flow_effects", &org);

    let mut broken = transition_advance("collection", "confirmation");
    broken.effects.push(TransitionEffect {
        key: "action:collection.confirm/0".to_owned(),
        tipo: "kind_refused_by_the_column".to_owned(),
        payload_json: "{}".to_owned(),
    });
    let error = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &broken,
            "broken-key",
            without_extras(),
        )
        .expect_err("the transition fails on the effect");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::Validation { field, .. })
                if field == "flow_effects"
        ),
        "error from the effect kind CHECK: {error:?}"
    );

    let later = scenario
        .store()
        .executions()
        .get(org.id, opened.execution.id)
        .expect("reads the execution");
    assert_eq!(later.version, opened.execution.version);
    assert_eq!(later.current_node, "collection");
    assert_eq!(later.status, ExecutionStatus::Active);
    assert_eq!(total(&scenario, "case_events", &org), events_before);
    assert_eq!(total(&scenario, "flow_execution_steps", &org), steps_before);
    assert_eq!(total(&scenario, "flow_effects", &org), effects_before);

    let certa = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition_advance("collection", "confirmation"),
            "broken-key",
            without_extras(),
        )
        .expect("the key was not marked by the failed transition");
    assert_eq!(certa.execution.current_node, "confirmation");
    assert!(!certa.repeated);
}

#[test]
fn old_version_gets_412_and_changes_nothing() {
    let scenario = Scenario::new("version");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let first = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            1,
            &transition_partial("collection"),
            "key-1",
            without_extras(),
        )
        .expect("the first one wins");
    assert_eq!(first.execution.version, 2);

    let error = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            1,
            &transition_partial("collection"),
            "key-2",
            without_extras(),
        )
        .expect_err("an old version is refused");
    match error {
        poph_store::StoreError::Domain(DomainError::VersionConflict {
            expected, current, ..
        }) => {
            assert_eq!(expected, 1);
            assert_eq!(current, 2);
        }
        another => panic!("expected version conflict, got {another:?}"),
    }
    assert_eq!(
        DomainError::VersionConflict {
            entity: "flow execution",
            id: opened.execution.id.to_string(),
            expected: 1,
            current: 2,
        }
        .http_status(),
        412
    );

    let later = scenario
        .store()
        .executions()
        .get(org.id, opened.execution.id)
        .expect("reads");
    assert_eq!(later.version, 2);
    let events = scenario
        .store()
        .cases()
        .events(org.id, case, None, 100)
        .expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.tipo == RecordEventKind::ActionExecuted)
            .count(),
        1,
        "the refusal does not record an event"
    );
}

#[test]
fn repeating_key_returns_outcome_without_duplicating_event_nor_effect() {
    let scenario = Scenario::new("repeated");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let first = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition_partial("collection"),
            "repeated-key",
            without_extras(),
        )
        .expect("the first one applies");
    assert!(!first.repeated);
    let events_before = total(&scenario, "case_events", &org);
    let effects_before = total(&scenario, "flow_effects", &org);

    let repeated_item = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition_partial("collection"),
            "repeated-key",
            without_extras(),
        )
        .expect("repeating is not an error");
    assert!(repeated_item.repeated, "marked as repeated");
    assert_eq!(repeated_item.execution.version, first.execution.version);
    assert!(repeated_item.events.is_empty());
    assert!(repeated_item.effects.is_empty());
    assert_eq!(total(&scenario, "case_events", &org), events_before);
    assert_eq!(total(&scenario, "flow_effects", &org), effects_before);

    let from_engine = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            first.execution.version,
            &FlowTransition {
                new_state: state_initial("collection"),
                events: Vec::new(),
                effects: Vec::new(),
                closes_service: false,
                repeated: true,
                rule_error: false,
            },
            "other-key",
            without_extras(),
        )
        .expect("engine repeat");
    assert!(from_engine.repeated);
    assert_eq!(total(&scenario, "case_events", &org), events_before);
}

#[test]
fn start_refused_with_closed_case() {
    let scenario = Scenario::new("closed-case");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    scenario
        .store()
        .flows()
        .release(org.id, agent.id, flow)
        .expect("releases");

    scenario
        .store()
        .conversations()
        .close_audited(
            org.id,
            conversation.id,
            conversation.version,
            "token".to_owned(),
        )
        .expect("closes");
    assert_eq!(status_of_case(&scenario, &org, case), RecordStatus::Closed);

    let error = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: None,
                jev_decision: None,
                initial_state: state_initial("collection"),
                inbound_effects: Vec::new(),
            },
        )
        .expect_err("a closed case refuses a new execution");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::RecordClosed { .. })
        ),
        "veio {error:?}"
    );
}

#[test]
fn start_refused_with_unreleased_flow() {
    let scenario = Scenario::new("not-released");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");

    let error = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: None,
                jev_decision: None,
                initial_state: state_initial("collection"),
                inbound_effects: Vec::new(),
            },
        )
        .expect_err("without permission it does not open");
    match error {
        poph_store::StoreError::Domain(DomainError::FlowNotAllowed { flow_id, agent_id }) => {
            assert_eq!(flow_id, flow.to_string());
            assert_eq!(agent_id, agent.id.to_string());
        }
        another => panic!("expected flow not released, got {another:?}"),
    }
}

#[test]
fn start_refused_with_inactive_flow() {
    let scenario = Scenario::new("inactive");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    scenario
        .store()
        .flows()
        .release(org.id, agent.id, flow)
        .expect("releases");
    let conn = scenario.connection();
    conn.execute(
        "UPDATE flows SET status = 'inactive' WHERE org_id = ?1 AND id = ?2",
        rusqlite::params![org.id.to_string(), flow.to_string()],
    )
    .expect("deactivates the flow");

    let error = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: None,
                jev_decision: None,
                initial_state: state_initial("collection"),
                inbound_effects: Vec::new(),
            },
        )
        .expect_err("an inactive flow does not open");
    match error {
        poph_store::StoreError::Domain(DomainError::Conflict { entity, reason, .. }) => {
            assert_eq!(entity, "flow");
            assert!(reason.contains("inactive"), "reason: {reason}");
        }
        another => panic!("expected inactive flow conflict, got {another:?}"),
    }
}

#[test]
fn start_refused_with_second_active_execution() {
    let scenario = Scenario::new("second");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let error = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: None,
                jev_decision: None,
                initial_state: state_initial("collection"),
                inbound_effects: Vec::new(),
            },
        )
        .expect_err("one active execution per case (PRD L6)");
    match error {
        poph_store::StoreError::Domain(DomainError::ExecutionAlreadyActive {
            case_id,
            execution_id,
        }) => {
            assert_eq!(case_id, case.to_string());
            assert_eq!(execution_id, opened.execution.id.to_string());
        }
        another => panic!("expected execution already active, got {another:?}"),
    }
    assert_eq!(
        scenario
            .store()
            .executions()
            .from_case(org.id, case, 10)
            .expect("history")
            .len(),
        1
    );
}

#[test]
fn end_with_close_service_closes_conversation_and_case_in_same_write() {
    let scenario = Scenario::new("closes");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let stored = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition_completes("collection"),
            "end-key",
            TransitionExtras {
                actor_ref: Some("attendant-1"),
                ..TransitionExtras::default()
            },
        )
        .expect("applies the end");

    assert_eq!(stored.execution.status, ExecutionStatus::Completed);
    assert_eq!(stored.execution.current_node, "completed");
    assert_eq!(stored.execution.result.as_deref(), Some("Visit scheduled"));
    assert!(stored.execution.finished_at.is_some());
    assert!(stored.closed_service);

    let case_stored = scenario
        .store()
        .cases()
        .get(org.id, case)
        .expect("reads the case");
    assert_eq!(case_stored.status, RecordStatus::Closed);
    assert_eq!(case_stored.closed_by, Some(ClosedBy::Flow));
    assert_eq!(
        case_stored.closed_reason.as_deref(),
        Some("Visit scheduled")
    );

    let closed = scenario
        .store()
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(
        closed.status,
        poph_store::ConversationStatus::Closed,
        "the conversation closes together"
    );

    let events = scenario
        .store()
        .cases()
        .events(org.id, case, None, 100)
        .expect("events");
    let kinds: Vec<RecordEventKind> = events.iter().map(|event| event.tipo).collect();
    assert!(kinds.contains(&RecordEventKind::ExecutionCompleted));
    assert_eq!(
        kinds.last().copied(),
        Some(RecordEventKind::RecordClosed),
        "the closing is the last event"
    );
    let closing = events.last().expect("last event");
    assert_eq!(closing.tipo, RecordEventKind::RecordClosed);
    assert!(closing.payload_json.contains("Visit scheduled"));
}

#[test]
fn empty_idempotency_key_is_refused() {
    let scenario = Scenario::new("empty-key");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    for empty in ["", "   "] {
        let error = scenario
            .store()
            .executions()
            .apply_transition(
                org.id,
                opened.execution.id,
                opened.execution.version,
                &transition_partial("collection"),
                empty,
                without_extras(),
            )
            .expect_err("an empty key is refused");
        assert!(
            matches!(
                error,
                poph_store::StoreError::Domain(DomainError::Validation {
                    field: "idempotency_key",
                    ..
                })
            ),
            "veio {error:?}"
        );
    }
    assert_eq!(
        scenario
            .store()
            .executions()
            .get(org.id, opened.execution.id)
            .expect("reads")
            .version,
        1
    );
}

#[test]
fn incoherent_transition_that_closes_without_completing_is_refused() {
    let scenario = Scenario::new("incoerente");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let incoerente = FlowTransition {
        closes_service: true,
        ..transition_partial("collection")
    };
    let error = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &incoerente,
            "incoherent-key",
            without_extras(),
        )
        .expect_err("closing without completing is refused");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::Validation {
                field: "closes_case",
                ..
            })
        ),
        "veio {error:?}"
    );
    assert_eq!(status_of_case(&scenario, &org, case), RecordStatus::Open);
    assert_eq!(
        scenario
            .store()
            .executions()
            .get(org.id, opened.execution.id)
            .expect("reads")
            .version,
        1
    );
}

#[test]
fn closed_execution_accepts_no_transition() {
    let scenario = Scenario::new("closed");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let conclui = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &FlowTransition {
                closes_service: false,
                ..transition_completes("collection")
            },
            "completes-key",
            without_extras(),
        )
        .expect("completes without closing");
    assert_eq!(conclui.execution.status, ExecutionStatus::Completed);
    assert!(!conclui.closed_service);
    assert_eq!(status_of_case(&scenario, &org, case), RecordStatus::Open);

    let error = scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            conclui.execution.version,
            &transition_partial("collection"),
            "after-key",
            without_extras(),
        )
        .expect_err("a completed execution does not accept a transition");
    match error {
        poph_store::StoreError::Domain(DomainError::Conflict { entity, reason, .. }) => {
            assert_eq!(entity, "flow execution");
            assert!(reason.contains("concluida"), "reason: {reason}");
        }
        another => panic!("expected conflict, got {another:?}"),
    }

    let (other_flow, other_revision) = scenario.flow(&org, "confirm_delivery");
    scenario
        .store()
        .flows()
        .release(org.id, agent.id, other_flow)
        .expect("releases the second one");
    let second = scenario
        .store()
        .executions()
        .start_execution(
            org.id,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow: other_flow,
                revision: other_revision,
                actor: EventActor::Agent,
                actor_ref: None,
                jev_decision: None,
                initial_state: state_initial("delivery"),
                inbound_effects: Vec::new(),
            },
        )
        .expect("new flow in the same case");
    let history = scenario
        .store()
        .executions()
        .from_case(org.id, case, 10)
        .expect("history");
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].id, opened.execution.id);
    assert_eq!(history[1].id, second.execution.id);
}

#[test]
fn two_threads_agent_and_attendant_only_one_wins() {
    let scenario = Scenario::new("threads");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let store: Arc<Store> = scenario.shared();
    let barreira = Arc::new(Barrier::new(2));
    let expected = opened.execution.version;
    let id = opened.execution.id;

    let mut results = Vec::new();
    for (label, actor) in [
        ("agent", EventActor::Agent),
        ("attendant", EventActor::Attendant),
    ] {
        let store = Arc::clone(&store);
        let barreira = Arc::clone(&barreira);
        let mut transition = transition_partial("collection");
        transition.events[0].actor_kind = actor;
        transition.new_state.acting_actors = vec![match actor {
            EventActor::Agent => ActionActor::Agent,
            _ => ActionActor::Attendant,
        }];
        let key = format!("key-{label}");
        results.push(std::thread::spawn(move || {
            barreira.wait();
            store.executions().apply_transition(
                org.id,
                id,
                expected,
                &transition,
                &key,
                TransitionExtras::default(),
            )
        }));
    }
    let outputs: Vec<_> = results
        .into_iter()
        .map(|thread| thread.join().expect("the thread does not panic"))
        .collect();

    let vencedoras = outputs.iter().filter(|output| output.is_ok()).count();
    let perdedoras = outputs
        .iter()
        .filter(|output| {
            matches!(
                output,
                Err(poph_store::StoreError::Domain(
                    DomainError::VersionConflict { .. }
                ))
            )
        })
        .count();
    assert_eq!(vencedoras, 1, "only one transition wins: {outputs:?}");
    assert_eq!(perdedoras, 1, "the other one receives 412: {outputs:?}");

    let final_ = store.executions().get(org.id, id).expect("reads");
    assert_eq!(final_.version, opened.execution.version + 1);
    let events = store
        .cases()
        .events(org.id, case, None, 100)
        .expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.tipo == RecordEventKind::ActionExecuted)
            .count(),
        1
    );
    assert_eq!(
        total(&scenario, "flow_effects", &org),
        1,
        "the winning transition effect entered only once"
    );
}

#[test]
fn execution_from_other_org_is_neither_seen_nor_written() {
    let scenario = Scenario::new("isolation");
    let org_a = scenario.org("a");
    let org_b = scenario.org("b");
    let agent_a = scenario.agent(&org_a, "a");
    let (_conversation, case) = scenario.case(&org_a, &agent_a);
    let (flow, revision) = scenario.flow(&org_a, "schedule_visit");
    let opened = scenario.open(&org_a, &agent_a, case, flow, revision);

    let error = scenario
        .store()
        .executions()
        .get(org_b.id, opened.execution.id)
        .expect_err("another org does not see it");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::NotFound { .. })
        ),
        "veio {error:?}"
    );
    assert!(
        scenario
            .store()
            .executions()
            .from_case(org_b.id, case, 10)
            .expect("empty list")
            .is_empty()
    );
    assert!(
        scenario
            .store()
            .executions()
            .active_of_case(org_b.id, case)
            .expect("nothing")
            .is_none()
    );
    let error = scenario
        .store()
        .executions()
        .apply_transition(
            org_b.id,
            opened.execution.id,
            opened.execution.version,
            &transition_partial("collection"),
            "key-b",
            without_extras(),
        )
        .expect_err("another org does not write");
    assert!(
        matches!(
            error,
            poph_store::StoreError::Domain(DomainError::NotFound { .. })
        ),
        "veio {error:?}"
    );

    let later = scenario
        .store()
        .executions()
        .get(org_a.id, opened.execution.id)
        .expect("reads");
    assert_eq!(later.version, 1);
    assert_eq!(later.current_node, "collection");
    assert_eq!(total(&scenario, "flow_effects", &org_a), 0);
    assert_eq!(total(&scenario, "flow_effects", &org_b), 0);
}

#[test]
fn http_effect_types_of_the_next_cut_are_stored_and_listed() {
    let scenario = Scenario::new("http-effects");
    let org = scenario.org("a");
    let agent = scenario.agent(&org, "a");
    let (_conversation, case) = scenario.case(&org, &agent);
    let (flow, revision) = scenario.flow(&org, "schedule_visit");
    let opened = scenario.open(&org, &agent, case, flow, revision);

    let mut transition = transition_advance("collection", "confirmation");
    transition.effects = vec![
        TransitionEffect {
            key: "action:collection.schedule/0".to_owned(),
            tipo: "sincronizar_agenda".to_owned(),
            payload_json: "{\"operation\":\"create\"}".to_owned(),
        },
        TransitionEffect {
            key: "action:collection.return/0".to_owned(),
            tipo: "agendar_transicao".to_owned(),
            payload_json: "{}".to_owned(),
        },
    ];
    scenario
        .store()
        .executions()
        .apply_transition(
            org.id,
            opened.execution.id,
            opened.execution.version,
            &transition,
            "http-effects-key",
            without_extras(),
        )
        .expect("version 20 accepts the two new kinds");

    let effects = scenario
        .store()
        .executions()
        .effects(org.id, opened.execution.id)
        .expect("effects");
    let mut listed: Vec<(String, String)> = effects
        .iter()
        .map(|effect| (effect.key.clone(), effect.tipo.clone()))
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        vec![
            (
                "action:collection.return/0".to_owned(),
                "agendar_transicao".to_owned()
            ),
            (
                "action:collection.schedule/0".to_owned(),
                "sincronizar_agenda".to_owned()
            ),
        ]
    );
}
