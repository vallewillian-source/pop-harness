use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::mcp::{Scenario, tool_call_body};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_flows::sha256_of_source;
use poph_store::{Audience, ExternalActions, Level, NewAgent, NewOrg};
use poph_types::OrgId;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use reqwest::{Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Map, Value, json};

const TOOLSETS: &str = "[{\"id\":\"flows\",\"enabled\":true,\"writes_enabled\":true},{\"id\":\"cases\",\"enabled\":true,\"writes_enabled\":true}]";
const EXTERNAL_ISSUER: &str = "https://auth.example.test";
const EXTERNAL_AUDIENCE: &str = "pop-harness";
const FLOW_SCOPE: &str = "popflow:editor";

const SCRIPT_V1: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule, reschedule or cancel a technical visit.",
        not_when = "They only want to know the price or deadline, without asking for a visit.",
        examples = ["I wanted to schedule a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "collect",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
        field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirm", "Complete data", requires = ["address", "period"], goes_to = "confirmation"),
        action("withdraw", "Client gave up", goes_to = end("withdrawal", result = "Client gave up")),
    ],
)

step(
    id = "confirmation",
    name = "Confirm visit",
    instruction = "Repeat the agreed address and period and ask the client to confirm.",
    actions = [
        action("ok", "Visit arranged", goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

const SCRIPT_V2: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule, reschedule or cancel a technical visit.",
        not_when = "They only want to know the price or deadline, without asking for a visit.",
        examples = ["I wanted to schedule a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "collect",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
        field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirm", "Complete data", requires = ["address", "period"], goes_to = "confirmation"),
        action("withdraw", "Client gave up", goes_to = end("withdrawal", result = "Client gave up")),
    ],
)

step(
    id = "confirmation",
    name = "Confirm visit",
    instruction = "Confirm the address and the period and ask whether the client is on site.",
    actions = [
        action("ok", "Visit arranged", goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

const SCRIPT_ONE_LINE: &str = r#"flow(id = "schedule_visit", name = "Schedule visit", description = "Schedules a technical visit at the client address.", start = "collect", trigger = trigger(when = "The client wants to schedule, reschedule or cancel a technical visit.", not_when = "They only want to know the price or deadline, without asking for a visit.", examples = ["I wanted to schedule a visit", "can you come here tomorrow?"]))
step(id = "collect", name = "Collect data", instruction = "Ask for the address and the preferred period. One question at a time.", fields = [field("address", "Full address", kind = "text", required = True), field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True)], actions = [action("confirm", "Complete data", requires = ["address", "period"], goes_to = "confirmation"), action("withdraw", "Client gave up", goes_to = end("withdrawal", result = "Client gave up"))])
step(id = "confirmation", name = "Confirm visit", instruction = "Repeat the agreed address and period and ask the client to confirm.", actions = [action("ok", "Visit arranged", goes_to = end("completed", result = "Visit scheduled"))])
"#;

const CASE_SCRIPT: &str = r#"flow(
    id = "visit_case",
    name = "Visit case",
    start = "collect",
    trigger = trigger(
        when = "The attendant handles a visit request inside a case.",
        not_when = "The client only asks for information.",
        examples = ["I need a visit"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    actors = ["attendant"],
    fields = [field("address", "Address", kind = "text", required = True)],
    actions = [
        action("register", "Register", actor = "attendant", requires = ["address"], goes_to = "review"),
    ],
)

step(
    id = "review",
    name = "Review",
    actors = ["attendant"],
    actions = [
        action("finish", "Finish", actor = "attendant", goes_to = end("done", result = "Visit registered")),
    ],
)
"#;

const SIMULATION_SCRIPT: &str = r#"flow(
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
    actions = [
        action(
            "go",
            "Go",
            requires = ["name"],
            goes_to = "check",
            effects = [message_to_customer("Ready for {ask.name} in {case.id}.")],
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

const PUB_SCRIPT: &str = r#"flow(
    id = "delivery_notice",
    name = "Delivery notice",
    start = "confirm",
    trigger = trigger(
        when = "The client wants to confirm a delivery time.",
        not_when = "The client wants to reschedule a delivery.",
        examples = ["what time does it arrive?"],
    ),
)

step(
    id = "confirm",
    name = "Confirm",
    instruction = "Confirm the expected time with the client.",
    actions = [
        action("ok", "Confirmed", goes_to = end("confirmed", result = "Delivery confirmed")),
    ],
)
"#;

async fn call(
    scenario: &Scenario,
    token: &str,
    id: i64,
    name: &str,
    args: Value,
) -> (StatusCode, Value) {
    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(token),
            None,
            Some(tool_call_body(id, name, args)),
            None,
        )
        .await;
    let status = response.status();
    let body: Value = response.json().await.expect("MCP JSON response");
    (status, body)
}

fn result(body: &Value) -> &Value {
    body.get("result").unwrap_or(&Value::Null)
}

fn is_error(body: &Value) -> bool {
    result(body)
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn text_of(body: &Value) -> String {
    result(body)
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn structured(body: &Value) -> Value {
    let value = result(body)
        .get("structuredContent")
        .cloned()
        .unwrap_or(Value::Null);
    assert!(!value.is_null(), "structured content missing: {body}");
    value
}

async fn ok(
    scenario: &Scenario,
    token: &str,
    id: i64,
    name: &str,
    arguments: Value,
) -> (Value, String) {
    let (status, body) = call(scenario, token, id, name, arguments).await;
    assert_eq!(status, StatusCode::OK, "MCP status: {body}");
    assert!(!is_error(&body), "tool error: {}", text_of(&body));
    (structured(&body), text_of(&body))
}

fn args(pairs: &[(&str, Value)]) -> Value {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    Value::Object(map)
}

async fn list_tools(scenario: &Scenario, token: &str) -> Vec<Value> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {
                    "name": "raw-test-client",
                    "version": "2.0.0"
                },
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        }
    });
    let response = scenario
        .raw_mcp(Method::POST, Some(token), None, Some(body), None)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("tools/list JSON");
    result(&body)
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn tool_by_name<'a>(tools: &'a [Value], name: &str) -> &'a Value {
    tools
        .iter()
        .find(|tool| tool["name"] == json!(name))
        .unwrap_or_else(|| panic!("tool {name} listed"))
}

async fn seeded_org(scenario: &Scenario, label: &str) -> OrgId {
    let org = scenario.org(label);
    scenario.enable_org(org, true, TOOLSETS, ExternalActions::Off);
    org
}

fn write_key(scenario: &Scenario, org: OrgId, label: &str) -> String {
    scenario.token(Some(org), label, Some(Level::Write), Audience::Mcp)
}

struct Signer {
    key: EncodingKey,
    kid: String,
    public: String,
}

impl Signer {
    fn new(kid: &str) -> Self {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).expect("keypair");
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519");
        Self {
            key: EncodingKey::from_ed_der(document.as_ref()),
            kid: kid.to_owned(),
            public: URL_SAFE_NO_PAD.encode(pair.public_key().as_ref()),
        }
    }

    fn jwks_document(&self) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "keys": [{
                "kty": "OKP",
                "crv": "Ed25519",
                "alg": "EdDSA",
                "kid": self.kid,
                "x": self.public,
            }]
        }))
        .expect("jwks")
    }

    fn flow_credential(&self, tenant: &str) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": EXTERNAL_ISSUER,
            "aud": ["pop-flow", EXTERNAL_AUDIENCE],
            "sub": "usr_mcp10",
            "org_id": tenant,
            "roles": ["admin"],
            "scope": [FLOW_SCOPE],
            "amr": ["pwd"],
            "jti": "jti_01",
            "sid": "sid_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 320,
        });
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

#[tokio::test]
async fn flow_lifecycle_and_case_stages_through_mcp() {
    let scenario = Scenario::spawn("lifecycle", None, |_, _| {}).await;
    let org = seeded_org(&scenario, "mcp10-life").await;
    let token = write_key(&scenario, org, "writer");
    let org_text = org.to_string();
    let mut seq = 10_i64;
    let mut next_id = move || {
        seq += 1;
        seq
    };

    let (validated, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_validate",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    assert_eq!(validated["valid"], json!(true), "{validated}");

    let (formatted, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_format",
        args(&[
            ("org_id", json!(org_text)),
            ("source", json!(SCRIPT_ONE_LINE)),
        ]),
    )
    .await;
    assert_eq!(formatted["source"], json!(SCRIPT_V1), "{formatted}");

    let (projected, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_authoring_project",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    assert_eq!(projected["status"], json!("valid"), "{projected}");
    assert_eq!(projected["source"], json!(SCRIPT_V1));

    let (lowered, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_authoring_lower",
        args(&[
            ("org_id", json!(org_text)),
            ("source", json!(SCRIPT_V1)),
            ("digest", json!(sha256_of_source(SCRIPT_V1))),
            (
                "edits",
                json!([{"op": "set", "path": "steps[0].nonsense", "value": "x"}]),
            ),
        ]),
    )
    .await;
    assert_eq!(lowered["source"], json!(SCRIPT_V1), "{lowered}");

    let (simulated, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_simulate",
        args(&[
            ("org_id", json!(org_text)),
            ("source", json!(SIMULATION_SCRIPT)),
            ("digest", json!(sha256_of_source(SIMULATION_SCRIPT))),
            (
                "actions",
                json!([{"action": "go", "actor": "agent", "fields": {"name": "Ana"}}]),
            ),
        ]),
    )
    .await;
    assert_eq!(simulated["status"], json!("completed"), "{simulated}");
    assert_eq!(simulated["visited"], json!(["ask", "check", "accepted"]));
    assert_eq!(
        simulated["digest"],
        json!(sha256_of_source(SIMULATION_SCRIPT))
    );

    let (created, created_text) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_create",
        args(&[
            ("org_id", json!(org_text)),
            ("source", json!(SCRIPT_V1)),
            ("publish", json!(false)),
        ]),
    )
    .await;
    let flow_id = created["id"].as_str().expect("flow id").to_owned();
    let version = created["version"].as_u64().expect("flow version");
    assert!(created["revision"].is_null(), "{created}");
    assert!(
        created_text.contains("<untrusted-data"),
        "draft fenced: {created_text}"
    );

    let (fetched, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_get",
        args(&[("org_id", json!(org_text)), ("flow_id", json!(flow_id))]),
    )
    .await;
    assert_eq!(fetched["draft_source"], json!(SCRIPT_V1), "{fetched}");
    assert!(fetched["revision"].is_null());

    let (updated, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_update",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("if_match", json!(version.to_string())),
            ("source", json!(SCRIPT_V2)),
        ]),
    )
    .await;
    let version = updated["version"].as_u64().expect("updated version");
    assert_eq!(updated["draft_source"], json!(SCRIPT_V2));

    let (published, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_publish",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("if_match", json!(version.to_string())),
        ]),
    )
    .await;
    assert_eq!(published["revision"]["number"], json!(1), "{published}");
    let version = published["version"].as_u64().expect("published version");

    let (published_again, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_publish",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("if_match", json!(version.to_string())),
        ]),
    )
    .await;
    assert_eq!(
        published_again["revision"]["number"],
        json!(2),
        "{published_again}"
    );

    let (revisions, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_revisions_list",
        args(&[("org_id", json!(org_text)), ("flow_id", json!(flow_id))]),
    )
    .await;
    assert_eq!(revisions["items"].as_array().map(Vec::len), Some(2));

    let (revision, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_revision_get",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("number", json!("1")),
        ]),
    )
    .await;
    assert_eq!(revision["source"], json!(SCRIPT_V2), "{revision}");

    let (diff, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_diff",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("from", json!("1")),
            ("to", json!("2")),
        ]),
    )
    .await;
    assert_eq!(diff["from"]["revision"], json!(1), "{diff}");
    assert_eq!(diff["to"]["revision"], json!(2));

    let (preview, preview_text) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_preview",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("step", json!("collect")),
        ]),
    )
    .await;
    assert!(
        preview["prompt"].as_str().is_some_and(|p| !p.is_empty()),
        "{preview}"
    );
    assert!(preview_text.contains("<untrusted-data"), "{preview_text}");

    let operation_id = uuid::Uuid::now_v7().to_string();
    let (receipt, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_publication_create",
        args(&[
            ("org_id", json!(org_text)),
            ("operation_id", json!(operation_id)),
            ("digest", json!(sha256_of_source(PUB_SCRIPT))),
            ("source", json!(PUB_SCRIPT)),
            ("create", json!(true)),
            ("slug", json!("delivery_notice")),
        ]),
    )
    .await;
    assert_eq!(
        receipt["digest"],
        json!(sha256_of_source(PUB_SCRIPT)),
        "{receipt}"
    );

    let (receipt_read, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_publication_get",
        args(&[
            ("org_id", json!(org_text)),
            ("operation_id", json!(operation_id)),
        ]),
    )
    .await;
    assert_eq!(
        receipt_read["digest"],
        json!(sha256_of_source(PUB_SCRIPT)),
        "{receipt_read}"
    );

    let pub_flow_id = receipt["flow"]["id"]
        .as_str()
        .or_else(|| receipt["flow_id"].as_str())
        .expect("publication flow id")
        .to_owned();
    let (pub_flow, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_get",
        args(&[("org_id", json!(org_text)), ("flow_id", json!(pub_flow_id))]),
    )
    .await;
    let pub_version = pub_flow["version"]
        .as_u64()
        .expect("publication flow version");
    let (inactive, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_publication_status_set",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(pub_flow_id)),
            ("if_match", json!(pub_version.to_string())),
            ("status", json!("inactive")),
        ]),
    )
    .await;
    assert_eq!(inactive["status"], json!("inactive"), "{inactive}");

    let (listed, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flows_list",
        args(&[("org_id", json!(org_text))]),
    )
    .await;
    let listed_ids: Vec<String> = listed["items"]
        .as_array()
        .expect("flow items")
        .iter()
        .filter_map(|item| item["id"].as_str().map(str::to_owned))
        .collect();
    assert!(listed_ids.contains(&flow_id), "{listed_ids:?}");
    assert!(listed_ids.contains(&pub_flow_id), "{listed_ids:?}");

    let (deleted, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_delete",
        args(&[("org_id", json!(org_text)), ("flow_id", json!(pub_flow_id))]),
    )
    .await;
    assert_eq!(deleted["deleted"], json!(true), "{deleted}");

    let agent = scenario
        .store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Visit agent".to_owned(),
                slug: "visit-agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("seed agent");
    let (case_flow_created, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_create",
        args(&[
            ("org_id", json!(org_text)),
            ("source", json!(CASE_SCRIPT)),
            ("publish", json!(true)),
        ]),
    )
    .await;
    let case_flow_id = case_flow_created["id"]
        .as_str()
        .expect("case flow id")
        .to_owned();
    let case_flow_uuid: poph_types::FlowId = case_flow_id.parse().expect("case flow uuid");
    scenario
        .store
        .flows()
        .release(org, agent.id, case_flow_uuid)
        .expect("release flow to agent");
    let conversation = scenario
        .store
        .conversations()
        .create(
            org,
            poph_store::NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("customer-sentinel-peer".to_owned()),
                target_department: None,
            },
        )
        .expect("seed conversation");
    let case_id = scenario
        .store
        .cases()
        .by_conversation(org, conversation.id)
        .expect("read case by conversation")
        .expect("conversation has a case")
        .id;
    let case_text = case_id.to_string();

    let (cases, cases_text) = ok(
        &scenario,
        &token,
        next_id(),
        "cases_list",
        args(&[("org_id", json!(org_text))]),
    )
    .await;
    assert!(
        cases["items"]
            .as_array()
            .expect("case items")
            .iter()
            .any(|item| item["id"] == json!(case_text)),
        "{cases}"
    );
    assert!(
        cases_text.contains("<untrusted-data"),
        "peer fenced: {cases_text}"
    );

    let (case_before, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_get",
        args(&[("org_id", json!(org_text)), ("case_id", json!(case_text))]),
    )
    .await;
    let case_version = case_before["version"].as_u64().expect("case version");

    let (started, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_flow_start",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("if_match", json!(case_version.to_string())),
            ("flow_id", json!(case_flow_id)),
            ("idempotency_key", json!("mcp10-start-1")),
        ]),
    )
    .await;
    let run_id = started["id"].as_str().expect("run id").to_owned();
    let run_version = started["version"].as_u64().expect("run version");
    assert_eq!(started["status"], json!("active"), "{started}");

    let (acted, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_action_apply",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("run_id", json!(run_id)),
            ("if_match", json!(run_version.to_string())),
            ("action", json!("register")),
            ("fields", json!({"address": "123 Flowers Street SENTINEL"})),
            ("idempotency_key", json!("mcp10-action-1")),
        ]),
    )
    .await;
    let run_version = acted["version"].as_u64().expect("acted version");
    assert_eq!(acted["current_node"], json!("review"), "{acted}");

    let (case_after_action, case_text_block) = ok(
        &scenario,
        &token,
        next_id(),
        "case_get",
        args(&[("org_id", json!(org_text)), ("case_id", json!(case_text))]),
    )
    .await;
    let steps = case_after_action["executions"][0]["steps"]
        .as_array()
        .expect("execution steps");
    assert!(
        steps
            .iter()
            .any(|step| step["data"]["address"] == json!("123 Flowers Street SENTINEL")),
        "{case_after_action}"
    );
    assert!(
        case_text_block.contains("<untrusted-data"),
        "case data fenced: {case_text_block}"
    );

    let (finished, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_action_apply",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("run_id", json!(run_id)),
            ("if_match", json!(run_version.to_string())),
            ("action", json!("finish")),
            ("idempotency_key", json!("mcp10-action-2")),
        ]),
    )
    .await;
    assert_eq!(finished["status"], json!("completed"), "{finished}");

    let (case_now, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_get",
        args(&[("org_id", json!(org_text)), ("case_id", json!(case_text))]),
    )
    .await;
    let case_version = case_now["version"].as_u64().expect("case version again");

    let (started_second, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_flow_start",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("if_match", json!(case_version.to_string())),
            ("flow_id", json!(case_flow_id)),
            ("idempotency_key", json!("mcp10-start-2")),
        ]),
    )
    .await;
    let second_run = started_second["id"]
        .as_str()
        .expect("second run")
        .to_owned();
    let second_version = started_second["version"].as_u64().expect("second version");

    let (abandoned, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_flow_abandon",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("run_id", json!(second_run)),
            ("if_match", json!(second_version.to_string())),
            ("reason", json!("attendant stopped here")),
            ("idempotency_key", json!("mcp10-abandon-1")),
        ]),
    )
    .await;
    assert_eq!(abandoned["status"], json!("abandoned"), "{abandoned}");

    let (events, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_events_list",
        args(&[("org_id", json!(org_text)), ("case_id", json!(case_text))]),
    )
    .await;
    assert!(
        events["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty()),
        "{events}"
    );

    let (runs, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_runs_list",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(case_flow_id)),
        ]),
    )
    .await;
    assert!(
        runs["items"]
            .as_array()
            .expect("run items")
            .iter()
            .any(|item| item["id"] == json!(run_id)),
        "{runs}"
    );

    let (run_detail, _) = ok(
        &scenario,
        &token,
        next_id(),
        "flow_run_get",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(case_flow_id)),
            ("run_id", json!(run_id)),
        ]),
    )
    .await;
    assert_eq!(run_detail["run"]["id"], json!(run_id), "{run_detail}");

    let (case_final, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_get",
        args(&[("org_id", json!(org_text)), ("case_id", json!(case_text))]),
    )
    .await;
    let case_version = case_final["version"].as_u64().expect("final case version");
    let (closed, _) = ok(
        &scenario,
        &token,
        next_id(),
        "case_close",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(case_text)),
            ("if_match", json!(case_version.to_string())),
        ]),
    )
    .await;
    assert_eq!(closed["status"], json!("closed"), "{closed}");
}

#[tokio::test]
async fn read_level_key_denied_on_writes_and_pure_tools_are_read_only() {
    let scenario = Scenario::spawn("levels", None, |_, _| {}).await;
    let org = seeded_org(&scenario, "mcp10-levels").await;
    let org_text = org.to_string();
    let read_key = scenario.token(Some(org), "reader", Some(Level::Read), Audience::Mcp);
    let write_key_token = write_key(&scenario, org, "writer");

    let read_tools = list_tools(&scenario, &read_key).await;
    let read_names: Vec<String> = read_tools
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect();
    for expected in [
        "flows_list",
        "flow_get",
        "flow_preview",
        "flow_publication_get",
        "flow_runs_list",
        "flow_run_get",
        "cases_list",
        "case_get",
        "case_events_list",
    ] {
        assert!(read_names.contains(&expected.to_owned()), "{expected}");
    }
    for denied in [
        "flow_validate",
        "flow_format",
        "flow_simulate",
        "flow_authoring_project",
        "flow_authoring_lower",
        "flow_create",
        "flow_update",
        "flow_delete",
        "flow_publish",
        "flow_publication_create",
        "flow_publication_status_set",
        "case_flow_start",
        "case_action_apply",
        "case_flow_abandon",
        "case_close",
    ] {
        assert!(!read_names.contains(&denied.to_owned()), "{denied}");
    }

    let write_tools = list_tools(&scenario, &write_key_token).await;
    let write_names: Vec<String> = write_tools
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect();
    for expected in [
        "flow_create",
        "flow_delete",
        "case_flow_abandon",
        "case_close",
    ] {
        assert!(write_names.contains(&expected.to_owned()), "{expected}");
    }
    assert_eq!(
        tool_by_name(&write_tools, "flow_validate")["annotations"]["readOnlyHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "flow_validate")["annotations"]["idempotentHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "flow_simulate")["annotations"]["readOnlyHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "flow_delete")["annotations"]["destructiveHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "case_close")["annotations"]["destructiveHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "case_flow_abandon")["annotations"]["destructiveHint"],
        json!(true)
    );
    assert_eq!(
        tool_by_name(&write_tools, "flow_publish")["annotations"]["readOnlyHint"],
        json!(false)
    );

    let (status, body) = call(
        &scenario,
        &read_key,
        71,
        "flow_create",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = call(
        &scenario,
        &read_key,
        70,
        "flow_validate",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = call(
        &scenario,
        &read_key,
        72,
        "case_close",
        args(&[
            ("org_id", json!(org_text)),
            ("case_id", json!(uuid::Uuid::now_v7().to_string())),
            ("if_match", json!("1")),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (created, _) = ok(
        &scenario,
        &write_key_token,
        73,
        "flow_create",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    let flow_id = created["id"].as_str().expect("flow id").to_owned();

    let (concise, _) = ok(
        &scenario,
        &read_key,
        74,
        "flow_get",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(flow_id)),
            ("response_format", json!("concise")),
        ]),
    )
    .await;
    assert!(concise.get("draft_source").is_none(), "{concise}");
    assert_eq!(concise["id"], json!(flow_id));

    let (status, body) = call(
        &scenario,
        &write_key_token,
        75,
        "flow_validate",
        args(&[("org_id", json!(org_text)), ("source", json!(""))]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(is_error(&body), "{body}");
    assert!(text_of(&body).contains("source"), "{}", text_of(&body));

    let (status, body) = call(
        &scenario,
        &write_key_token,
        76,
        "flow_get",
        args(&[
            ("org_id", json!(org_text)),
            ("flow_id", json!(uuid::Uuid::now_v7().to_string())),
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(is_error(&body), "{body}");
    assert!(!text_of(&body).is_empty(), "{body}");
}

#[tokio::test]
async fn flow_credential_identity_follows_rest_allow_list() {
    let signer = Signer::new("key-1");
    let jwks_bytes = signer.jwks_document();
    let scenario = Scenario::spawn("flow-cred", None, move |config, folder| {
        std::fs::write(folder.join("jwks.json"), &jwks_bytes).expect("jwks file");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = ExternalAuthConfig {
            issuer: EXTERNAL_ISSUER.to_owned(),
            audience: EXTERNAL_AUDIENCE.to_owned(),
            jwks_file: Some(folder.join("jwks.json")),
            platform_scopes: BTreeSet::from([FLOW_SCOPE.to_owned()]),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("admin".to_owned(), AuthLevel::Admin),
                ("viewer".to_owned(), AuthLevel::Read),
            ]),
            ..ExternalAuthConfig::default()
        };
    })
    .await;
    let org = scenario
        .store
        .orgs()
        .create_with_external_tenant(
            NewOrg {
                name: "Flow tenant org".to_owned(),
                slug: "mcp10-tenant".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some("tenant-mcp10".to_owned()),
        )
        .expect("tenant org")
        .id;
    scenario.enable_org(org, true, TOOLSETS, ExternalActions::Off);
    let credential = signer.flow_credential("tenant-mcp10");
    let org_text = org.to_string();

    let (listed, _) = ok(
        &scenario,
        &credential,
        81,
        "flows_list",
        args(&[("org_id", json!(org_text))]),
    )
    .await;
    assert!(listed["items"].is_array(), "{listed}");

    let (formatted, _) = ok(
        &scenario,
        &credential,
        82,
        "flow_format",
        args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
    )
    .await;
    assert_eq!(formatted["source"], json!(SCRIPT_V1), "{formatted}");

    for (id, name, arguments) in [
        (
            87_i64,
            "flow_validate",
            args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
        ),
        (
            83,
            "flow_create",
            args(&[("org_id", json!(org_text)), ("source", json!(SCRIPT_V1))]),
        ),
        (
            84,
            "flow_delete",
            args(&[
                ("org_id", json!(org_text)),
                ("flow_id", json!(uuid::Uuid::now_v7().to_string())),
            ]),
        ),
        (85, "cases_list", args(&[("org_id", json!(org_text))])),
        (
            86,
            "case_close",
            args(&[
                ("org_id", json!(org_text)),
                ("case_id", json!(uuid::Uuid::now_v7().to_string())),
                ("if_match", json!("1")),
            ]),
        ),
    ] {
        let (status, body) = call(&scenario, &credential, id, name, arguments).await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
        assert!(is_error(&body), "{name}: {body}");
        assert!(
            text_of(&body).contains("flow credential"),
            "{name}: {}",
            text_of(&body)
        );
    }
}
