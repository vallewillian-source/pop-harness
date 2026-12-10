use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::routing::post;
use poph_flows::ProducedEffect;
use poph_flows::ir::Effect;
use poph_flows::sha256_of_source;
use poph_server::ServerState;
use poph_server::api::flow_authoring;
use poph_server::flow_effects::effect_of_transition;
use poph_store::{
    ExecutionStart, ExecutionState, NewAgent, NewConversation, NewOrg, NewOutboxItem, Store,
    TransitionEffect,
};
use poph_types::{EventActor, ExecutionStatus, FlowId, HarnessConfig, RevisionId, TurnId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const SCRIPT: &str = r#"flow(
    id = "server_simulation",
    name = "Server simulation",
    start = "ask",
    trigger = trigger(
        when = "The customer wants a simulated answer.",
        not_when = "The customer wants a production answer.",
        examples = ["simulate this"],
    ),
)

step(
    id = "ask",
    name = "Ask",
    fields = [field("name", "Name", required = True)],
    on_enter = [message_to_customer("Case {case.id} from {client.peer}.")],
    actions = [
        action(
            "go",
            "Go",
            requires = ["name"],
            goes_to = "check",
            effects = [
                message_to_customer("Ready for {ask.name} in {case.id}."),
                notify_whatsapp(to = "5521999990000", message = "Notice for {ask.name}."),
                forward("Logistics"),
                sync_calendar("remove"),
            ],
        ),
    ],
)

decision(
    id = "check",
    condition = equal("ask.name", "Ana"),
    then = end("accepted", result = "Accepted"),
    otherwise = end("refused", result = "Refused"),
)
"#;

const TABLES: &[&str] = &[
    "cases",
    "case_events",
    "flow_executions",
    "flow_effects",
    "flows",
    "flow_revisions",
    "agent_flows",
    "outbox",
    "inbox",
    "conversations",
    "messages",
    "turns",
];

const CONTENT_TABLES: &[&str] = &[
    "cases",
    "case_events",
    "flow_executions",
    "flow_execution_steps",
    "flows",
    "flow_revisions",
    "agent_flows",
    "flow_effects",
    "outbox",
    "inbox",
    "conversations",
    "messages",
    "turns",
];

fn seeded_effects() -> Vec<TransitionEffect> {
    vec![
        effect_of_transition(&ProducedEffect {
            key: "step:ask/0".to_owned(),
            no: "step:ask".to_owned(),
            index: 0,
            effect: Effect::MessageToCustomer {
                text: "Seeded customer message".to_owned(),
            },
        }),
        effect_of_transition(&ProducedEffect {
            key: "action:ask.go/0".to_owned(),
            no: "action:ask.go".to_owned(),
            index: 0,
            effect: Effect::NotifyWhatsApp {
                to: "5521988880002".to_owned(),
                message: "Seeded team notice".to_owned(),
            },
        }),
        effect_of_transition(&ProducedEffect {
            key: "action:ask.go/1".to_owned(),
            no: "action:ask.go".to_owned(),
            index: 1,
            effect: Effect::Forward {
                department: "Logistics".to_owned(),
            },
        }),
        effect_of_transition(&ProducedEffect {
            key: "action:ask.go/2".to_owned(),
            no: "action:ask.go".to_owned(),
            index: 2,
            effect: Effect::SyncCalendar {
                operation: "remove".to_owned(),
                start: None,
                end: None,
                title: None,
                location: None,
                executor: None,
            },
        }),
    ]
}

fn seed_existing_records(scenario: &Scenario) {
    let org = scenario.org.parse().expect("org id");
    let agent = scenario
        .store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Seeded agent".to_owned(),
                slug: "seeded-agent".to_owned(),
                ..Default::default()
            },
        )
        .expect("agent");
    let conversation = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "console".to_owned(),
                external_peer: Some("seeded-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation")
        .id;
    let case = scenario
        .store
        .cases()
        .by_conversation(org, conversation)
        .expect("case read")
        .expect("the conversation is born with a Case")
        .id;
    let flow: FlowId = uuid::Uuid::now_v7().to_string().parse().expect("flow");
    let revision: RevisionId = uuid::Uuid::now_v7().to_string().parse().expect("revision");
    let connection =
        rusqlite::Connection::open(scenario.store.harness_path()).expect("test database");
    connection
        .execute(
            "INSERT INTO flows (id, org_id, slug, name, description, status, draft_source, current_revision, version)
             VALUES (?1, ?2, 'seeded_flow', 'Seeded flow', '', 'active', '', 1, 1)",
            rusqlite::params![flow.to_string(), org.to_string()],
        )
        .expect("flow row");
    connection
        .execute(
            "INSERT INTO flow_revisions (id, org_id, flow_id, number, source, source_sha256, definition_json, schema_version, published_at, published_by, resolutions_json)
             VALUES (?1, ?2, ?3, 1, 'flow()', 'sha', '{}', 1, 1, 'admin_token', '{}')",
            rusqlite::params![revision.to_string(), org.to_string(), flow.to_string()],
        )
        .expect("revision row");
    scenario
        .store
        .flows()
        .release(org, agent.id, flow)
        .expect("flow grant");
    scenario
        .store
        .executions()
        .start_execution(
            org,
            ExecutionStart {
                idempotency_key: None,
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: Some("seeded-agent"),
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "ask".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: seeded_effects(),
            },
        )
        .expect("existing execution");
    scenario
        .store
        .outbox()
        .enqueue(
            org,
            NewOutboxItem {
                conversation_id: conversation,
                turn_id: TurnId::generate(),
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({ "text": "Seeded delivery" }).to_string(),
            },
        )
        .expect("outbox row");
}

fn snapshot(store: &Store) -> Vec<(String, Vec<Vec<String>>)> {
    let connection = rusqlite::Connection::open(store.harness_path()).expect("test database");
    CONTENT_TABLES
        .iter()
        .map(|table| {
            let mut statement = connection
                .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
                .unwrap_or_else(|error| panic!("prepare {table}: {error}"));
            let columns = statement.column_count();
            let rows: Vec<Vec<String>> = statement
                .query_map([], |row| {
                    let mut values = Vec::with_capacity(columns);
                    for index in 0..columns {
                        let value: rusqlite::types::Value = row.get(index)?;
                        values.push(format!("{value:?}"));
                    }
                    Ok(values)
                })
                .unwrap_or_else(|error| panic!("query {table}: {error}"))
                .collect::<Result<Vec<_>, _>>()
                .unwrap_or_else(|error| panic!("rows {table}: {error}"));
            ((*table).to_owned(), rows)
        })
        .collect()
}

fn table_rows(snapshot: &[(String, Vec<Vec<String>>)], table: &str) -> usize {
    snapshot
        .iter()
        .find(|(name, _)| name == table)
        .map(|(_, rows)| rows.len())
        .unwrap_or(0)
}

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

async fn serve(app: Router) -> (String, oneshot::Sender<()>) {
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

struct Scenario {
    base: String,
    client: Client,
    org: String,
    token: String,
    store: Arc<Store>,
    state: ServerState,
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
            "poph-server-pf13-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.server.port = 7483;
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Simulation {label}"),
                slug: format!("simulation-{label}"),
                config_json: "{}".to_owned(),
            })
            .expect("org");
        let secret = format!("simulation-secret-{label}");
        let admin = store
            .tokens()
            .create(Some(org.id), "simulation", &hash_argon2(&secret))
            .expect("org token");
        let token = format!("poph_{}_{secret}", admin.id);

        let app = Router::new()
            .route(
                "/admin/v1/orgs/{org_id}/flows/authoring/simulate",
                post(flow_authoring::simulate),
            )
            .with_state(state.clone());
        let (base, shutdown) = serve(app).await;
        wait_until_ready(&base).await;

        Self {
            base,
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            org: org.id.to_string(),
            token,
            store,
            state,
            _directory: directory,
            _shutdown: shutdown,
        }
    }

    fn path(&self, org: &str) -> String {
        format!("/admin/v1/orgs/{org}/flows/authoring/simulate")
    }

    async fn ask(
        &self,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.ask_at(&self.base, path, token, body).await
    }

    async fn ask_at(
        &self,
        base: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(Method::POST, format!("{base}{path}"));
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
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    fn counts(&self) -> Vec<(String, i64)> {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("test database");
        TABLES
            .iter()
            .map(|table| {
                let count: i64 = connection
                    .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                        row.get(0)
                    })
                    .unwrap_or_else(|error| panic!("count {table}: {error}"));
                ((*table).to_owned(), count)
            })
            .collect()
    }

    fn body(&self, actions: Value) -> Value {
        json!({
            "source": SCRIPT,
            "digest": sha256_of_source(SCRIPT),
            "actions": actions,
        })
    }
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_requires_a_token_and_the_matching_org() {
    let scenario = Scenario::new("auth").await;
    let body = scenario.body(json!([{ "action": "go", "fields": { "name": "Ana" } }]));

    let (status, _) = scenario
        .ask(&scenario.path(&scenario.org), None, Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let other = scenario
        .store
        .orgs()
        .create(NewOrg {
            name: "Other".to_owned(),
            slug: "simulation-other".to_owned(),
            config_json: "{}".to_owned(),
        })
        .expect("other org");
    let (status, body) = scenario
        .ask(
            &scenario.path(&other.id.to_string()),
            Some(&scenario.token),
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_runs_a_guided_trace_and_writes_nothing() {
    let scenario = Scenario::new("trace").await;
    let before = scenario.counts();

    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(scenario.body(json!([
                { "action": "go", "actor": "agent", "fields": { "name": "Ana" } },
            ]))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], 1);
    assert_eq!(body["status"], "completed");
    assert_eq!(body["digest"], sha256_of_source(SCRIPT));
    assert_eq!(body["transitions"], 1);
    assert_eq!(body["output"], "Ready for Ana in simulation-case.");
    assert_eq!(body["context"]["case_id"], "simulation-case");
    assert_eq!(body["context"]["client_peer"], "simulation-client");
    assert_eq!(body["context"]["synthetic"], true);
    assert!(body["stop"].is_null());
    assert_eq!(body["visited"], json!(["ask", "check", "accepted"]));
    assert_eq!(body["state"]["status"], "completed");
    assert_eq!(body["state"]["node"], "accepted");
    assert_eq!(body["state"]["node_kind"], "end");
    assert_eq!(body["state"]["result"], "Accepted");
    assert!(body["failure"].is_null());
    assert!(body["missing"].as_array().expect("missing").is_empty());
    assert!(
        body["candidates"]
            .as_array()
            .expect("candidates")
            .is_empty()
    );

    let timeline = body["timeline"].as_array().expect("timeline");
    assert!(
        timeline
            .iter()
            .any(|entry| entry["kind"] == "decision_resolved"
                && entry["node"] == "check"
                && entry["result"] == true
                && entry["destination"] == "accepted")
    );
    assert!(
        timeline
            .iter()
            .any(|entry| entry["kind"] == "execution_completed"
                && entry["node"] == "accepted"
                && entry["outcome"] == "Accepted")
    );
    assert!(
        timeline
            .iter()
            .any(|entry| entry["kind"] == "action_executed"
                && entry["action"] == "go"
                && entry["actor"] == "agent")
    );

    let effects = body["effects"].as_array().expect("effects");
    assert_eq!(effects.len(), 5);
    assert_eq!(
        effects
            .iter()
            .map(|effect| effect["kind"].as_str().expect("kind"))
            .collect::<Vec<_>>(),
        vec![
            "message_to_customer",
            "message_to_customer",
            "notify_whatsapp",
            "forward",
            "sync_calendar",
        ]
    );
    assert_eq!(effects[0]["node"], "step:ask");
    assert_eq!(
        effects[0]["effect"]["text"],
        "Case simulation-case from simulation-client."
    );
    assert_eq!(
        effects[1]["effect"]["text"],
        "Ready for Ana in simulation-case."
    );
    assert!(
        timeline
            .iter()
            .any(|entry| entry["kind"] == "effect_created"
                && entry["effect"]["kind"] == "message_to_customer")
    );

    let after = scenario.counts();
    assert_eq!(
        before, after,
        "production tables changed: {before:?} -> {after:?}"
    );
    assert!(after.iter().all(|(_, count)| *count == 0), "{after:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_returns_partial_traces_with_missing_data_and_candidates() {
    let scenario = Scenario::new("partial").await;
    let mut body = scenario.body(json!([]));
    body["stop"] = json!({ "node": "ask" });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "stopped");
    assert_eq!(body["transitions"], 0);
    assert_eq!(body["state"]["node"], "ask");
    assert_eq!(body["stop"]["node"], "ask");
    assert_eq!(body["stop"]["status"], "reached");
    assert_eq!(body["stop"]["kind"], "step");
    assert_eq!(body["missing"][0]["field"], "name");
    assert_eq!(body["missing"][0]["kind"], "text");
    assert_eq!(body["candidates"][0]["id"], "go");
    assert_eq!(body["candidates"][0]["missing"], json!(["name"]));
    assert_eq!(
        body["output"],
        "Case simulation-case from simulation-client."
    );

    let mut decision = scenario.body(json!([{ "action": "go", "fields": { "name": "Ana" } }]));
    decision["stop"] = json!({ "node": "check" });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(decision),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "stopped");
    assert_eq!(body["state"]["node"], "check");
    assert_eq!(body["state"]["node_kind"], "decision");
    assert_eq!(body["stop"]["status"], "reached");
    assert_eq!(body["stop"]["kind"], "decision");
    assert_eq!(body["stop"]["result"], true);
    assert_eq!(body["stop"]["destination"], "accepted");
    assert!(
        !body["timeline"]
            .as_array()
            .expect("timeline")
            .iter()
            .any(|entry| entry["kind"] == "execution_completed")
    );

    let mut opposite = scenario.body(json!([{ "action": "go", "fields": { "name": "Bob" } }]));
    opposite["stop"] = json!({ "node": "accepted" });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(opposite),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["state"]["node"], "refused");
    assert_eq!(body["stop"]["status"], "outside_path");
    assert!(body["stop"]["kind"].is_null());

    let mut pending = scenario.body(json!([]));
    pending["stop"] = json!({ "node": "accepted" });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(pending),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "paused");
    assert_eq!(body["stop"]["status"], "pending");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_rejects_stale_digest_limits_and_budgets() {
    let scenario = Scenario::new("limits").await;

    let mut stale = scenario.body(json!([]));
    stale["digest"] = json!("0".repeat(64));
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(stale),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "base_digest_mismatch");
    assert_eq!(body["details"]["current_digest"], sha256_of_source(SCRIPT));

    let actions: Vec<Value> = (0..51).map(|_| json!({ "action": "go" })).collect();
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(scenario.body(Value::Array(actions))),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "too_many_transitions");
    assert_eq!(body["details"]["limit"], 50);

    let mut unknown_stop = scenario.body(json!([]));
    unknown_stop["stop"] = json!({ "node": "ghost" });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(unknown_stop),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "unknown_stop");

    let broken = json!({
        "source": "flow(id = \"broken\")\n",
        "digest": sha256_of_source("flow(id = \"broken\")\n"),
        "actions": [],
    });
    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(broken),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "invalid_source");
    assert!(
        body["details"]["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .any(|diagnostic| diagnostic["severity"] == "error")
    );

    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(json!({
                "source": SCRIPT,
                "digest": sha256_of_source(SCRIPT),
                "actions": [{ "action": "go", "actor": "customer" }],
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "validation_error");
    assert_eq!(body["details"]["field"], "actor");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_limits_concurrent_simulations() {
    let scenario = Scenario::new("admission").await;
    let admission = scenario.state.simulation_admission();
    let permits = admission.available_permits();
    assert!(permits > 0);
    let held = admission
        .clone()
        .acquire_many_owned(u32::try_from(permits).expect("permits"))
        .await
        .expect("holds the admission");

    let request = scenario.body(json!([{ "action": "go", "fields": { "name": "Ana" } }]));
    let (status, reply) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(request.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{reply}");
    assert_eq!(reply["code"], "simulation_busy");

    drop(held);
    let (status, reply) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(request),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_keeps_existing_records_identical_with_all_effects() {
    let scenario = Scenario::new("seeded").await;
    seed_existing_records(&scenario);
    let before = snapshot(&scenario.store);
    assert!(table_rows(&before, "cases") > 0, "{before:?}");
    assert!(table_rows(&before, "case_events") > 0, "{before:?}");
    assert!(table_rows(&before, "flow_executions") > 0, "{before:?}");
    assert!(table_rows(&before, "flow_effects") >= 4, "{before:?}");
    assert!(table_rows(&before, "outbox") > 0, "{before:?}");

    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(scenario.body(json!([
                { "action": "go", "fields": { "name": "Ana" } },
            ]))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "completed");
    assert_eq!(body["effects"].as_array().expect("effects").len(), 5);

    let after = snapshot(&scenario.store);
    assert_eq!(
        before, after,
        "existing Case, execution, queue or delivery records changed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn isolated_handler_is_mounted_in_the_full_router() {
    let scenario = Scenario::new("mounted").await;
    let (base, _shutdown) = serve(poph_server::api::router(scenario.state.clone())).await;
    wait_until_ready(&base).await;

    let (status, body) = scenario
        .ask_at(
            &base,
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(scenario.body(json!([]))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["context"]["synthetic"], true);

    let (status, body) = scenario
        .ask(
            &scenario.path(&scenario.org),
            Some(&scenario.token),
            Some(scenario.body(json!([]))),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
