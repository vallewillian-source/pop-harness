use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_flows::sha256_of_source;
use poph_server::ServerState;
use poph_store::{
    DocumentReason, DocumentStatus, DocumentTemplateDraft, FlowFilter, NewAgent, NewLibraryFile,
    Page, Store,
};
use poph_types::HarnessConfig;
use poph_types::OrgId;
use poph_types::config::GlobalTokenConfig;
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_pf01-global";

const SCRIPT: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule a visit",
    start = "collect",
    trigger = trigger(
        when = "The customer wants to schedule a visit.",
        not_when = "The customer only wants the price.",
        examples = ["I want to schedule a visit"],
    ),
)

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

const BROKEN: &str = r#"flow(
    id = "broken",
    name = "Broken",
    start = "opening",
    trigger = trigger(
        when = "The customer wants help.",
        not_when = "The customer does not want help.",
        examples = ["help"],
    ),
)

step(
    id = "opening",
    name = "Opening",
    actions = [action("next", "Next", goes_to = "missing")],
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
            "poph-server-pf01-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7482;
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

    fn create_document(
        &self,
        org: &str,
        name: &str,
        mime: &str,
        status: DocumentStatus,
        reason: Option<DocumentReason>,
        fields_json: &str,
    ) -> String {
        let org_id: OrgId = org.parse().expect("org id");
        let agent = self
            .store
            .agents()
            .create(
                org_id,
                NewAgent {
                    name: "Document agent".to_owned(),
                    slug: format!("doc_{}", uuid::Uuid::now_v7().simple()),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent");
        let file = self
            .store
            .library()
            .create(
                org_id,
                NewLibraryFile {
                    agent_id: agent.id,
                    name: name.to_owned(),
                    description: String::new(),
                    mime: mime.to_owned(),
                    size_bytes: 1024,
                    sha256: DOCUMENT_SHA.to_owned(),
                    blob_path: format!("orgs/{org_id}/files/{DOCUMENT_SHA}"),
                },
            )
            .expect("creates the file");
        self.store
            .document_templates()
            .save(
                org_id,
                file.id,
                0,
                DocumentTemplateDraft {
                    status,
                    reason,
                    signed: false,
                    pages_json: json!([{ "number": 1, "width": 595.0, "height": 842.0 }])
                        .to_string(),
                    fields_json: fields_json.to_owned(),
                    updated_by: "tester".to_owned(),
                },
            )
            .expect("saves the template");
        file.id.to_string()
    }

    fn save_fields(&self, org: &str, file: &str, expected: u64, fields_json: &str) {
        let org_id: OrgId = org.parse().expect("org id");
        let file_id = file.parse().expect("file id");
        self.store
            .document_templates()
            .save(
                org_id,
                file_id,
                expected,
                DocumentTemplateDraft {
                    status: DocumentStatus::Ready,
                    reason: None,
                    signed: false,
                    pages_json: json!([{ "number": 1, "width": 595.0, "height": 842.0 }])
                        .to_string(),
                    fields_json: fields_json.to_owned(),
                    updated_by: "tester".to_owned(),
                },
            )
            .expect("saves the fields");
    }
}

const DOCUMENT_SHA: &str = "0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6";

fn fields(keys: &[&str]) -> String {
    let entries: Vec<Value> = keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            json!({
                "key": key,
                "label": format!("Field {key}"),
                "type": "text",
                "page": 1,
                "x": 0.1,
                "y": 0.1 + 0.1 * index as f64,
                "w": 0.4,
                "h": 0.03
            })
        })
        .collect();
    Value::Array(entries).to_string()
}

fn document_script(id: &str, document: &str, values: &[&str]) -> String {
    let block = if values.is_empty() {
        "values = [],".to_owned()
    } else {
        format!("values = [\n        {}\n    ],", values.join(",\n        "))
    };
    format!(
        r#"flow(
    id = "{id}",
    name = "Send proposal",
    start = "collect",
    trigger = trigger(
        when = "The customer wants the proposal.",
        not_when = "The customer only wants the price.",
        examples = ["send me the proposal"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    instruction = "Ask for the address.",
    fields = [
        field("address", "Address", kind = "text", required = True),
    ],
    actions = [
        action("next", "Next", requires = ["address"], goes_to = "send_proposal"),
    ],
)

send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "{document}",
    {block}
    goes_to = end("completed", result = "Proposal sent"),
)
"#
    )
}

fn project_path(org_id: &str) -> String {
    format!("/admin/v1/orgs/{org_id}/flows/authoring/project")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_returns_exact_source_digest_anchors_and_typed_ir() {
    let scenario = Scenario::new("valid").await;
    let org = scenario
        .create_org("Projection Org", "projection-org")
        .await;
    let token = scenario.create_token(&org, "projection").await;

    let (status, body) = scenario
        .ask(
            Method::POST,
            &project_path(&org),
            Some(&token),
            Some(json!({ "source": SCRIPT })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["version"], 1);
    assert_eq!(body["status"], "valid");
    assert_eq!(body["source"], SCRIPT);
    assert_eq!(body["digest"], sha256_of_source(SCRIPT));
    assert_eq!(body["ir"]["flow"]["id"], "schedule_visit");
    assert_eq!(body["ir"]["steps"][0]["id"], "collect");
    assert!(body["ir"]["schema_version"].is_number());
    assert!(body["stop"].is_null());

    let anchors = body["anchors"].as_array().expect("anchors");
    let step = anchors
        .iter()
        .find(|anchor| anchor["path"] == "steps[0]")
        .expect("step anchor");
    assert_eq!(step["kind"], "step");
    assert_eq!(step["id"], "collect");
    let start = step["start"].as_u64().expect("start") as usize;
    let end = step["end"].as_u64().expect("end") as usize;
    assert!(SCRIPT[start..end].starts_with("step("));
    assert!(step["line"].as_u64().expect("line") >= 1);
    assert!(step["column"].as_u64().expect("column") >= 1);

    let page = scenario
        .store()
        .flows()
        .list(
            org.parse::<OrgId>().expect("org id"),
            &FlowFilter { status: None },
            Page::with_limit(10),
        )
        .expect("flow list");
    assert!(page.is_empty(), "the projection wrote a flow");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_returns_null_ir_and_structured_diagnostics_when_invalid() {
    let scenario = Scenario::new("invalid").await;
    let org = scenario
        .create_org("Projection Invalid", "projection-invalid")
        .await;
    let token = scenario.create_token(&org, "projection").await;

    let (status, body) = scenario
        .ask(
            Method::POST,
            &project_path(&org),
            Some(&token),
            Some(json!({ "source": BROKEN })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "invalid");
    assert_eq!(body["source"], BROKEN);
    assert_eq!(body["digest"], sha256_of_source(BROKEN));
    assert!(body["ir"].is_null());

    let diagnostics = body["diagnostics"].as_array().expect("diagnostics");
    let destination = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["code"] == "FLX15")
        .expect("FLX15");
    assert_eq!(destination["severity"], "error");
    assert!(destination["line"].as_u64().expect("line") >= 1);
    assert!(destination["column"].as_u64().expect("column") >= 1);
    assert_eq!(destination["path"], "steps[0].actions[0].goes_to");
    assert!(
        diagnostics
            .iter()
            .all(|diagnostic| diagnostic["code"].is_string()),
        "{diagnostics:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_stops_explicitly_on_the_source_boundary() {
    let scenario = Scenario::new("stopped").await;
    let org = scenario
        .create_org("Projection Stopped", "projection-stopped")
        .await;
    let token = scenario.create_token(&org, "projection").await;
    let source = "a".repeat(32_769);

    let (status, body) = scenario
        .ask(
            Method::POST,
            &project_path(&org),
            Some(&token),
            Some(json!({ "source": source })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "stopped");
    assert_eq!(body["source"].as_str().expect("source").len(), source.len());
    assert_eq!(body["digest"], sha256_of_source(&source));
    assert!(body["ir"].is_null());
    assert_eq!(body["stop"]["code"], "FLX02");
    assert_eq!(body["stop"]["actual"], 32_769);
    assert_eq!(body["stop"]["limit"], 32_768);
    assert!(
        body["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .any(|diagnostic| diagnostic["code"] == "FLX02")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_requires_a_token_and_the_matching_org() {
    let scenario = Scenario::new("auth").await;
    let first = scenario
        .create_org("Projection First", "projection-first")
        .await;
    let second = scenario
        .create_org("Projection Second", "projection-second")
        .await;
    let token = scenario.create_token(&first, "projection").await;

    let (status, _) = scenario
        .ask(
            Method::POST,
            &project_path(&first),
            None,
            Some(json!({ "source": SCRIPT })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = scenario
        .ask(
            Method::POST,
            &project_path(&second),
            Some(&token),
            Some(json!({ "source": SCRIPT })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, _) = scenario
        .ask(
            Method::POST,
            &project_path(&first),
            Some(&token),
            Some(json!({ "unknown": SCRIPT })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openapi_publishes_the_projection_contract() {
    let scenario = Scenario::new("openapi").await;
    let (status, body) = scenario
        .ask(Method::GET, "/admin/v1/openapi.json", None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let operation = &body["paths"]["/admin/v1/orgs/{org_id}/flows/authoring/project"]["post"];
    assert_eq!(operation["operationId"], "flows_authoring_project");
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/FlowProjectionData"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/FlowProjection"
    );
    let schema = &body["components"]["schemas"]["FlowProjection"];
    for field in [
        "version",
        "status",
        "digest",
        "source",
        "ir",
        "anchors",
        "diagnostics",
        "stop",
    ] {
        assert!(
            schema["properties"][field].is_object(),
            "FlowProjection has no `{field}`: {schema}"
        );
    }
    assert_eq!(
        body["components"]["schemas"]["FlowProjectionDiagnostic"]["properties"]["code"]["type"],
        "string"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_reports_flx31_for_foreign_non_pdf_and_unreadable_documents() {
    let scenario = Scenario::new("flx31").await;
    let org = scenario
        .create_org("Projection Documents", "projection-documents")
        .await;
    let other = scenario
        .create_org("Projection Other", "projection-other")
        .await;
    let token = scenario.create_token(&org, "projection").await;
    let foreign = scenario.create_document(
        &other,
        "Foreign.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        "[]",
    );
    let missing = poph_types::FileId::generate().to_string();
    let image = scenario.create_document(
        &org,
        "Photo.png",
        "image/png",
        DocumentStatus::Ready,
        None,
        "[]",
    );
    let encrypted = scenario.create_document(
        &org,
        "Locked.pdf",
        "application/pdf",
        DocumentStatus::Unsupported,
        Some(DocumentReason::Encrypted),
        "[]",
    );
    let valid = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        "[]",
    );

    for document in [&foreign, &missing, &image, &encrypted] {
        let source = document_script("document_flow", document, &[]);
        let (status, body) = scenario
            .ask(
                Method::POST,
                &project_path(&org),
                Some(&token),
                Some(json!({ "source": source })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{document}: {body}");
        assert_eq!(body["status"], "invalid", "{document}: {body}");
        let diagnostics = body["diagnostics"].as_array().expect("diagnostics");
        let found = diagnostics
            .iter()
            .find(|diagnostic| diagnostic["code"] == "FLX31")
            .unwrap_or_else(|| panic!("no FLX31 for {document}: {diagnostics:?}"));
        assert_eq!(found["severity"], "error");
        assert_eq!(
            found["message"],
            format!("Document `{document}` does not exist in this organisation or cannot be read.")
        );
    }

    let source = document_script("document_flow", &valid, &[]);
    let (status, body) = scenario
        .ask(
            Method::POST,
            &project_path(&org),
            Some(&token),
            Some(json!({ "source": source })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "valid", "{body}");
    assert!(
        body["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .all(|diagnostic| diagnostic["code"] != "FLX31" && diagnostic["code"] != "FLX32")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_reports_flx32_for_missing_and_unknown_field_mappings() {
    let scenario = Scenario::new("flx32").await;
    let org = scenario
        .create_org("Projection Fields", "projection-fields")
        .await;
    let token = scenario.create_token(&org, "projection").await;
    let labelled_fields = json!([
        { "key": "name", "label": "Nome", "type": "text", "page": 1, "x": 0.1, "y": 0.1, "w": 0.4, "h": 0.03 },
        { "key": "accept", "label": "Aceite", "type": "text", "page": 1, "x": 0.1, "y": 0.2, "w": 0.4, "h": 0.03 },
    ])
    .to_string();
    let document = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &labelled_fields,
    );
    let project = |source: String| {
        let scenario = &scenario;
        let org = org.clone();
        let token = token.clone();
        async move {
            let (status, body) = scenario
                .ask(
                    Method::POST,
                    &project_path(&org),
                    Some(&token),
                    Some(json!({ "source": source })),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        }
    };

    let missing = project(document_script(
        "document_flow",
        &document,
        &[r#"document_value("name", source = "collect.address")"#],
    ))
    .await;
    assert_eq!(missing["status"], "invalid", "{missing}");
    let diagnostics = missing["diagnostics"].as_array().expect("diagnostics");
    let unmapped = diagnostics
        .iter()
        .find(|diagnostic| diagnostic["code"] == "FLX32")
        .expect("FLX32 for unmapped field");
    assert_eq!(unmapped["severity"], "error");
    assert_eq!(
        unmapped["message"],
        "Document `Proposal.pdf` has field `Aceite` (key `accept`) without a mapping in component `send_proposal`."
    );
    assert_eq!(
        unmapped["path"],
        "components[0] (id \"send_proposal\") > values"
    );

    let unknown = project(document_script(
        "document_flow",
        &document,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
            r#"document_value("ghost", blank = True)"#,
        ],
    ))
    .await;
    assert_eq!(unknown["status"], "invalid", "{unknown}");
    let ghost = unknown["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .find(|diagnostic| diagnostic["code"] == "FLX32")
        .expect("FLX32 for unknown field");
    assert_eq!(
        ghost["message"],
        "Component `send_proposal` maps field key `ghost`, which document `Proposal.pdf` no longer has."
    );
    assert_eq!(
        ghost["path"],
        "components[0] (id \"send_proposal\") > values[2]"
    );

    let complete = project(document_script(
        "document_flow",
        &document,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
        ],
    ))
    .await;
    assert_eq!(complete["status"], "valid", "{complete}");
    assert!(
        complete["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .all(|diagnostic| diagnostic["code"] != "FLX31" && diagnostic["code"] != "FLX32")
    );

    scenario.save_fields(&org, &document, 1, &fields(&["name", "accept", "extra"]));
    let edited = project(document_script(
        "document_flow",
        &document,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
        ],
    ))
    .await;
    assert_eq!(edited["status"], "invalid", "{edited}");
    assert!(
        edited["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .any(|diagnostic| {
                diagnostic["code"] == "FLX32"
                    && diagnostic["message"]
                        .as_str()
                        .is_some_and(|message| message.contains("`Field extra` (key `extra`)"))
            })
    );

    let updated = project(document_script(
        "document_flow",
        &document,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
            r#"document_value("extra", blank = True)"#,
        ],
    ))
    .await;
    assert_eq!(updated["status"], "valid", "{updated}");
}
