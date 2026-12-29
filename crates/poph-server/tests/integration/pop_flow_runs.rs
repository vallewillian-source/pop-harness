use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_flows::{Limits, compile, sha256_of_source};
use poph_server::ServerState;
use poph_store::{
    ExecutionStart, ExecutionState, FlowChange, FlowTransition, JevDecision, NewAgent,
    NewConversation, NewFlow, NewRecord, NewRecordEvent, RevisionPublication, Status, Store,
    TransitionEffect, TransitionEvent, TransitionExtras,
};
use poph_types::{
    EffectId, EventActor, ExecutionId, ExecutionStatus, FlowId, HarnessConfig, MessageId, OrgId,
    RecordEventKind, RecordId, RevisionId,
};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const SCRIPT_V1: &str = r#"flow(
    id = "runs_flow",
    name = "Runs flow",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to follow the runs flow.",
        not_when = "The customer wants another flow.",
        examples = ["follow the runs flow"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    fields = [field("name", "Name", required = True)],
    actions = [
        action("confirm", "Confirm", requires = ["name"], goes_to = "check"),
    ],
)

decision(
    id = "check",
    condition = equal("collect.name", "Ana"),
    then = end("done", result = "Accepted"),
    otherwise = end("refused", result = "Refused"),
)
"#;

const SCRIPT_V2: &str = r#"flow(
    id = "runs_flow",
    name = "Runs flow",
    start = "gather",
    trigger = trigger(
        when = "The customer wants to follow the runs flow.",
        not_when = "The customer wants another flow.",
        examples = ["follow the runs flow"],
    ),
)

step(
    id = "gather",
    name = "Gather the name",
    fields = [field("name", "Name", required = True)],
    actions = [
        action("approve", "Approve", requires = ["name"], goes_to = "review"),
    ],
)

decision(
    id = "review",
    condition = equal("gather.name", "Ana"),
    then = end("accepted", result = "Accepted"),
    otherwise = end("rejected", result = "Refused"),
)
"#;

const SCRIPT_OTHER: &str = r#"flow(
    id = "other_flow",
    name = "Other flow",
    start = "ask",
    trigger = trigger(
        when = "The customer wants the other flow.",
        not_when = "The customer wants the runs flow.",
        examples = ["other flow"],
    ),
)

step(
    id = "ask",
    name = "Ask",
    actions = [action("finish", "Finish", goes_to = end("closed", result = "Done"))],
)
"#;

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn definition(source: &str) -> (String, u32) {
    let compiled = compile(source, &Limits::default());
    assert!(
        !compiled.has_error(),
        "the fixture script must compile: {:?}",
        compiled.errors().collect::<Vec<_>>()
    );
    let ir = compiled.ir.expect("compiled IR");
    let version = ir.schema_version;
    (serde_json::to_string(&ir).expect("IR JSON"), version)
}

struct Seeded {
    org: OrgId,
    token: String,
    agent: poph_types::AgentId,
    other_org: OrgId,
    other_token: String,
    flow: FlowId,
    other_flow: FlowId,
    revision_v1: RevisionId,
    revision_v2: RevisionId,
    other_revision: RevisionId,
    case_b: RecordId,
    case_c: RecordId,
    run_a: ExecutionId,
    run_b: ExecutionId,
    run_c: ExecutionId,
    run_other: ExecutionId,
}

struct Scenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    seeded: Seeded,
    _directory: PathBuf,
    _shutdown: oneshot::Sender<()>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-pf14-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.server.port = 7484;
        config.validate().expect("valid configuration");

        let clock = Arc::new(AtomicI64::new(1_000));
        let ticking = Arc::clone(&clock);
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || ticking.load(Ordering::SeqCst))),
        );
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");

        let org = store
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Runs {label}"),
                slug: format!("runs-{label}"),
                config_json: "{}".to_owned(),
            })
            .expect("org");
        let other_org = store
            .orgs()
            .create(poph_store::NewOrg {
                name: format!("Other runs {label}"),
                slug: format!("runs-other-{label}"),
                config_json: "{}".to_owned(),
            })
            .expect("other org");
        let token = org_token(&store, org.id, "runs");
        let other_token = org_token(&store, other_org.id, "runs-other");
        let agent = store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: "Runs agent".to_owned(),
                    slug: "runs-agent".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent");

        let (flow, revision_v1, revision_v2) =
            published_flow(&store, org.id, "runs_flow", SCRIPT_V1, SCRIPT_V2);
        store
            .flows()
            .release(org.id, agent.id, flow)
            .expect("flow grant");
        let (other_flow, other_revision) =
            single_revision_flow(&store, org.id, "other_flow", SCRIPT_OTHER);
        store
            .flows()
            .release(org.id, agent.id, other_flow)
            .expect("other flow grant");

        let case_a = new_case(&store, org.id, agent.id, "peer-a");
        let case_b = new_case(&store, org.id, agent.id, "peer-b");
        let case_c = new_case(&store, org.id, agent.id, "peer-c");
        let case_other = new_case(&store, org.id, agent.id, "peer-other");

        clock.store(1_000, Ordering::SeqCst);
        let run_a = start_run(
            &store,
            org.id,
            case_a,
            flow,
            revision_v1,
            "collect",
            "CUSTOMER-JEV-CHOICE",
            Vec::new(),
        );
        clock.store(2_000, Ordering::SeqCst);
        let run_b = start_run(
            &store,
            org.id,
            case_b,
            flow,
            revision_v2,
            "gather",
            "CUSTOMER-JEV-CHOICE",
            vec![TransitionEffect {
                key: "step:gather/0".to_owned(),
                kind: "message_to_customer".to_owned(),
                payload_json: json!({
                    "text": "CUSTOMER-EFFECT-TEXT",
                    "to": "5521999990000",
                })
                .to_string(),
            }],
        );
        clock.store(2_001, Ordering::SeqCst);
        finish_completed(&store, org.id, run_b, case_b);
        clock.store(3_000, Ordering::SeqCst);
        let run_c = start_run(
            &store,
            org.id,
            case_c,
            flow,
            revision_v1,
            "collect",
            "CUSTOMER-JEV-CHOICE",
            Vec::new(),
        );
        clock.store(3_001, Ordering::SeqCst);
        finish_failed(&store, org.id, run_c, case_c);
        clock.store(1_500, Ordering::SeqCst);
        let run_other = start_run(
            &store,
            org.id,
            case_other,
            other_flow,
            other_revision,
            "ask",
            "CUSTOMER-JEV-CHOICE",
            Vec::new(),
        );

        store
            .cases()
            .register_event(
                org.id,
                case_b,
                NewRecordEvent {
                    execution_id: Some(run_b),
                    kind: RecordEventKind::ActionExecuted,
                    actor_kind: EventActor::Agent,
                    actor_ref: Some("legacy-agent"),
                    payload_json: json!({
                        "step": "CUSTOMER-FIELD-VALUE",
                        "action": "CUSTOMER-FIELD-VALUE",
                        "destination": "CUSTOMER-FIELD-VALUE",
                    })
                    .to_string(),
                    idempotency_key: Some("legacy-event"),
                },
            )
            .expect("legacy event");
        store
            .cases()
            .register_event(
                org.id,
                case_b,
                NewRecordEvent {
                    execution_id: Some(run_b),
                    kind: RecordEventKind::StepEntered,
                    actor_kind: EventActor::System,
                    actor_ref: Some("legacy-agent"),
                    payload_json: json!({ "step": "CUSTOMER-FIELD-VALUE" }).to_string(),
                    idempotency_key: Some("legacy-step-event"),
                },
            )
            .expect("legacy step event");

        let app = poph_server::api::router(state.clone());
        let (base, shutdown) = serve(app).await;
        wait_until_ready(&base).await;

        Self {
            base,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            store,
            seeded: Seeded {
                org: org.id,
                token,
                agent: agent.id,
                other_org: other_org.id,
                other_token,
                flow,
                other_flow,
                revision_v1,
                revision_v2,
                other_revision,
                case_b,
                case_c,
                run_a,
                run_b,
                run_c,
                run_other,
            },
            _directory: directory,
            _shutdown: shutdown,
        }
    }

    fn path(&self, tail: &str) -> String {
        format!("/admin/v1/orgs/{}{tail}", self.seeded.org)
    }

    async fn get(&self, path: &str, token: Option<&str>) -> (StatusCode, String, Value) {
        self.ask(Method::GET, path, token, None).await
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, String, Value) {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if let Some(value) = token {
            request = request.bearer_auth(value);
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let reply = request.send().await.expect("HTTP request");
        let status = reply.status();
        let text = reply.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text.clone()))
        };
        (status, text, json)
    }
}

fn org_token(store: &Store, org: OrgId, label: &str) -> String {
    let secret = format!("runs-secret-{label}");
    let admin = store
        .tokens()
        .create(Some(org), label, &hash_argon2(&secret))
        .expect("org token");
    format!("poph_{}_{secret}", admin.id)
}

fn published_flow(
    store: &Store,
    org: OrgId,
    slug: &str,
    first: &str,
    second: &str,
) -> (FlowId, RevisionId, RevisionId) {
    let mut flow = store
        .flows()
        .create(
            org,
            NewFlow {
                slug: slug.to_owned(),
                name: "Runs flow".to_owned(),
                description: String::new(),
                draft_source: first.to_owned(),
            },
        )
        .expect("flow");
    flow = store
        .flows()
        .update(
            org,
            flow.id,
            flow.version,
            FlowChange {
                status: Some(Status::Active),
                ..FlowChange::default()
            },
        )
        .expect("active flow");
    let revision_v1 = publish(store, org, &flow, first);
    flow = store.flows().get(org, flow.id).expect("flow after publish");
    let revision_v2 = publish(store, org, &flow, second);
    (flow.id, revision_v1, revision_v2)
}

fn single_revision_flow(
    store: &Store,
    org: OrgId,
    slug: &str,
    source: &str,
) -> (FlowId, RevisionId) {
    let mut flow = store
        .flows()
        .create(
            org,
            NewFlow {
                slug: slug.to_owned(),
                name: "Other flow".to_owned(),
                description: String::new(),
                draft_source: source.to_owned(),
            },
        )
        .expect("other flow");
    flow = store
        .flows()
        .update(
            org,
            flow.id,
            flow.version,
            FlowChange {
                status: Some(Status::Active),
                ..FlowChange::default()
            },
        )
        .expect("active other flow");
    let revision = publish(store, org, &flow, source);
    (flow.id, revision)
}

fn publish(store: &Store, org: OrgId, flow: &poph_store::Flow, source: &str) -> RevisionId {
    let (definition_json, schema_version) = definition(source);
    store
        .revisions()
        .publish_revision(
            org,
            flow.id,
            RevisionPublication {
                expected: flow.version,
                source: source.to_owned(),
                definition_json,
                schema_version: Some(schema_version),
                resolutions_json: "{}".to_owned(),
                actor_kind: "admin_token".to_owned(),
                actor_id: Some("admin".to_owned()),
            },
        )
        .expect("published revision")
        .id
}

fn new_case(store: &Store, org: OrgId, agent: poph_types::AgentId, peer: &str) -> RecordId {
    store
        .cases()
        .create(
            org,
            NewRecord {
                conversation_id: None,
                agent_id: agent,
                channel: "console".to_owned(),
                external_peer: Some(peer.to_owned()),
            },
        )
        .expect("case")
        .id
}

#[allow(clippy::too_many_arguments)]
fn start_run(
    store: &Store,
    org: OrgId,
    case: RecordId,
    flow: FlowId,
    revision: RevisionId,
    initial_node: &str,
    jev_choice: &str,
    inbound_effects: Vec<TransitionEffect>,
) -> ExecutionId {
    store
        .executions()
        .start_execution(
            org,
            ExecutionStart {
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: Some("runs-agent"),
                jev_decision: Some(JevDecision {
                    choice: jev_choice,
                    confidence: Some(0.75),
                }),
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: initial_node.to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects,
                idempotency_key: None,
            },
        )
        .expect("started run")
        .execution
        .id
}

fn finish_completed(store: &Store, org: OrgId, run: ExecutionId, case: RecordId) {
    let execution = store.executions().get(org, run).expect("run");
    assert_eq!(execution.case_id, case);
    store
        .executions()
        .apply_transition(
            org,
            run,
            execution.version,
            &FlowTransition {
                new_state: ExecutionState {
                    status: ExecutionStatus::Completed,
                    current_node: "accepted".to_owned(),
                    data_json: json!({ "gather": { "name": "CUSTOMER-FIELD-VALUE" } }).to_string(),
                    acting_actors: Vec::new(),
                    result: Some("CUSTOMER-RESULT".to_owned()),
                    reason: None,
                },
                events: vec![
                    TransitionEvent {
                        kind: RecordEventKind::StepEntered,
                        actor_kind: EventActor::System,
                        payload_json: json!({ "step": "gather" }).to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::FieldsFilled,
                        actor_kind: EventActor::Agent,
                        payload_json: json!({
                            "step": "gather",
                            "fields": { "name": "CUSTOMER-FIELD-VALUE" },
                        })
                        .to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::ActionExecuted,
                        actor_kind: EventActor::Agent,
                        payload_json: json!({
                            "step": "gather",
                            "action": "approve",
                            "destination": { "kind": "decision", "id": "review" },
                            "partial": false,
                            "waiting": [],
                        })
                        .to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::StepCompleted,
                        actor_kind: EventActor::System,
                        payload_json: json!({ "step": "gather", "action": "approve" }).to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::DecisionResolved,
                        actor_kind: EventActor::System,
                        payload_json: json!({
                            "decision": "review",
                            "result": true,
                            "destination": {
                                "kind": "end",
                                "id": "accepted",
                                "result": "CUSTOMER-RESULT",
                                "ends_service": false,
                            },
                        })
                        .to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::EffectFailed,
                        actor_kind: EventActor::System,
                        payload_json: json!({
                            "effect": "019c2f4e-0000-7000-8000-000000000001",
                            "key": "action:gather.approve/0",
                            "kind": "message_to_customer",
                            "attempt": 1,
                            "detail": "CUSTOMER-EFFECT-REASON",
                        })
                        .to_string(),
                    },
                    TransitionEvent {
                        kind: RecordEventKind::ExecutionCompleted,
                        actor_kind: EventActor::System,
                        payload_json: json!({
                            "end": "accepted",
                            "result": "CUSTOMER-RESULT",
                            "closes_service": false,
                        })
                        .to_string(),
                    },
                ],
                effects: vec![TransitionEffect {
                    key: "action:gather.approve/0".to_owned(),
                    kind: "message_to_customer".to_owned(),
                    payload_json: json!({
                        "text": "CUSTOMER-EFFECT-TEXT",
                        "to": "5521999990000",
                    })
                    .to_string(),
                }],
                closes_service: false,
                repeated: false,
                rule_error: false,
            },
            "run-completed",
            TransitionExtras {
                actor_ref: Some("runs-agent"),
                closed_by: None,
                close_reason: None,
            },
        )
        .expect("completed run");
}

fn finish_failed(store: &Store, org: OrgId, run: ExecutionId, case: RecordId) {
    let execution = store.executions().get(org, run).expect("run");
    assert_eq!(execution.case_id, case);
    store
        .executions()
        .apply_transition(
            org,
            run,
            execution.version,
            &FlowTransition {
                new_state: ExecutionState {
                    status: ExecutionStatus::Failed,
                    current_node: "check".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: Some("CUSTOMER-FAILURE-REASON".to_owned()),
                },
                events: vec![TransitionEvent {
                    kind: RecordEventKind::ExecutionFailed,
                    actor_kind: EventActor::System,
                    payload_json: json!({
                        "no": "check",
                        "reason": "CUSTOMER-FAILURE-REASON",
                    })
                    .to_string(),
                }],
                effects: Vec::new(),
                closes_service: false,
                repeated: false,
                rule_error: false,
            },
            "run-failed",
            TransitionExtras {
                actor_ref: Some("runs-agent"),
                closed_by: None,
                close_reason: None,
            },
        )
        .expect("failed run");
}

async fn serve(app: axum::Router) -> (String, oneshot::Sender<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    let (shutdown, signal) = oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = signal.await;
            })
            .await;
    });
    (format!("http://{address}"), shutdown)
}

async fn wait_until_ready(base: &str) {
    for _ in 0..200 {
        let address = base.trim_start_matches("http://");
        if tokio::net::TcpStream::connect(address).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the isolated server did not start");
}

fn ids(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recent_runs_page_stably_with_status_and_revision_filters() {
    let scenario = Scenario::new("listing").await;
    let tail = format!("/flows/{}/runs", scenario.seeded.flow);
    let (status, body_text, body) = scenario
        .get(&scenario.path(&tail), Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(body["next_cursor"], Value::Null);
    assert_eq!(
        ids(&body),
        vec![
            scenario.seeded.run_c.to_string(),
            scenario.seeded.run_b.to_string(),
            scenario.seeded.run_a.to_string(),
        ]
    );
    assert_eq!(body["items"][0]["revision_number"], 1);
    assert_eq!(body["items"][1]["revision_number"], 2);

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?limit=2")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(
        ids(&body),
        vec![
            scenario.seeded.run_c.to_string(),
            scenario.seeded.run_b.to_string(),
        ]
    );
    assert_eq!(body["next_cursor"], scenario.seeded.run_b.to_string());

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?limit=2&cursor={}", scenario.seeded.run_b)),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(ids(&body), vec![scenario.seeded.run_a.to_string()]);
    assert_eq!(body["next_cursor"], Value::Null);

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?status=completed")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(ids(&body), vec![scenario.seeded.run_b.to_string()]);

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?revision={}", scenario.seeded.revision_v1)),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(
        ids(&body),
        vec![
            scenario.seeded.run_c.to_string(),
            scenario.seeded.run_a.to_string(),
        ]
    );

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?revision=1")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(
        ids(&body),
        vec![
            scenario.seeded.run_c.to_string(),
            scenario.seeded.run_a.to_string(),
        ]
    );

    let (status, body_text, body) = scenario
        .get(
            &scenario.path(&format!("{tail}?revision={}", scenario.seeded.revision_v2)),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body_text}");
    assert_eq!(ids(&body), vec![scenario.seeded.run_b.to_string()]);

    let (status, body_text, _) = scenario
        .get(
            &scenario.path(&format!("{tail}?status=unknown")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");

    let (status, body_text, _) = scenario
        .get(
            &scenario.path(&format!(
                "{tail}?revision={}",
                scenario.seeded.other_revision
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body_text}");

    let (status, body_text, _) = scenario
        .get(
            &scenario.path(&format!("{tail}?revision=999")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body_text}");

    let (status, body_text, _) = scenario
        .get(
            &scenario.path(&format!("{tail}?cursor={}", ExecutionId::generate())),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_detail_pins_the_exact_revision_and_redacts_freeform_fields() {
    let scenario = Scenario::new("detail").await;
    let (status, text, body) = scenario
        .get(
            &scenario.path(&format!(
                "/flows/{}/runs/{}",
                scenario.seeded.flow, scenario.seeded.run_b
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    for marker in [
        "CUSTOMER-FIELD-VALUE",
        "CUSTOMER-RESULT",
        "CUSTOMER-EFFECT-TEXT",
        "CUSTOMER-EFFECT-REASON",
        "CUSTOMER-JEV-CHOICE",
        "CUSTOMER-FAILURE-REASON",
        "5521999990000",
        "peer-b",
    ] {
        assert!(!text.contains(marker), "detail leaked `{marker}`: {text}");
    }
    assert_eq!(body["run"]["id"], scenario.seeded.run_b.to_string());
    assert_eq!(body["run"]["status"], "completed");
    assert_eq!(
        body["run"]["revision_id"],
        scenario.seeded.revision_v2.to_string()
    );
    assert_eq!(body["run"]["revision_number"], 2);
    assert_eq!(body["flow"]["id"], scenario.seeded.flow.to_string());
    assert_eq!(body["case"]["id"], scenario.seeded.case_b.to_string());
    assert!(!text.contains("external_peer"));
    assert_eq!(
        body["revision"]["id"],
        scenario.seeded.revision_v2.to_string()
    );
    assert_eq!(body["revision"]["number"], 2);
    assert_eq!(
        body["revision"]["source_sha256"],
        sha256_of_source(SCRIPT_V2)
    );
    assert_eq!(
        body["links"]["case"],
        format!(
            "/admin/v1/orgs/{}/cases/{}",
            scenario.seeded.org, scenario.seeded.case_b
        )
    );
    assert_eq!(body["visited"]["steps"], json!(["gather"]));
    assert_eq!(
        body["visited"]["actions"],
        json!([{ "step": "gather", "action": "approve" }])
    );
    assert_eq!(body["visited"]["decisions"], json!(["review"]));
    assert!(
        body["visited"].get("components").is_none(),
        "a run without components keeps the legacy visited shape"
    );
    assert!(body["events"]["next_cursor"].is_null());
    assert!(body["effects"]["next_cursor"].is_null());

    let effects = body["effects"]["items"].as_array().expect("effects");
    assert!(!effects.is_empty());
    for effect in effects {
        let object = effect.as_object().expect("effect object");
        for key in ["id", "state", "attempts", "sent_at", "created_at"] {
            assert!(object.contains_key(key), "effect misses `{key}`: {effect}");
        }
        for key in ["key", "kind"] {
            if let Some(value) = object.get(key) {
                assert!(value.is_string(), "effect field `{key}` is not text");
            }
        }
        assert!(object.get("payload").is_none());
        assert!(object.get("last_error").is_none());
        assert!(
            object.get("component").is_none(),
            "legacy effect gained a component"
        );
        assert!(object.get("mode").is_none(), "legacy effect gained a mode");
        assert!(
            object.get("reason").is_none(),
            "legacy effect gained a reason"
        );
    }

    let events = body["events"]["items"].as_array().expect("events");
    let safe = [
        "seq",
        "kind",
        "actor_kind",
        "created_at",
        "node",
        "action",
        "decision",
        "destination",
        "result",
        "closes_service",
        "effect",
    ];
    for event in events {
        let object = event.as_object().expect("event object");
        for key in object.keys() {
            assert!(
                safe.contains(&key.as_str()),
                "unexpected event field `{key}`"
            );
        }
        if let Some(effect) = object.get("effect").and_then(Value::as_object) {
            for key in effect.keys() {
                assert!(
                    [
                        "id",
                        "key",
                        "kind",
                        "node",
                        "attempt",
                        "component",
                        "reason",
                    ]
                    .contains(&key.as_str()),
                    "unexpected effect event field `{key}`"
                );
            }
        }
    }
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "decision_resolved"
                && event["node"] == "review"
                && event["destination"] == "accepted"
                && event["result"] == true)
    );
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "execution_completed" && event["node"] == "accepted")
    );
    assert!(events.iter().any(|event| event["kind"] == "action_executed"
        && event["node"] == "gather"
        && event["action"] == "approve"));
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "flow_started" && event["node"] == "gather")
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event["kind"] == "action_executed" && event.get("action").is_none())
            .count(),
        1
    );

    let (status, text, body) = scenario
        .get(
            &scenario.path(&format!(
                "/flows/{}/runs/{}",
                scenario.seeded.flow, scenario.seeded.run_c
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["run"]["status"], "failed");
    assert!(!text.contains("CUSTOMER-FAILURE-REASON"));
    assert!(
        body["events"]["items"]
            .as_array()
            .expect("failed events")
            .iter()
            .any(|event| event["kind"] == "execution_failed" && event["node"] == "check")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tenant_and_run_flow_mismatch_fail_closed() {
    let scenario = Scenario::new("isolation").await;
    let tail = format!("/flows/{}/runs", scenario.seeded.flow);

    let (status, _, _) = scenario.get(&scenario.path(&tail), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let foreign = format!(
        "/admin/v1/orgs/{}/flows/{}/runs",
        scenario.seeded.org, scenario.seeded.flow
    );
    let (status, body_text, _) = scenario
        .get(&foreign, Some(&scenario.seeded.other_token))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body_text}");

    let other_org_path = format!(
        "/admin/v1/orgs/{}/flows/{}/runs",
        scenario.seeded.other_org, scenario.seeded.flow
    );
    let (status, body_text, _) = scenario
        .get(&other_org_path, Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body_text}");

    let run_under_wrong_flow = format!(
        "/admin/v1/orgs/{}/flows/{}/runs/{}",
        scenario.seeded.org, scenario.seeded.other_flow, scenario.seeded.run_b
    );
    let (status, body_text, _) = scenario
        .get(&run_under_wrong_flow, Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body_text}");

    let other_flow_run = format!(
        "/admin/v1/orgs/{}/flows/{}/runs/{}",
        scenario.seeded.org, scenario.seeded.flow, scenario.seeded.run_other
    );
    let (status, body_text, _) = scenario
        .get(&other_flow_run, Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body_text}");

    let other_org_run = format!(
        "/admin/v1/orgs/{}/flows/{}/runs/{}",
        scenario.seeded.other_org, scenario.seeded.flow, scenario.seeded.run_b
    );
    let (status, body_text, _) = scenario
        .get(&other_org_run, Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body_text}");

    let cursor_other = format!("{tail}?cursor={}", scenario.seeded.run_other);
    let (status, body_text, _) = scenario
        .get(&scenario.path(&cursor_other), Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");

    let foreign_agent = scenario
        .store
        .agents()
        .create(
            scenario.seeded.other_org,
            NewAgent {
                name: "Foreign agent".to_owned(),
                slug: "foreign-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("foreign agent");
    let (foreign_flow, foreign_revision) = single_revision_flow(
        &scenario.store,
        scenario.seeded.other_org,
        "tenant_flow",
        SCRIPT_OTHER,
    );
    scenario
        .store
        .flows()
        .release(scenario.seeded.other_org, foreign_agent.id, foreign_flow)
        .expect("foreign grant");
    let foreign_case = new_case(
        &scenario.store,
        scenario.seeded.other_org,
        foreign_agent.id,
        "peer-foreign",
    );
    let foreign_run = start_run(
        &scenario.store,
        scenario.seeded.other_org,
        foreign_case,
        foreign_flow,
        foreign_revision,
        "ask",
        "CUSTOMER-JEV-CHOICE",
        vec![TransitionEffect {
            key: "step:ask/0".to_owned(),
            kind: "message_to_customer".to_owned(),
            payload_json: json!({ "text": "CUSTOMER-EFFECT-TEXT" }).to_string(),
        }],
    );
    let foreign_cursor = format!("{tail}?cursor={foreign_run}");
    let (status, body_text, _) = scenario
        .get(
            &scenario.path(&foreign_cursor),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");

    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("test database");
    connection
        .execute(
            "INSERT INTO case_events
                (id, org_id, case_id, execution_id, seq, kind, actor_kind, actor_ref,
                 payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, 9000, 'step_entered', 'system', NULL, ?5, 9000)",
            rusqlite::params![
                poph_types::RecordEventId::generate().to_string(),
                scenario.seeded.other_org.to_string(),
                foreign_case.to_string(),
                foreign_run.to_string(),
                json!({ "step": "ask" }).to_string(),
            ],
        )
        .expect("foreign event");
    let event_cursor = format!(
        "/flows/{}/runs/{}?event_cursor=9000",
        scenario.seeded.flow, scenario.seeded.run_b
    );
    let (status, body_text, _) = scenario
        .get(&scenario.path(&event_cursor), Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");

    let foreign_effect = scenario
        .store
        .executions()
        .effects(scenario.seeded.other_org, foreign_run)
        .expect("foreign effects")
        .into_iter()
        .next()
        .expect("foreign effect")
        .id;
    let effect_cursor = format!(
        "/flows/{}/runs/{}?effect_cursor={foreign_effect}",
        scenario.seeded.flow, scenario.seeded.run_b
    );
    let (status, body_text, _) = scenario
        .get(&scenario.path(&effect_cursor), Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body_text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_run_pages_events_and_effects_deterministically() {
    let scenario = Scenario::new("paging").await;
    let org = scenario.seeded.org;
    let case = scenario.seeded.case_b;
    let run = scenario.seeded.run_b;
    for index in 0..60 {
        scenario
            .store
            .cases()
            .register_event(
                org,
                case,
                NewRecordEvent {
                    execution_id: Some(run),
                    kind: RecordEventKind::StepEntered,
                    actor_kind: EventActor::System,
                    actor_ref: None,
                    payload_json: json!({ "step": "gather" }).to_string(),
                    idempotency_key: Some(&format!("extra-{index}")),
                },
            )
            .expect("extra event");
    }
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("test database");
    for index in 0..55 {
        connection
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, payload_json, state,
                     attempts, last_error, next_attempt_at, sent_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'message_to_customer', ?6, 'pending', 0, NULL,
                         NULL, NULL, ?7)",
                rusqlite::params![
                    EffectId::generate().to_string(),
                    org.to_string(),
                    case.to_string(),
                    run.to_string(),
                    format!("legacy:{index}"),
                    json!({ "text": "CUSTOMER-EFFECT-TEXT" }).to_string(),
                    10_000 + i64::from(index),
                ],
            )
            .expect("extra effect");
    }

    let tail = format!(
        "/flows/{}/runs/{}?limit=50",
        scenario.seeded.flow, scenario.seeded.run_b
    );
    let (status, text, first) = scenario
        .get(&scenario.path(&tail), Some(&scenario.seeded.token))
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(
        first["events"]["items"].as_array().expect("events").len(),
        50
    );
    assert_eq!(
        first["effects"]["items"].as_array().expect("effects").len(),
        50
    );
    let event_cursor = first["events"]["next_cursor"]
        .as_str()
        .expect("event cursor")
        .to_owned();
    let effect_cursor = first["effects"]["next_cursor"]
        .as_str()
        .expect("effect cursor")
        .to_owned();
    let (_, _, again) = scenario
        .get(&scenario.path(&tail), Some(&scenario.seeded.token))
        .await;
    assert_eq!(first["events"], again["events"]);
    assert_eq!(first["effects"], again["effects"]);

    let (status, text, second) = scenario
        .get(
            &scenario.path(&format!("{tail}&event_cursor={event_cursor}")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let first_events = first["events"]["items"].as_array().expect("first events");
    let second_events = second["events"]["items"].as_array().expect("second events");
    assert_eq!(first_events.len() + second_events.len(), 71);
    assert!(second["events"]["next_cursor"].is_null());
    let mut last_seq = 0;
    for event in first_events.iter().chain(second_events.iter()) {
        let seq = event["seq"].as_i64().expect("seq");
        assert!(seq > last_seq, "event pages are not sequential");
        last_seq = seq;
    }

    let (status, text, second) = scenario
        .get(
            &scenario.path(&format!("{tail}&effect_cursor={effect_cursor}")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let first_effects = first["effects"]["items"].as_array().expect("first effects");
    let second_effects = second["effects"]["items"]
        .as_array()
        .expect("second effects");
    assert_eq!(first_effects.len() + second_effects.len(), 57);
    assert!(second["effects"]["next_cursor"].is_null());
    let mut ids = std::collections::BTreeSet::new();
    for effect in first_effects.iter().chain(second_effects.iter()) {
        assert!(ids.insert(effect["id"].as_str().expect("effect id")));
        if let Some(key) = effect["key"].as_str() {
            assert!(
                !key.starts_with("legacy:"),
                "unverified key `{key}` escaped"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn records_of_another_case_and_revision_are_not_read() {
    let scenario = Scenario::new("consistency").await;
    let org = scenario.seeded.org;
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("test database");
    connection
        .execute(
            "INSERT INTO case_events
                (id, org_id, case_id, execution_id, seq, kind, actor_kind, actor_ref,
                 payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, 9001, 'step_entered', 'system', NULL, ?5, 9001)",
            rusqlite::params![
                poph_types::RecordEventId::generate().to_string(),
                org.to_string(),
                scenario.seeded.case_c.to_string(),
                scenario.seeded.run_b.to_string(),
                json!({ "step": "gather" }).to_string(),
            ],
        )
        .expect("divergent event");
    let divergent_effect = EffectId::generate().to_string();
    connection
        .execute(
            "INSERT INTO flow_effects
                (id, org_id, case_id, execution_id, key, kind, payload_json, state,
                 attempts, last_error, next_attempt_at, sent_at, created_at)
             VALUES (?1, ?2, ?3, ?4, 'divergent:0', 'message_to_customer', ?5, 'sent', 0,
                     NULL, NULL, 9999, 9999)",
            rusqlite::params![
                divergent_effect,
                org.to_string(),
                scenario.seeded.case_c.to_string(),
                scenario.seeded.run_b.to_string(),
                json!({ "text": "CUSTOMER-EFFECT-TEXT" }).to_string(),
            ],
        )
        .expect("divergent effect");
    connection
        .execute(
            "UPDATE flow_executions SET current_node = 'CUSTOMER-FIELD-VALUE' WHERE id = ?1",
            rusqlite::params![scenario.seeded.run_c.to_string()],
        )
        .expect("synthetic current node");

    let (status, text, detail) = scenario
        .get(
            &scenario.path(&format!(
                "/flows/{}/runs/{}",
                scenario.seeded.flow, scenario.seeded.run_b
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(!text.contains("DIVERGENT-EFFECT"));
    assert!(
        detail["events"]["items"]
            .as_array()
            .expect("events")
            .iter()
            .all(|event| event["seq"] != 9001)
    );
    assert!(
        detail["effects"]["items"]
            .as_array()
            .expect("effects")
            .iter()
            .all(|effect| effect["id"] != divergent_effect)
    );

    let (status, text, detail) = scenario
        .get(
            &scenario.path(&format!(
                "/flows/{}/runs/{}",
                scenario.seeded.flow, scenario.seeded.run_c
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(detail["run"]["current_node"].is_null());
    assert!(!text.contains("CUSTOMER-FIELD-VALUE"));

    let (status, _, list) = scenario
        .get(
            &scenario.path(&format!("/flows/{}/runs", scenario.seeded.flow)),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let failed = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == scenario.seeded.run_c.to_string())
        .expect("failed run in the list");
    assert!(failed["current_node"].is_null());

    let case_d = new_case(
        &scenario.store,
        org,
        scenario.seeded.agent,
        "peer-consistency",
    );
    let inconsistent = ExecutionId::generate();
    connection
        .execute(
            "INSERT INTO flow_executions
                (id, org_id, case_id, flow_id, revision_id, status, current_node, data_json,
                 result, end_reason, started_at, completed_at, version)
             VALUES (?1, ?2, ?3, ?4, ?5, 'completed', 'accepted', '{}', NULL, NULL, 5000,
                     5001, 1)",
            rusqlite::params![
                inconsistent.to_string(),
                org.to_string(),
                case_d.to_string(),
                scenario.seeded.flow.to_string(),
                scenario.seeded.other_revision.to_string(),
            ],
        )
        .expect("inconsistent execution");
    let (status, _, list) = scenario
        .get(
            &scenario.path(&format!("/flows/{}/runs", scenario.seeded.flow)),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        list["items"]
            .as_array()
            .expect("items")
            .iter()
            .all(|item| item["id"] != inconsistent.to_string())
    );
    let (status, text, _) = scenario
        .get(
            &scenario.path(&format!(
                "/flows/{}/runs/{inconsistent}",
                scenario.seeded.flow
            )),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openapi_publishes_run_and_simulation_routes() {
    let scenario = Scenario::new("openapi").await;
    let (status, text, document) = scenario.get("/admin/v1/openapi.json", None).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let paths = &document["paths"];
    assert_eq!(
        paths["/admin/v1/orgs/{org_id}/flows/{flow_id}/runs"]["get"]["operationId"],
        "flows_runs_list"
    );
    assert_eq!(
        paths["/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}"]["get"]["operationId"],
        "flows_runs_show"
    );
    assert_eq!(
        paths["/admin/v1/orgs/{org_id}/flows/authoring/simulate"]["post"]["operationId"],
        "flows_authoring_simulate"
    );
    let schemas = document["components"]["schemas"]
        .as_object()
        .expect("schemas");
    for name in [
        "FlowRunDetail",
        "FlowRunSummary",
        "FlowRunEvent",
        "FlowRunEffect",
        "FlowSimulation",
    ] {
        assert!(schemas.contains_key(name), "the OpenAPI misses `{name}`");
    }
    let detail = &schemas["FlowRunDetail"];
    assert!(detail["properties"]["events"].is_object());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_router_serves_the_simulation_handler() {
    let scenario = Scenario::new("simulation").await;
    let (status, text, body) = scenario
        .ask(
            Method::POST,
            &scenario.path("/flows/authoring/simulate"),
            Some(&scenario.seeded.token),
            Some(json!({
                "source": SCRIPT_V1,
                "digest": sha256_of_source(SCRIPT_V1),
                "actions": [],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["digest"], sha256_of_source(SCRIPT_V1));
    assert_eq!(body["state"]["node"], "collect");
    assert_eq!(body["missing"][0]["field"], "name");

    let (status, body) = scenario.list_by_flow_status(&scenario.seeded.flow).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the simulation must not write executions"
    );
    assert_eq!(body["items"].as_array().expect("items").len(), 3);
}

impl Scenario {
    async fn list_by_flow_status(&self, flow: &FlowId) -> (StatusCode, Value) {
        let (status, _, body) = self
            .get(
                &self.path(&format!("/flows/{flow}/runs")),
                Some(&self.seeded.token),
            )
            .await;
        (status, body)
    }
}

const SCRIPT_WITH_DOCUMENT: &str = r#"flow(
    id = "document_flow",
    name = "Document flow",
    start = "collect",
    trigger = trigger(
        when = "The customer wants a document.",
        not_when = "The customer wants another flow.",
        examples = ["send the document"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    fields = [field("name", "Name", required = True)],
    actions = [
        action("confirm", "Confirm", requires = ["name"], goes_to = "send_proposal"),
    ],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file-1",
    values = [document_value("name", source = "collect.name")],
    goes_to = end("done", result = "Done"),
)
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn document_run_exposes_component_mode_and_closed_reason() {
    let scenario = Scenario::new("document").await;
    let org = scenario.seeded.org;
    let (document_flow, document_revision) =
        single_revision_flow(&scenario.store, org, "document_flow", SCRIPT_WITH_DOCUMENT);
    scenario
        .store
        .flows()
        .release(org, scenario.seeded.agent, document_flow)
        .expect("document flow grant");
    let conversation = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: scenario.seeded.agent,
                integration_id: None,
                channel: "console".to_owned(),
                external_peer: Some("peer-doc".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation");
    let case = scenario
        .store
        .cases()
        .by_conversation(org, conversation.id)
        .expect("case lookup")
        .expect("the conversation has a Case")
        .id;
    let run = start_run(
        &scenario.store,
        org,
        case,
        document_flow,
        document_revision,
        "collect",
        "CUSTOMER-JEV-CHOICE",
        Vec::new(),
    );

    let keys = [
        "component:send_proposal:0123456789abcdef",
        "component:send_proposal:fedcba9876543210",
        "component:send_proposal:aaaaaaaaaaaaaaaa",
    ];
    let effect_ids: Vec<EffectId> = keys.iter().map(|_| EffectId::generate()).collect();
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("test database");
    let failure = "text_does_not_fit: the text does not fit in the fields: nome";
    for (index, (key, effect_id)) in keys.iter().zip(&effect_ids).enumerate() {
        let (state, last_error, sent_at): (&str, Option<&str>, Option<i64>) = match index {
            2 => ("failed", Some(failure), None),
            _ => ("sent", None, Some(5_000 + index as i64)),
        };
        connection
            .execute(
                "INSERT INTO flow_effects
                    (id, org_id, case_id, execution_id, key, kind, payload_json, state,
                     attempts, last_error, next_attempt_at, sent_at, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'send_document', ?6, ?7, 1, ?8, NULL, ?9, ?10)",
                rusqlite::params![
                    effect_id.to_string(),
                    org.to_string(),
                    case.to_string(),
                    run.to_string(),
                    key,
                    json!({
                        "component": "send_proposal",
                        "document": "file-1",
                        "values": { "name": { "kind": "text", "value": "CUSTOMER-DOC-VALUE" } },
                    })
                    .to_string(),
                    state,
                    last_error,
                    sent_at,
                    4_900 + index as i64,
                ],
            )
            .expect("document effect");
        scenario
            .store
            .cases()
            .register_event(
                org,
                case,
                NewRecordEvent {
                    execution_id: Some(run),
                    kind: RecordEventKind::EffectCreated,
                    actor_kind: EventActor::System,
                    actor_ref: Some("fluxo"),
                    payload_json: json!({
                        "key": key,
                        "kind": "send_document",
                        "node": "component:send_proposal",
                    })
                    .to_string(),
                    idempotency_key: Some(&format!("document-created-{index}")),
                },
            )
            .expect("effect created event");
    }
    scenario
        .store
        .cases()
        .register_event(
            org,
            case,
            NewRecordEvent {
                execution_id: Some(run),
                kind: RecordEventKind::EffectFailed,
                actor_kind: EventActor::System,
                actor_ref: Some("fluxo"),
                payload_json: json!({
                    "effect": effect_ids[2].to_string(),
                    "key": keys[2],
                    "kind": "send_document",
                    "attempt": 1,
                    "detail": failure,
                })
                .to_string(),
                idempotency_key: Some("document-failed"),
            },
        )
        .expect("effect failed event");
    for (index, text) in [
        (0, String::new()),
        (
            1,
            "Open your document: https://example.test/d/customer-link-code-must-not-leak"
                .to_owned(),
        ),
    ] {
        connection
            .execute(
                "INSERT INTO messages
                    (id, org_id, conversation_id, direction, role, text, attachments_json,
                     external_id, turn_id, created_at, origin, author_name)
                 VALUES (?1, ?2, ?3, 'out', 'assistant', ?4, '[]', ?5, NULL, ?6, 'agent', NULL)",
                rusqlite::params![
                    MessageId::generate().to_string(),
                    org.to_string(),
                    conversation.id.to_string(),
                    text,
                    format!("flow-effect:{}:{}", effect_ids[index], keys[index]),
                    5_100 + index as i64,
                ],
            )
            .expect("delivery message");
    }

    let (status, text, body) = scenario
        .get(
            &scenario.path(&format!("/flows/{document_flow}/runs/{run}")),
            Some(&scenario.seeded.token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    for marker in [
        "CUSTOMER-DOC-VALUE",
        "customer-link-code-must-not-leak",
        "does not fit in the fields",
        "peer-doc",
    ] {
        assert!(
            !text.contains(marker),
            "document detail leaked `{marker}`: {text}"
        );
    }
    assert_eq!(body["visited"]["components"], json!(["send_proposal"]));

    let effects = body["effects"]["items"].as_array().expect("effects");
    assert_eq!(effects.len(), 3);
    let by_id = |id: &EffectId| {
        effects
            .iter()
            .find(|effect| effect["id"] == id.to_string())
            .unwrap_or_else(|| panic!("effect {id} missing"))
            .clone()
    };
    let file = by_id(&effect_ids[0]);
    assert_eq!(file["key"], keys[0]);
    assert_eq!(file["kind"], "send_document");
    assert_eq!(file["component"], "send_proposal");
    assert_eq!(file["mode"], "file");
    assert!(
        file.get("reason").is_none(),
        "sent file effect gained a reason"
    );
    let link = by_id(&effect_ids[1]);
    assert_eq!(link["component"], "send_proposal");
    assert_eq!(link["mode"], "link");
    assert!(
        link.get("reason").is_none(),
        "sent link effect gained a reason"
    );
    let failed = by_id(&effect_ids[2]);
    assert_eq!(failed["component"], "send_proposal");
    assert_eq!(failed["reason"], "text_does_not_fit");
    assert!(failed.get("mode").is_none(), "failed effect gained a mode");

    let events = body["events"]["items"].as_array().expect("events");
    assert!(
        events.iter().any(|event| {
            event["kind"] == "effect_created"
                && event["effect"]["component"] == "send_proposal"
                && event["effect"]["key"] == keys[0]
        }),
        "effect_created does not link the component: {events:?}"
    );
    assert!(
        events.iter().any(|event| {
            event["kind"] == "effect_failed"
                && event["effect"]["component"] == "send_proposal"
                && event["effect"]["reason"] == "text_does_not_fit"
        }),
        "effect_failed does not carry the closed reason: {events:?}"
    );
}
