use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use poph_matrix::error::Classification;
use poph_matrix::users::{DEFAULT_CACHE_CAP, Ghost, GhostIds, GhostsError, VirtualUsers};
use poph_matrix::{ClientConfig, MatrixClient};
use poph_types::Secret;
use serde_json::{Value, json};

const CANARIO: &str = "CANARY-MX10-cannot-leak";

#[derive(Clone, Debug)]
struct FakeResponse {
    status: u16,
    body: Value,
}

impl FakeResponse {
    fn ok(body: Value) -> Self {
        Self { status: 200, body }
    }

    fn error(status: u16, body: Value) -> Self {
        Self { status, body }
    }
}

#[derive(Clone, Debug, Default)]
struct Record {
    method: String,
    path: String,
    query: String,
    body: Value,
    authorization_matches: bool,
}

#[derive(Default)]
struct FakeState {
    script: VecDeque<FakeResponse>,
    records: Vec<Record>,
    expected_token: String,
}

async fn attend(
    State(state): State<Arc<Mutex<FakeState>>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let response = {
        let mut guard = state.lock().expect("fake Synapse lock");
        let authorization = headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok());
        let record = Record {
            method: method.to_string(),
            path: uri.path().to_owned(),
            query: uri.query().unwrap_or_default().to_owned(),
            body: serde_json::from_str(&body).unwrap_or(Value::Null),
            authorization_matches: authorization
                .map(|value| value == format!("Bearer {}", guard.expected_token))
                .unwrap_or(false),
        };
        guard.records.push(record);
        guard.script.pop_front().unwrap_or_else(|| {
            panic!(
                "a request arrived with no response in the script: {method} {}",
                uri.path()
            )
        })
    };
    let status = StatusCode::from_u16(response.status).expect("valid status");
    (
        status,
        [("content-type", "application/json")],
        response.body.to_string(),
    )
        .into_response()
}

struct Scenario {
    state: Arc<Mutex<FakeState>>,
    users: VirtualUsers,
}

impl Scenario {
    fn enqueue(&self, response: FakeResponse) {
        self.state.lock().expect("lock").script.push_back(response);
    }

    fn records(&self) -> Vec<Record> {
        self.state.lock().expect("lock").records.clone()
    }

    fn total(&self) -> usize {
        self.records().len()
    }

    fn last(&self) -> Record {
        self.records()
            .pop()
            .expect("there should have been some request")
    }
}

async fn scenario_with(cap: usize) -> Scenario {
    let state = Arc::new(Mutex::new(FakeState {
        expected_token: CANARIO.to_owned(),
        ..Default::default()
    }));
    let app = Router::new()
        .fallback(attend)
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("local address");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("fake Synapse up");
    });
    let config = ClientConfig::new(
        format!("http://{address}"),
        "matrix-dev.local",
        Secret::new(CANARIO.to_owned()),
    )
    .expect("client configuration");
    let client = MatrixClient::new(config).expect("client");
    let ids = GhostIds::new("ph", "matrix-dev.local").expect("ids");
    Scenario {
        state,
        users: VirtualUsers::new(client, ids, cap),
    }
}

async fn scenario() -> Scenario {
    scenario_with(DEFAULT_CACHE_CAP).await
}

fn id_of(prefix: &str, body: &str) -> String {
    format!("@ph_{prefix}_{body}:matrix-dev.local")
}

fn creation_record(id: &str) -> FakeResponse {
    FakeResponse::ok(json!({ "user_id": id }))
}

fn record_already_exists() -> FakeResponse {
    FakeResponse::error(
        400,
        json!({ "errcode": "M_USER_IN_USE", "error": "User ID already taken." }),
    )
}

fn profile_with(name: &str) -> FakeResponse {
    FakeResponse::ok(json!({ "displayname": name }))
}

fn profile_without_name() -> FakeResponse {
    FakeResponse::ok(json!({}))
}

fn applied_name() -> FakeResponse {
    FakeResponse::ok(json!({}))
}

#[tokio::test]
async fn new_record_applies_name_and_second_call_does_not_talk_to_synapse() {
    let c = scenario().await;
    let id = id_of("wa", "5511999999999");
    c.enqueue(creation_record(&id));
    c.enqueue(applied_name());

    let ghost = c
        .users
        .ensure_client("+55 (11) 99999-9999", "Maria")
        .await
        .expect("ghost ready");
    assert_eq!(ghost.user_id(), id);

    let records = c.records();
    assert_eq!(records.len(), 2, "register + name");
    assert_eq!(records[0].method, "POST");
    assert!(records[0].path.ends_with("/register"), "{records:?}");
    assert!(records[0].query.contains("kind=user"), "{records:?}");
    assert_eq!(
        records[0].body["username"],
        Value::from("ph_wa_5511999999999")
    );
    assert_eq!(
        records[0].body["type"],
        Value::from("m.login.application_service")
    );
    assert_eq!(records[0].body["inhibit_login"], Value::Bool(true));
    assert!(records[0].authorization_matches, "token outside the header");

    assert_eq!(records[1].method, "PUT");
    assert!(records[1].path.ends_with("/displayname"), "{records:?}");
    assert_eq!(
        records[1].body["displayname"],
        Value::from("Maria (WhatsApp)")
    );
    assert!(
        records[1].query.contains("user_id=%40ph_wa_5511999999999")
            || records[1].query.contains("user_id=@ph_wa_5511999999999"),
        "wrong disguise: {}",
        records[1].query
    );

    let again = c
        .users
        .ensure_client("5511999999999", "Maria")
        .await
        .expect("ghost ready");
    assert_eq!(again, ghost);
    assert_eq!(
        c.total(),
        2,
        "the cache should have avoided the second round"
    );
    assert_eq!(c.users.cache(), (1, DEFAULT_CACHE_CAP));
}

#[tokio::test]
async fn existing_ghost_does_not_rewrite_same_name() {
    let c = scenario().await;
    let id = id_of("wa", "5521988887777");
    c.enqueue(record_already_exists());
    c.enqueue(profile_with("John (WhatsApp)"));

    let ghost = c
        .users
        .ensure_client("5521988887777", "John")
        .await
        .expect("ghost ready");
    assert_eq!(ghost.user_id(), id);

    let records = c.records();
    assert_eq!(records.len(), 2, "register + profile read, no PUT");
    assert_eq!(records[0].path.rsplit('/').next(), Some("register"));
    assert_eq!(records[1].method, "GET");
    assert!(
        records[1].path.contains(&id),
        "it read the profile of another id: {}",
        records[1].path
    );
}

#[tokio::test]
async fn changed_name_is_rewritten_and_new_name_applied_once() {
    let c = scenario().await;
    let id = id_of("wa", "5511977776666");
    c.enqueue(record_already_exists());
    c.enqueue(profile_with("Old Maria (WhatsApp)"));
    c.enqueue(applied_name());
    c.enqueue(applied_name());

    c.users
        .ensure_client("5511977776666", "Maria")
        .await
        .expect("first round");
    assert_eq!(c.total(), 3, "register + profile + name");

    c.users
        .ensure_client("5511977776666", "New Maria")
        .await
        .expect("second round");
    let records = c.records();
    assert_eq!(records.len(), 4, "only the name changed, only one PUT");
    let last = &records[3];
    assert_eq!(last.method, "PUT");
    assert!(last.path.ends_with("/displayname"), "{last:?}");
    assert_eq!(
        last.body["displayname"],
        Value::from("New Maria (WhatsApp)")
    );
    assert!(last.path.contains(&id));

    c.users
        .ensure_client("5511977776666", "New Maria")
        .await
        .expect("third round");
    assert_eq!(c.total(), 4);
}

#[tokio::test]
async fn old_ghost_without_name_receives_name() {
    let c = scenario().await;
    let id = id_of("wa", "5511944443333");
    c.enqueue(record_already_exists());
    c.enqueue(profile_without_name());
    c.enqueue(applied_name());

    c.users
        .ensure_client("5511944443333", "  New Customer ")
        .await
        .expect("ghost ready");
    let records = c.records();
    assert_eq!(records.len(), 3, "register + profile + name");
    assert_eq!(records[2].method, "PUT");
    assert!(records[2].path.contains(&id));
    assert_eq!(
        records[2].body["displayname"],
        Value::from("New Customer (WhatsApp)")
    );
}

#[tokio::test]
async fn agent_uses_agent_name_and_same_cache_applies() {
    let c = scenario().await;
    let id_agent = "01912345-6789-7abc-8def-0123456789ab";
    let id = id_of("ag", id_agent);
    c.enqueue(creation_record(&id));
    c.enqueue(applied_name());

    let ghost = c
        .users
        .ensure_agent(id_agent, "Support")
        .await
        .expect("agent ghost");
    assert_eq!(ghost.user_id(), id);
    let records = c.records();
    assert_eq!(
        records[0].body["username"],
        Value::from(format!("ph_ag_{id_agent}"))
    );
    assert_eq!(records[1].body["displayname"], Value::from("Support"));

    c.enqueue(applied_name());
    c.users
        .ensure_agent(id_agent, "")
        .await
        .expect("agent without a name");
    assert_eq!(c.last().body["displayname"], Value::from(id_agent));
}

#[tokio::test]
async fn cache_respects_cap_in_real_life() {
    let c = scenario_with(2).await;
    let phones = ["5511900000001", "5511900000002", "5511900000003"];
    for phone in phones {
        let id = id_of("wa", phone);
        c.enqueue(creation_record(&id));
        c.enqueue(applied_name());
        c.users
            .ensure_client(phone, "Customer")
            .await
            .expect("ghost ready");
    }
    assert_eq!(c.total(), 6);
    assert_eq!(c.users.cache(), (2, 2), "the cache exceeded the cap");

    c.enqueue(record_already_exists());
    c.enqueue(profile_with("Customer (WhatsApp)"));
    c.users
        .ensure_client(phones[0], "Customer")
        .await
        .expect("ghost ready");
    assert_eq!(c.total(), 8, "the expired ghost should be rechecked");
    assert_eq!(c.users.cache().0, 2);

    c.users
        .ensure_client(phones[2], "Customer")
        .await
        .expect("ghost ready");
    assert_eq!(
        c.total(),
        8,
        "the ghost that stayed in the cache was re-queried"
    );
}

#[tokio::test]
async fn id_diverging_from_synapse_is_error_without_entering_cache() {
    let c = scenario().await;
    c.enqueue(creation_record("@ph_wa_other:matrix-dev.local"));

    let error = c
        .users
        .ensure_client("5511955554444", "Maria")
        .await
        .expect_err("a divergent id should fail");
    assert_eq!(error, GhostsError::DivergentUser);
    assert_eq!(c.total(), 1, "it cannot have tried to apply a name");
    assert_eq!(c.users.cache().0, 0);
}

#[tokio::test]
async fn transient_failure_propagates_without_entering_cache() {
    let c = scenario().await;
    c.enqueue(FakeResponse::error(503, json!({ "error": "unavailable" })));

    let error = c
        .users
        .ensure_client("5511933332222", "Maria")
        .await
        .expect_err("503 should fail");
    match error {
        GhostsError::Call(ref call) => {
            assert_eq!(call.classification(), Classification::Transient);
            assert!(!call.to_string().contains(CANARIO), "token leaked: {call}");
        }
        other => panic!("expected a call error: {other:?}"),
    }
    assert_eq!(c.users.cache().0, 0);
}

#[test]
fn built_ghost_does_not_show_secret_in_debug() {
    let ids = GhostIds::new("ph", "matrix-dev.local").expect("ids");
    let ghost: Ghost = ids.client("5511999999999").expect("client");
    let debug = format!("{ghost:?}");
    assert!(
        debug.contains("@ph_wa_5511999999999:matrix-dev.local"),
        "{debug}"
    );
    assert!(!debug.contains(CANARIO));
}
