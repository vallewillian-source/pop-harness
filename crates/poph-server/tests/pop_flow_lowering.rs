use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_flows::authoring::project;
use poph_flows::{Limits, compile, sha256_of_source};
use poph_server::ServerState;
use poph_store::Store;
use poph_types::HarnessConfig;
use poph_types::config::GlobalTokenConfig;
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_pf05-global";

const SCRIPT: &str = r#"# Kept comment above the flow.
flow(
    id = "schedule_visit",
    name = "Schedule a visit",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to schedule a visit.",
        not_when = "The customer only wants the price.",
        examples = ["I want to schedule a visit"],
    ),
)

# Kept comment above the step.
step(
    id = "collect",
    name = "Collect the details",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
    ],
    actions = [
        action("confirm", "Details complete", requires = ["address"], goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    _directory: PathBuf,
    store: Arc<Store>,
    _shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-pf05-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7483;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            _directory: directory,
            store,
            _shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
        let started_at = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started_at.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("the server did not start: {other:?}"),
            }
        }
    }

    fn store(&self) -> &Store {
        &self.store
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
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
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn create_org(&self, name: &str, slug: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                "/admin/v1/orgs",
                Some(TOKEN_GLOBAL),
                Some(json!({ "name": name, "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    async fn create_token(&self, org_id: &str, label: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                Some(TOKEN_GLOBAL),
                Some(json!({ "label": label })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }
}

fn lower_path(org_id: &str) -> String {
    format!("/admin/v1/orgs/{org_id}/flows/authoring/lower")
}

fn document(source: &str) -> Value {
    let compiled = compile(source, &Limits::default());
    serde_json::to_value(compiled.ir.expect("the fixture compiles")).expect("IR JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fresh_document_lowers_to_canonical_source_with_semantic_equality() {
    let scenario = Scenario::new("fresh").await;
    let org = scenario
        .create_org("Lowering Fresh", "lowering-fresh")
        .await;
    let token = scenario.create_token(&org, "lowering").await;

    let (status, body) = scenario
        .ask(
            Method::POST,
            &lower_path(&org),
            Some(&token),
            Some(json!({ "document": document(SCRIPT) })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], 1);
    assert_eq!(body["status"], "valid");
    assert!(body["base_digest"].is_null());
    assert_eq!(body["ir"]["flow"]["id"], "schedule_visit");
    assert_eq!(body["semantic_equality"]["equal"], true);
    let source = body["source"].as_str().expect("source");
    assert_eq!(body["digest"], sha256_of_source(source));
    let reparsed = project(source, &Limits::default());
    assert_eq!(
        reparsed.status,
        poph_flows::authoring::ProjectionStatus::Valid
    );
    assert!(
        body["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .any(|span| span["path"] == "steps[0].actions[0].goes_to")
    );
    assert!(
        scenario
            .store()
            .flows()
            .list(
                org.parse().expect("org id"),
                &poph_store::FlowFilter { status: None },
                poph_store::Page::with_limit(10)
            )
            .expect("list")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_source_edit_preserves_bytes_outside_the_target_and_the_comments() {
    let scenario = Scenario::new("kept").await;
    let org = scenario.create_org("Lowering Kept", "lowering-kept").await;
    let token = scenario.create_token(&org, "lowering").await;
    let projection = project(SCRIPT, &Limits::default());
    let span = projection
        .spans
        .iter()
        .find(|span| span.path == "steps[0].name")
        .expect("name span");
    let request = json!({
        "source": SCRIPT,
        "digest": sha256_of_source(SCRIPT),
        "edits": [{
            "op": "set",
            "path": "steps[0].name",
            "value": "Collect everything"
        }]
    });
    let (status, body) = scenario
        .ask(Method::POST, &lower_path(&org), Some(&token), Some(request))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "valid");
    assert_eq!(body["semantic_equality"]["equal"], true);
    assert_eq!(body["applied"], json!(["steps[0].name"]));
    let source = body["source"].as_str().expect("source");
    assert_eq!(
        &source[..span.start as usize],
        &SCRIPT[..span.start as usize]
    );
    let replacement = "\"Collect everything\"";
    assert_eq!(
        &source[span.start as usize + replacement.len()..],
        &SCRIPT[span.end as usize..]
    );
    assert!(source.contains("# Kept comment above the flow."));
    assert!(source.contains("# Kept comment above the step."));
    assert_eq!(body["digest"], sha256_of_source(source));
    assert_eq!(body["base_digest"], sha256_of_source(SCRIPT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stale_digest_is_a_conflict_and_keeps_the_source() {
    let scenario = Scenario::new("stale").await;
    let org = scenario
        .create_org("Lowering Stale", "lowering-stale")
        .await;
    let token = scenario.create_token(&org, "lowering").await;
    let request = json!({
        "source": SCRIPT,
        "digest": "0".repeat(64),
        "edits": [{ "op": "set", "path": "steps[0].name", "value": "Changed" }]
    });
    let (status, body) = scenario
        .ask(Method::POST, &lower_path(&org), Some(&token), Some(request))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "base_digest_mismatch");
    assert_eq!(body["details"]["current_digest"], sha256_of_source(SCRIPT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_schema_unknown_field_and_invalid_documents_are_bad_requests() {
    let scenario = Scenario::new("schema").await;
    let org = scenario
        .create_org("Lowering Schema", "lowering-schema")
        .await;
    let token = scenario.create_token(&org, "lowering").await;

    let mut unsupported = document(SCRIPT);
    unsupported["schema_version"] = json!(99);
    let (status, body) = scenario
        .ask(
            Method::POST,
            &lower_path(&org),
            Some(&token),
            Some(json!({ "document": unsupported })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "unsupported_schema");

    let (status, body) = scenario
        .ask(
            Method::POST,
            &lower_path(&org),
            Some(&token),
            Some(json!({ "document": document(SCRIPT), "unknown": true })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "invalid_request");

    let (status, body) = scenario
        .ask(
            Method::POST,
            &lower_path(&org),
            Some(&token),
            Some(json!({ "document": { "schema_version": 1 } })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "invalid_document");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn incomplete_edit_returns_the_working_source_and_path_bound_diagnostics() {
    let scenario = Scenario::new("incomplete").await;
    let org = scenario
        .create_org("Lowering Incomplete", "lowering-incomplete")
        .await;
    let token = scenario.create_token(&org, "lowering").await;
    let request = json!({
        "source": SCRIPT,
        "digest": sha256_of_source(SCRIPT),
        "edits": [{ "op": "remove", "path": "steps[0]" }]
    });
    let (status, body) = scenario
        .ask(Method::POST, &lower_path(&org), Some(&token), Some(request))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "invalid");
    assert!(body["ir"].is_null());
    let source = body["source"].as_str().expect("working source");
    assert_ne!(source, SCRIPT);
    assert!(!source.contains("step("));
    assert_eq!(body["digest"], sha256_of_source(source));
    let start = body["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .find(|diagnostic| diagnostic["code"] == "FLX15")
        .expect("FLX15");
    assert_eq!(start["path"], "flow.start");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unknown_path_is_recoverable_and_returns_the_base_source() {
    let scenario = Scenario::new("unknown").await;
    let org = scenario
        .create_org("Lowering Unknown", "lowering-unknown")
        .await;
    let token = scenario.create_token(&org, "lowering").await;
    let request = json!({
        "source": SCRIPT,
        "digest": sha256_of_source(SCRIPT),
        "edits": [{ "op": "set", "path": "steps[0].nonsense", "value": "x" }]
    });
    let (status, body) = scenario
        .ask(Method::POST, &lower_path(&org), Some(&token), Some(request))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "rejected");
    assert_eq!(body["source"], SCRIPT);
    assert_eq!(body["digest"], sha256_of_source(SCRIPT));
    assert_eq!(body["issues"][0]["code"], "unknown_path");
    assert_eq!(body["issues"][0]["edit"], 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lower_requires_a_token_and_the_matching_org() {
    let scenario = Scenario::new("auth").await;
    let first = scenario
        .create_org("Lowering First", "lowering-first")
        .await;
    let second = scenario
        .create_org("Lowering Second", "lowering-second")
        .await;
    let token = scenario.create_token(&first, "lowering").await;
    let body = json!({ "document": document(SCRIPT) });

    let (status, _) = scenario
        .ask(Method::POST, &lower_path(&first), None, Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = scenario
        .ask(Method::POST, &lower_path(&second), Some(&token), Some(body))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openapi_publishes_the_lowering_contract() {
    let scenario = Scenario::new("openapi").await;
    let (status, body) = scenario
        .ask(Method::GET, "/admin/v1/openapi.json", None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let operation = &body["paths"]["/admin/v1/orgs/{org_id}/flows/authoring/lower"]["post"];
    assert_eq!(operation["operationId"], "flows_authoring_lower");
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/FlowLoweringData"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/FlowLowering"
    );
    assert_eq!(
        operation["responses"]["409"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ErrorResponse"
    );
    let schema = &body["components"]["schemas"]["FlowLowering"];
    for field in [
        "version",
        "status",
        "base_digest",
        "digest",
        "source",
        "ir",
        "anchors",
        "spans",
        "diagnostics",
        "issues",
        "applied",
        "semantic_equality",
        "stop",
    ] {
        assert!(
            schema["properties"][field].is_object(),
            "FlowLowering has no `{field}`: {schema}"
        );
    }
}
