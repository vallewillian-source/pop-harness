use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use poph_store::{
    ExecutionStart, ExecutionState, FlowTransition, NewAgent, NewConversation, NewOrg, Org, Store,
    StoredExecution, TransitionEffect, TransitionEvent, TransitionExtras,
};
use poph_types::{
    ActionActor, EventActor, ExecutionStatus, FlowId, RecordEventKind, RecordId, RevisionId,
};
use rusqlite::Connection;

struct Scenario {
    folder: PathBuf,
    store: Store,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("poph-transition-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("creates the test folder");
        let store = Store::open_at(&folder.join("harness.db"), &folder.join("rag.db"))
            .expect("opens the database");
        Self { folder, store }
    }

    fn connection(&self) -> Connection {
        let conn = Connection::open(self.folder.join("harness.db")).expect("opens to check");
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .expect("pragmas");
        conn
    }

    fn org(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
            .expect("creates the org")
    }

    fn agent(&self, org: &Org) -> poph_store::Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: "Measurement agent".to_owned(),
                    slug: "measurement".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn case(
        &self,
        org: &Org,
        agent: &poph_store::Agent,
        peer: &str,
    ) -> (RecordId, poph_types::ConversationId) {
        let conversation = self
            .store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "console".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("opens the conversation");
        let case = self
            .store
            .cases()
            .by_conversation(org.id, conversation.id)
            .expect("query")
            .expect("the conversation has a case")
            .id;
        (case, conversation.id)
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
        agent: &poph_store::Agent,
        case: RecordId,
        (flow, revision): (FlowId, RevisionId),
    ) -> StoredExecution {
        self.store
            .flows()
            .release(org.id, agent.id, flow)
            .expect("releases the flow");
        self.store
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

fn transition_closes(of: &str) -> FlowTransition {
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

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[index]
}

fn relatar(label: &str, mut micros: Vec<u128>) {
    let samples = micros.len();
    let total: u128 = micros.iter().sum();
    micros.sort_unstable();
    let average = total as f64 / samples as f64;
    let by_second = if total == 0 {
        0.0
    } else {
        samples as f64 * 1_000_000.0 / total as f64
    };
    println!(
        "{label}: {samples} samples, p50 {} µs, p95 {} µs, p99 {} µs, mean {average:.0} µs ({by_second:.0}/s)",
        percentile(&micros, 0.50),
        percentile(&micros, 0.95),
        percentile(&micros, 0.99),
    );
}

#[test]
#[ignore = "latency measurement: run by hand with --ignored --nocapture"]
fn transition_and_conversation_latency_with_case() {
    let scenario = Scenario::new("measurement");
    let org = scenario.org("measurement");
    let agent = scenario.agent(&org);
    let flow = scenario.flow(&org, "measurement");

    {
        let (case, _) = scenario.case(&org, &agent, "partial-client");
        let opened = scenario.open(&org, &agent, case, flow);
        let mut version = opened.execution.version;
        let mut samples = Vec::with_capacity(500);
        for index in 0..500u32 {
            let beginning = Instant::now();
            let stored = scenario
                .store
                .executions()
                .apply_transition(
                    org.id,
                    opened.execution.id,
                    version,
                    &transition_partial("collection"),
                    &format!("measurement-partial-{index}"),
                    TransitionExtras::default(),
                )
                .expect("applies the partial");
            samples.push(beginning.elapsed().as_micros());
            version = stored.execution.version;
        }
        relatar(
            "transition in the stage (state + 2 events + 1 effect)",
            samples,
        );
    }

    {
        let (case, _) = scenario.case(&org, &agent, "advance-client");
        let opened = scenario.open(&org, &agent, case, flow);
        let mut version = opened.execution.version;
        let mut samples = Vec::with_capacity(300);
        for index in 0..300u32 {
            let (of, to) = if index % 2 == 0 {
                ("collection", "confirmation")
            } else {
                ("confirmation", "collection")
            };
            let beginning = Instant::now();
            let stored = scenario
                .store
                .executions()
                .apply_transition(
                    org.id,
                    opened.execution.id,
                    version,
                    &transition_advance(of, to),
                    &format!("measurement-advance-{index}"),
                    TransitionExtras::default(),
                )
                .expect("applies the advance");
            samples.push(beginning.elapsed().as_micros());
            version = stored.execution.version;
        }
        relatar(
            "transition advancing a stage (state + 3 events + a new stage)",
            samples,
        );
    }

    {
        let mut samples = Vec::with_capacity(100);
        for index in 0..100u32 {
            let (case, _) = scenario.case(&org, &agent, &format!("end-client-{index}"));
            let opened = scenario.open(&org, &agent, case, flow);
            let beginning = Instant::now();
            let stored = scenario
                .store
                .executions()
                .apply_transition(
                    org.id,
                    opened.execution.id,
                    opened.execution.version,
                    &transition_closes("collection"),
                    &format!("measurement-end-{index}"),
                    TransitionExtras::default(),
                )
                .expect("applies the end");
            samples.push(beginning.elapsed().as_micros());
            assert!(stored.closed_service, "the test end closes the interaction");
        }
        relatar(
            "end transition that closes the interaction (closes conversation and case)",
            samples,
        );
    }

    {
        let mut samples = Vec::with_capacity(200);
        for index in 0..200u32 {
            let beginning = Instant::now();
            scenario
                .store
                .conversations()
                .create(
                    org.id,
                    NewConversation {
                        agent_id: agent.id,
                        integration_id: None,
                        channel: "console".to_owned(),
                        external_peer: Some(format!("creation-client-{index}")),
                        target_department: None,
                    },
                )
                .expect("creates the conversation");
            samples.push(beginning.elapsed().as_micros());
        }
        relatar(
            "Conversations::create with the case in the same write",
            samples,
        );
    }
}
