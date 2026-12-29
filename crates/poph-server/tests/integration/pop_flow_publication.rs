use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header as JwtHeader, encode};
use poph_flows::sha256_of_source;
use poph_server::ServerState;
use poph_server::flow_service::{Actor, FlowError, FlowOperations, RevisionCache};
use poph_store::{
    DocumentReason, DocumentStatus, DocumentTemplateDraft, ExecutionStart, ExecutionState,
    FlowFilter, NewAgent, NewAuditEntry, NewFlow, NewFlowRevisionDocument, NewLibraryFile,
    NewRecord, Page, RevisionPublication, Status, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use poph_types::{
    AgentId, EventActor, ExecutionStatus, FileId, FlowId, HarnessConfig, OrgId, RevisionId,
};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_pf12-global";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "pop-harness";
const FLOW_AUDIENCE: &str = "pop-flow";
const FLOW_SCOPE: &str = "popflow:editor";
const SUBJECT: &str = "usr_0123456789abcdef";
const SESSION: &str = "sid_01";

const SLUG: &str = "schedule_visit";
const OTHER_SLUG: &str = "other_visit";

struct Signer {
    key: EncodingKey,
    kid: String,
    public: String,
}

impl Signer {
    fn new(kid: &str) -> Self {
        let random = ring::rand::SystemRandom::new();
        let document = ring::signature::Ed25519KeyPair::generate_pkcs8(&random).expect("keypair");
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519 pair");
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
        .expect("jwks document")
    }

    fn flow_token(&self, tenant: &str, subject: &str) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE, FLOW_AUDIENCE],
            "sub": subject,
            "roles": ["admin"],
            "scope": [FLOW_SCOPE],
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
            "org_id": tenant,
            "sid": SESSION,
        });
        let mut header = JwtHeader::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("flow token")
    }
}

fn external_config(jwks_file: PathBuf) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        platform_scopes: BTreeSet::from([FLOW_SCOPE.to_owned()]),
        clock_skew_seconds: 0,
        levels: BTreeMap::from([("admin".to_owned(), AuthLevel::Admin)]),
        ..ExternalAuthConfig::default()
    }
}

fn script(id: &str, name: &str, description: &str, instruction: &str) -> String {
    format!(
        r#"flow(
    id = "{id}",
    name = "{name}",
    description = "{description}",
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
    instruction = "{instruction}",
    fields = [
        field("address", "Full address", kind = "text", required = True),
    ],
    actions = [
        action("confirm", "Details complete", requires = ["address"], goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#
    )
}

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
    directory: PathBuf,
    store: Arc<Store>,
    signer: Option<Signer>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn fresh(label: &str) -> Self {
        Self::fresh_with(label, |_| {}).await
    }

    async fn fresh_with(label: &str, adjustment: impl FnOnce(&mut HarnessConfig)) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-pf12-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7486;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        adjustment(&mut config);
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
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP client"),
            directory,
            store,
            signer: None,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn fresh_flow_credential(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-pf12-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let signer = Signer::new("key-1");
        let jwks = directory.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("writes the jwks");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7486;
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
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
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP client"),
            directory,
            store,
            signer: Some(signer),
            shutdown: Some(shutdown),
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
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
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
        self.create_org_with_tenant(name, slug, None).await
    }

    async fn create_org_with_tenant(&self, name: &str, slug: &str, tenant: Option<&str>) -> String {
        let mut body = json!({ "name": name, "slug": slug });
        if let Some(tenant) = tenant {
            body["external_tenant_id"] = json!(tenant);
        }
        let (status, body) = self
            .ask(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(body),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    fn flow_token(&self, subject: &str) -> String {
        self.signer
            .as_ref()
            .expect("scenario with external credential")
            .flow_token("tenant-a", subject)
    }

    async fn create_token(&self, org: &str, label: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": label })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn create_agent(&self, org: &str, token: &str, slug: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/agents"),
                token,
                Some(json!({ "name": "Attendant", "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create agent: {body}");
        body["id"].as_str().expect("agent id").to_owned()
    }

    async fn submit(
        &self,
        org: &str,
        token: &str,
        operation: &str,
        source: &str,
        create: bool,
        flow: Option<(&str, u64)>,
    ) -> (StatusCode, Value) {
        let mut body = json!({
            "operation_id": operation,
            "digest": sha256_of_source(source),
            "source": source,
            "create": create,
        });
        if create {
            body["slug"] = json!(SLUG);
        }
        let mut if_match = None;
        if let Some((flow_id, version)) = flow {
            body["flow_id"] = json!(flow_id);
            if_match = Some(version);
        }
        self.ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flow-publications"),
            token,
            Some(body),
            if_match,
        )
        .await
    }

    async fn submit_create(
        &self,
        org: &str,
        token: &str,
        operation: &str,
        source: &str,
        slug: &str,
    ) -> (StatusCode, Value) {
        self.ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flow-publications"),
            token,
            Some(json!({
                "operation_id": operation,
                "digest": sha256_of_source(source),
                "source": source,
                "create": true,
                "slug": slug,
            })),
            None,
        )
        .await
    }

    async fn receipt(&self, org: &str, token: &str, operation: &str) -> (StatusCode, Value) {
        self.ask(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/flow-publications/{operation}"),
            token,
            None,
            None,
        )
        .await
    }

    async fn flow(&self, org: &str, token: &str, flow_id: &str) -> (StatusCode, Value) {
        self.ask(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/flows/{flow_id}"),
            token,
            None,
            None,
        )
        .await
    }

    async fn status(
        &self,
        org: &str,
        token: &str,
        flow_id: &str,
        status: &str,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        self.ask(
            Method::PATCH,
            &format!("/admin/v1/orgs/{org}/flow-publications/status/{flow_id}"),
            token,
            Some(json!({ "status": status })),
            if_match,
        )
        .await
    }

    fn audits(&self, org: &str) -> Vec<poph_store::AuditEntry> {
        let org: OrgId = org.parse().expect("valid org");
        self.store()
            .audit()
            .list(org, Page::default())
            .expect("reads the audit")
    }

    fn publish_audits(&self, org: &str) -> Vec<poph_store::AuditEntry> {
        self.audits(org)
            .into_iter()
            .filter(|entry| entry.action == "flow_publish")
            .collect()
    }

    fn revisions(&self, org: &str, flow_id: &str) -> Vec<poph_store::FlowRevision> {
        let org: OrgId = org.parse().expect("valid org");
        let flow: FlowId = flow_id.parse().expect("valid flow");
        self.store()
            .revisions()
            .list(org, flow, None, 50)
            .expect("reads the revisions")
    }

    fn create_document(
        &self,
        org: &str,
        name: &str,
        mime: &str,
        status: DocumentStatus,
        reason: Option<DocumentReason>,
        fields_json: &str,
    ) -> (String, String) {
        let org_id: OrgId = org.parse().expect("valid org");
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
        (file.id.to_string(), agent.id.to_string())
    }

    fn save_document_fields(&self, org: &str, file: &str, expected: u64, fields_json: &str) {
        let org_id: OrgId = org.parse().expect("valid org");
        let file_id: FileId = file.parse().expect("valid file");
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

    async fn delete_file(
        &self,
        org: &str,
        token: &str,
        agent: &str,
        file: &str,
    ) -> (StatusCode, Value) {
        self.ask(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}"),
            token,
            None,
            None,
        )
        .await
    }
}

const DOCUMENT_SHA: &str = "0d88730353705d4d4896c6fc2c36d46eca3b146aa069b51be7cdd2a0bceac2b6";

fn document_fields(keys: &[&str]) -> String {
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

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn unique_operation() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn creation_commits_receipt_revision_catalogue_and_one_audit() {
    let scenario = Scenario::fresh("create").await;
    let org = scenario.create_org("Org create", "org-create").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    assert_eq!(receipt["operation_id"], operation);
    assert_eq!(receipt["outcome"], "created");
    assert_eq!(receipt["digest"], sha256_of_source(&source));
    assert_eq!(receipt["flow"]["slug"], SLUG);
    assert_eq!(receipt["flow"]["name"], "Schedule visit");
    assert_eq!(receipt["flow"]["description"], "Books a technical visit.");
    assert_eq!(receipt["flow"]["status"], "active");
    assert_eq!(receipt["flow"]["version"], 1);
    assert_eq!(receipt["flow"]["current_revision"], 1);
    assert_eq!(receipt["revision"]["number"], 1);
    assert_eq!(
        receipt["revision"]["source_sha256"],
        sha256_of_source(&source)
    );
    assert_eq!(receipt["actor"]["kind"], "admin_token");
    let actor_id = receipt["actor"]["id"].as_str().expect("actor id");
    assert!(!actor_id.is_empty());
    assert!(receipt["warnings"].is_array());

    let flow_id = receipt["flow"]["id"].as_str().expect("flow id");
    let revision_id = receipt["revision"]["id"].as_str().expect("revision id");

    let (status, fetched) = scenario.receipt(&org, &token, &operation).await;
    assert_eq!(status, StatusCode::OK, "receipt: {fetched}");
    assert_eq!(
        fetched, receipt,
        "the stored receipt must come back identical"
    );

    let (status, flow) = scenario.flow(&org, &token, flow_id).await;
    assert_eq!(status, StatusCode::OK, "flow: {flow}");
    assert_eq!(flow["current_revision"], 1);
    assert_eq!(flow["version"], 1);
    assert_eq!(flow["revision"]["id"], revision_id);
    assert_eq!(flow["draft_source"], source);

    let revisions = scenario.revisions(&org, flow_id);
    assert_eq!(revisions.len(), 1);
    assert_eq!(revisions[0].id.to_string(), revision_id);
    assert_eq!(revisions[0].source, source);
    assert_eq!(revisions[0].source_sha256, sha256_of_source(&source));
    assert_eq!(revisions[0].published_by, "admin_token");

    let audits = scenario.audits(&org);
    assert_eq!(
        audits
            .iter()
            .filter(|entry| entry.action == "flow_create")
            .count(),
        0,
        "the authored publication writes a single audit event"
    );
    let published = scenario.publish_audits(&org);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].actor_kind, "admin_token");
    assert_eq!(published[0].actor_id.as_deref(), Some(actor_id));
    assert_eq!(published[0].entity, "flow");
    assert_eq!(published[0].entity_id.as_deref(), Some(flow_id));
    let detail: Value = serde_json::from_str(&published[0].detail_json).expect("audit detail JSON");
    assert_eq!(detail["operation_id"], operation);
    assert_eq!(detail["outcome"], "created");
    assert_eq!(detail["revision"], 1);
}

#[tokio::test]
async fn exact_replay_after_a_lost_result_yields_one_revision_and_one_audit() {
    let scenario = Scenario::fresh("replay").await;
    let org = scenario.create_org("Org replay", "org-replay").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (first_status, first) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(first_status, StatusCode::CREATED, "create: {first}");
    let (second_status, second) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(second_status, StatusCode::OK, "replay: {second}");
    assert_eq!(second, first, "the replay returns the stored receipt");
    let flow_id = first["flow"]["id"].as_str().expect("flow id");
    assert_eq!(scenario.revisions(&org, flow_id).len(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
    let (_, flow) = scenario.flow(&org, &token, flow_id).await;
    assert_eq!(flow["current_revision"], 1);
    assert_eq!(flow["version"], 1);
}

#[tokio::test]
async fn same_key_with_a_different_digest_is_a_conflict() {
    let scenario = Scenario::fresh("key").await;
    let org = scenario.create_org("Org key", "org-key").await;
    let token = scenario.create_token(&org, "author").await;
    let first = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org, &token, &operation, &first, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();

    let changed = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address and the period.",
    );
    let (status, body) = scenario
        .submit(&org, &token, &operation, &changed, true, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "key reuse: {body}");
    assert_eq!(code(&body), "publication_key_reused");
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);

    let mismatched = json!({
        "operation_id": unique_operation(),
        "digest": "0".repeat(64),
        "source": first,
        "create": true,
        "slug": SLUG,
    });
    let (status, body) = scenario
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flow-publications"),
            &token,
            Some(mismatched),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "digest mismatch: {body}");
    assert_eq!(code(&body), "digest_mismatch");
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
}

#[tokio::test]
async fn concurrent_updates_fence_on_the_flow_version() {
    let scenario = Scenario::fresh("fence").await;
    let org = scenario.create_org("Org fence", "org-fence").await;
    let token = scenario.create_token(&org, "author").await;
    let first = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, receipt) = scenario
        .submit(&org, &token, &unique_operation(), &first, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();

    let left = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address and the period.",
    );
    let right = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address and the preferred day.",
    );
    let left_operation = unique_operation();
    let right_operation = unique_operation();
    let (left_result, right_result) = tokio::join!(
        scenario.submit(
            &org,
            &token,
            &left_operation,
            &left,
            false,
            Some((&flow_id, 1))
        ),
        scenario.submit(
            &org,
            &token,
            &right_operation,
            &right,
            false,
            Some((&flow_id, 1))
        ),
    );
    let statuses = [left_result.0, right_result.0];
    assert!(
        statuses.contains(&StatusCode::CREATED)
            && statuses.contains(&StatusCode::PRECONDITION_FAILED),
        "one publication wins and the other is fenced: {left_result:?} {right_result:?}"
    );
    let fenced = if left_result.0 == StatusCode::PRECONDITION_FAILED {
        &left_result.1
    } else {
        &right_result.1
    };
    assert_eq!(code(fenced), "version_conflict");

    assert_eq!(scenario.revisions(&org, &flow_id).len(), 2);
    let (_, flow) = scenario.flow(&org, &token, &flow_id).await;
    assert_eq!(flow["current_revision"], 2);
    assert_eq!(flow["version"], 2);
    assert_eq!(scenario.publish_audits(&org).len(), 2);
}

#[tokio::test]
async fn a_changed_slug_fails_without_writing() {
    let scenario = Scenario::fresh("slug").await;
    let org = scenario.create_org("Org slug", "org-slug").await;
    let token = scenario.create_token(&org, "author").await;
    let first = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, receipt) = scenario
        .submit(&org, &token, &unique_operation(), &first, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();

    let renamed = script(
        "other_visit",
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, body) = scenario
        .submit(
            &org,
            &token,
            &unique_operation(),
            &renamed,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "changed slug: {body}");
    assert_eq!(code(&body), "flow_slug_changed");
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
    let (_, flow) = scenario.flow(&org, &token, &flow_id).await;
    assert_eq!(flow["current_revision"], 1);
    assert_eq!(flow["version"], 1);
    assert_eq!(flow["draft_source"], first);
}

#[tokio::test]
async fn old_cases_keep_their_revision_after_publishing() {
    let scenario = Scenario::fresh("cases").await;
    let org = scenario.create_org("Org cases", "org-cases").await;
    let token = scenario.create_token(&org, "author").await;
    let agent = scenario.create_agent(&org, &token, "attendant").await;
    let first = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, receipt) = scenario
        .submit(&org, &token, &unique_operation(), &first, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();
    let revision_id = receipt["revision"]["id"].as_str().expect("revision id");

    let org_id: OrgId = org.parse().expect("valid org");
    let agent_id: AgentId = agent.parse().expect("valid agent");
    let flow: FlowId = flow_id.parse().expect("valid flow");
    let revision: RevisionId = revision_id.parse().expect("valid revision");
    scenario
        .store()
        .flows()
        .release(org_id, agent_id, flow)
        .expect("grants the flow to the agent");
    let case = scenario
        .store()
        .cases()
        .create(
            org_id,
            NewRecord {
                conversation_id: None,
                agent_id,
                channel: "console".to_owned(),
                external_peer: Some(format!("customer-{}", uuid::Uuid::now_v7())),
            },
        )
        .expect("creates the Case")
        .id;
    let execution = scenario
        .store()
        .executions()
        .start_execution(
            org_id,
            ExecutionStart {
                case,
                flow,
                revision,
                actor: EventActor::Agent,
                actor_ref: Some("attendant"),
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "collect".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: Vec::new(),
                idempotency_key: None,
            },
        )
        .expect("opens the execution")
        .execution
        .id;

    let second = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address and the period.",
    );
    let (status, updated) = scenario
        .submit(
            &org,
            &token,
            &unique_operation(),
            &second,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "update: {updated}");
    assert_eq!(updated["outcome"], "updated");
    assert_eq!(updated["revision"]["number"], 2);
    assert_ne!(updated["revision"]["id"].as_str(), Some(revision_id));

    let execution_id = execution;
    let stored = scenario
        .store()
        .executions()
        .get(org_id, execution_id)
        .expect("reads the execution");
    assert_eq!(stored.revision_id, revision);
    assert_eq!(stored.status, ExecutionStatus::Active);

    let (_, flow) = scenario.flow(&org, &token, &flow_id).await;
    assert_eq!(flow["current_revision"], 2);
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 2);
}

#[tokio::test]
async fn status_only_mutation_requires_version_and_writes_audit() {
    let scenario = Scenario::fresh("status").await;
    let org = scenario.create_org("Org status", "org-status").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, receipt) = scenario
        .submit(&org, &token, &unique_operation(), &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();

    let (status, body) = scenario
        .status(&org, &token, &flow_id, "inactive", None)
        .await;
    assert_eq!(
        status,
        StatusCode::PRECONDITION_REQUIRED,
        "no If-Match: {body}"
    );
    assert_eq!(
        scenario
            .status(&org, &token, &flow_id, "inactive", Some(9))
            .await
            .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        scenario
            .status(&org, &token, &flow_id, "archived", Some(1))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );

    let (status, body) = scenario
        .status(&org, &token, &flow_id, "inactive", Some(1))
        .await;
    assert_eq!(status, StatusCode::OK, "status: {body}");
    assert_eq!(body["flow_id"], flow_id);
    assert_eq!(body["status"], "inactive");
    assert_eq!(body["version"], 2);

    let (_, flow) = scenario.flow(&org, &token, &flow_id).await;
    assert_eq!(flow["status"], "inactive");
    assert_eq!(flow["version"], 2);
    assert_eq!(flow["current_revision"], 1);
    assert_eq!(
        scenario
            .audits(&org)
            .iter()
            .filter(|entry| entry.action == "flow_update"
                && entry.entity_id.as_deref() == Some(flow_id.as_str()))
            .count(),
        1
    );
    assert_eq!(scenario.publish_audits(&org).len(), 1);
}

#[tokio::test]
async fn receipt_is_scoped_to_the_actor_and_the_org() {
    let scenario = Scenario::fresh("scope").await;
    let org_a = scenario.create_org("Org A", "org-scope-a").await;
    let org_b = scenario.create_org("Org B", "org-scope-b").await;
    let author = scenario.create_token(&org_a, "author").await;
    let colleague = scenario.create_token(&org_a, "colleague").await;
    let other_org = scenario.create_token(&org_b, "other org").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org_a, &author, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");

    assert_eq!(
        scenario.receipt(&org_a, &author, &operation).await.0,
        StatusCode::OK
    );
    assert_eq!(
        scenario.receipt(&org_a, &colleague, &operation).await.0,
        StatusCode::NOT_FOUND,
        "the operation key belongs to the actor that made it"
    );
    assert_eq!(
        scenario
            .receipt(&org_a, &author, &unique_operation())
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        scenario.receipt(&org_b, &other_org, &operation).await.0,
        StatusCode::NOT_FOUND,
        "the key is scoped to the tenant"
    );
    assert_eq!(
        scenario.receipt(&org_b, &author, &operation).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        scenario
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org_a}/flow-publications"),
                &author,
                None,
                None,
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        scenario
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org_a}/flow-publications"),
                &author,
                Some(json!({
                    "operation_id": unique_operation(),
                    "digest": sha256_of_source(&source),
                    "source": source,
                })),
                None,
            )
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "an update needs the flow id and creation must be explicit"
    );
}

#[tokio::test]
async fn replay_at_the_last_slot_returns_the_stored_receipt() {
    let scenario = Scenario::fresh_with("limit", |config| config.flows.max_flows_per_org = 1).await;
    let org = scenario.create_org("Org limit", "org-limit").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");

    let (status, replayed) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::OK, "replay at the cap: {replayed}");
    assert_eq!(replayed, receipt);

    let other = script(
        OTHER_SLUG,
        "Second visit",
        "Books a second technical visit.",
        "Ask for the address.",
    );
    let (status, body) = scenario
        .submit_create(&org, &token, &unique_operation(), &other, OTHER_SLUG)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "cap: {body}");
    assert_eq!(code(&body), "max_flows_per_org");

    let org_id: OrgId = org.parse().expect("valid org");
    assert_eq!(scenario.store().flows().count_rows(org_id).unwrap(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
    assert_eq!(
        scenario
            .revisions(&org, receipt["flow"]["id"].as_str().unwrap())
            .len(),
        1
    );
}

#[tokio::test]
async fn concurrent_creations_share_the_last_slot() {
    let scenario = Scenario::fresh_with("slot", |config| config.flows.max_flows_per_org = 1).await;
    let org = scenario.create_org("Org slot", "org-slot").await;
    let token = scenario.create_token(&org, "author").await;
    let left = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let right = script(
        OTHER_SLUG,
        "Second visit",
        "Books a second technical visit.",
        "Ask for the address.",
    );
    let left_operation = unique_operation();
    let right_operation = unique_operation();
    let (left_result, right_result) = tokio::join!(
        scenario.submit_create(&org, &token, &left_operation, &left, SLUG),
        scenario.submit_create(&org, &token, &right_operation, &right, OTHER_SLUG),
    );
    let statuses = [left_result.0, right_result.0];
    assert!(
        statuses.contains(&StatusCode::CREATED) && statuses.contains(&StatusCode::CONFLICT),
        "one creation wins the last slot and the other is refused: {left_result:?} {right_result:?}"
    );
    let refused = if left_result.0 == StatusCode::CONFLICT {
        &left_result.1
    } else {
        &right_result.1
    };
    assert_eq!(code(refused), "max_flows_per_org");

    let org_id: OrgId = org.parse().expect("valid org");
    assert_eq!(scenario.store().flows().count_rows(org_id).unwrap(), 1);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
}

#[tokio::test]
async fn retry_after_flow_deletion_returns_the_receipt_without_recreating() {
    let scenario = Scenario::fresh("deleted").await;
    let org = scenario.create_org("Org deleted", "org-deleted").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();

    let (status, body) = scenario
        .ask(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/flows/{flow_id}"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "delete: {body}");
    assert_eq!(
        scenario.flow(&org, &token, &flow_id).await.0,
        StatusCode::NOT_FOUND
    );

    let (status, replayed) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::OK, "retry: {replayed}");
    assert_eq!(replayed, receipt);
    assert_eq!(
        scenario.flow(&org, &token, &flow_id).await.0,
        StatusCode::NOT_FOUND,
        "the retry must not recreate the deleted flow"
    );
    assert_eq!(
        scenario.receipt(&org, &token, &operation).await.0,
        StatusCode::OK
    );
    let org_id: OrgId = org.parse().expect("valid org");
    assert_eq!(scenario.store().flows().count_rows(org_id).unwrap(), 0);
    assert_eq!(scenario.publish_audits(&org).len(), 1);
}

#[tokio::test]
async fn update_replay_requires_the_original_version() {
    let scenario = Scenario::fresh("identity").await;
    let org = scenario.create_org("Org identity", "org-identity").await;
    let token = scenario.create_token(&org, "author").await;
    let first = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, created) = scenario
        .submit(&org, &token, &unique_operation(), &first, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {created}");
    let flow_id = created["flow"]["id"].as_str().expect("flow id").to_owned();

    let second = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address and the period.",
    );
    let operation = unique_operation();
    let (status, updated) = scenario
        .submit(
            &org,
            &token,
            &operation,
            &second,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "update: {updated}");
    assert_eq!(updated["revision"]["number"], 2);

    let (status, replayed) = scenario
        .submit(
            &org,
            &token,
            &operation,
            &second,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "replay with the original version: {replayed}"
    );
    assert_eq!(replayed, updated);

    let (status, body) = scenario
        .submit(
            &org,
            &token,
            &operation,
            &second,
            false,
            Some((&flow_id, 2)),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "replay with another version: {body}"
    );
    assert_eq!(code(&body), "publication_key_reused");
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 2);
    assert_eq!(scenario.publish_audits(&org).len(), 2);
}

#[tokio::test]
async fn equivalent_uuid_spellings_share_one_operation_key() {
    let scenario = Scenario::fresh("uuid").await;
    let org = scenario.create_org("Org uuid", "org-uuid").await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = uuid::Uuid::now_v7();
    let canonical = operation.to_string();
    let (status, receipt) = scenario
        .submit(
            &org,
            &token,
            &operation.braced().to_string(),
            &source,
            true,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    assert_eq!(receipt["operation_id"], canonical);

    let (status, fetched) = scenario
        .receipt(&org, &token, &operation.simple().to_string())
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "receipt with a simple spelling: {fetched}"
    );
    assert_eq!(fetched, receipt);

    let (status, replayed) = scenario
        .submit(
            &org,
            &token,
            &operation.urn().to_string(),
            &source,
            true,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "replay with a URN spelling: {replayed}"
    );
    assert_eq!(replayed, receipt);
    assert_eq!(
        scenario
            .revisions(&org, receipt["flow"]["id"].as_str().unwrap())
            .len(),
        1
    );
    assert_eq!(scenario.publish_audits(&org).len(), 1);
}

#[tokio::test]
async fn flow_credential_publication_is_attributed_to_the_human_actor() {
    let scenario = Scenario::fresh_flow_credential("human").await;
    let org = scenario
        .create_org_with_tenant("Org human", "org-human", Some("tenant-a"))
        .await;
    let token = scenario.flow_token(SUBJECT);
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let operation = unique_operation();
    let (status, receipt) = scenario
        .submit(&org, &token, &operation, &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let actor_id = format!("user:{SUBJECT}");
    assert_eq!(receipt["actor"]["kind"], "human");
    assert_eq!(receipt["actor"]["id"], actor_id);
    assert_eq!(receipt["revision"]["published_by"], "human");

    let (status, fetched) = scenario.receipt(&org, &token, &operation).await;
    assert_eq!(status, StatusCode::OK, "receipt: {fetched}");
    assert_eq!(fetched, receipt);

    let published = scenario.publish_audits(&org);
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].actor_kind, "human");
    assert_eq!(published[0].actor_id.as_deref(), Some(actor_id.as_str()));
    assert_eq!(
        scenario
            .receipt(&org, &scenario.flow_token("usr_other"), &operation)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "another human does not read this operation"
    );
}

#[tokio::test]
async fn status_update_returns_the_committed_version_and_audits_once() {
    let scenario = Scenario::fresh("status-atomic").await;
    let org = scenario
        .create_org("Org status atomic", "org-status-atomic")
        .await;
    let token = scenario.create_token(&org, "author").await;
    let source = script(
        SLUG,
        "Schedule visit",
        "Books a technical visit.",
        "Ask for the address.",
    );
    let (status, receipt) = scenario
        .submit(&org, &token, &unique_operation(), &source, true, None)
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();
    let org_id: OrgId = org.parse().expect("valid org");
    let flow: FlowId = flow_id.parse().expect("valid flow");

    let (status, body) = scenario
        .status(&org, &token, &flow_id, "inactive", Some(1))
        .await;
    assert_eq!(status, StatusCode::OK, "status: {body}");
    assert_eq!(body["version"], 2);
    assert_eq!(body["status"], "inactive");
    let stored = scenario
        .store()
        .flows()
        .get(org_id, flow)
        .expect("reads the flow");
    assert_eq!(stored.version, 2);
    assert_eq!(stored.status, Status::Inactive);
    assert_eq!(flow_update_audits(&scenario, &org, &flow_id), 1);

    let left = scenario.status(&org, &token, &flow_id, "active", Some(2));
    let right = scenario.status(&org, &token, &flow_id, "inactive", Some(2));
    let (left_result, right_result) = tokio::join!(left, right);
    let statuses = [left_result.0, right_result.0];
    assert!(
        statuses.contains(&StatusCode::OK) && statuses.contains(&StatusCode::PRECONDITION_FAILED),
        "one status update wins and the other is fenced: {left_result:?} {right_result:?}"
    );
    let winner = if left_result.0 == StatusCode::OK {
        &left_result.1
    } else {
        &right_result.1
    };
    let stored = scenario
        .store()
        .flows()
        .get(org_id, flow)
        .expect("reads the flow");
    assert_eq!(winner["version"].as_u64(), Some(stored.version));
    assert_eq!(winner["status"].as_str(), Some(stored.status.as_text()));
    assert_eq!(flow_update_audits(&scenario, &org, &flow_id), 2);

    let before = scenario
        .store()
        .flows()
        .get(org_id, flow)
        .expect("reads the flow");
    let refused = scenario.store().flows().update_status_audited(
        org_id,
        flow,
        before.version,
        Status::Inactive,
        NewAuditEntry {
            actor_kind: "unknown_actor".to_owned(),
            actor_id: Some("test".to_owned()),
            action: "flow_update".to_owned(),
            entity: "flow".to_owned(),
            entity_id: Some(flow_id.clone()),
            detail_json: "{}".to_owned(),
        },
    );
    assert!(
        refused.is_err(),
        "an audit that cannot be written rolls back the status"
    );
    let after = scenario
        .store()
        .flows()
        .get(org_id, flow)
        .expect("reads the flow");
    assert_eq!(after.version, before.version);
    assert_eq!(after.status, before.status);
    assert_eq!(flow_update_audits(&scenario, &org, &flow_id), 2);
}

fn flow_update_audits(scenario: &Scenario, org: &str, flow_id: &str) -> usize {
    scenario
        .audits(org)
        .iter()
        .filter(|entry| {
            entry.action == "flow_update" && entry.entity_id.as_deref() == Some(flow_id)
        })
        .count()
}

#[cfg(test)]
mod script_shape {
    use super::*;
    use poph_flows::{Limits, compile};

    #[test]
    fn the_test_script_compiles_without_errors() {
        for text in [
            script(
                SLUG,
                "Schedule visit",
                "Books a visit.",
                "Ask for the address.",
            ),
            script(
                "other_visit",
                "Schedule visit",
                "Books a visit.",
                "Ask for the address.",
            ),
        ] {
            let compiled = compile(&text, &Limits::default());
            assert!(
                !compiled.has_error(),
                "the fixture script compiles: {:?}",
                compiled.diagnostics
            );
        }
    }
}

#[tokio::test]
async fn publication_freezes_hash_and_fields_and_republication_applies_edits() {
    let scenario = Scenario::fresh("freeze").await;
    let org = scenario.create_org("Org freeze", "org-freeze").await;
    let token = scenario.create_token(&org, "author").await;
    let original_fields = document_fields(&["name", "accept"]);
    let (file, _) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &original_fields,
    );
    let source = document_script(
        "document_flow",
        &file,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
        ],
    );
    let (status, receipt) = scenario
        .submit_create(&org, &token, &unique_operation(), &source, "document_flow")
        .await;
    assert_eq!(status, StatusCode::CREATED, "create: {receipt}");
    let flow_id = receipt["flow"]["id"].as_str().expect("flow id").to_owned();
    let revision_id: RevisionId = receipt["revision"]["id"]
        .as_str()
        .expect("revision id")
        .parse()
        .expect("revision id");
    let org_id: OrgId = org.parse().expect("org id");
    let file_id: FileId = file.parse().expect("file id");
    let frozen = scenario
        .store()
        .flow_documents()
        .get(org_id, revision_id, "send_proposal")
        .expect("frozen document");
    assert_eq!(frozen.file_id, file_id);
    assert_eq!(frozen.sha256, DOCUMENT_SHA);
    assert_eq!(frozen.name, "Proposal.pdf");
    assert_eq!(frozen.fields_json, original_fields);

    let updated_fields = document_fields(&["name", "accept", "extra"]);
    scenario.save_document_fields(&org, &file, 1, &updated_fields);
    let kept = scenario
        .store()
        .flow_documents()
        .get(org_id, revision_id, "send_proposal")
        .expect("frozen document after edit");
    assert_eq!(kept.fields_json, original_fields);

    let (status, body) = scenario
        .submit(
            &org,
            &token,
            &unique_operation(),
            &source,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(code(&body), "invalid_flow");
    assert!(
        body["details"]["diagnostics"]
            .as_array()
            .is_some_and(|items| {
                items.iter().any(|diagnostic| {
                    diagnostic["code"] == "FLX32"
                        && diagnostic["message"]
                            .as_str()
                            .is_some_and(|message| message.contains("`extra`"))
                })
            })
    );
    assert_eq!(scenario.revisions(&org, &flow_id).len(), 1);
    let (_, flow_body) = scenario.flow(&org, &token, &flow_id).await;
    assert_eq!(flow_body["version"], 1);

    let updated_source = document_script(
        "document_flow",
        &file,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
            r#"document_value("extra", blank = True)"#,
        ],
    );
    let (status, second) = scenario
        .submit(
            &org,
            &token,
            &unique_operation(),
            &updated_source,
            false,
            Some((&flow_id, 1)),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "second revision: {second}");
    assert_eq!(second["revision"]["number"], 2);
    let second_id: RevisionId = second["revision"]["id"]
        .as_str()
        .expect("second revision id")
        .parse()
        .expect("second revision id");
    let second_document = scenario
        .store()
        .flow_documents()
        .get(org_id, second_id, "send_proposal")
        .expect("second frozen document");
    assert_eq!(second_document.fields_json, updated_fields);
    assert_eq!(second_document.sha256, DOCUMENT_SHA);
    assert_eq!(second_document.name, "Proposal.pdf");
    let first_after = scenario
        .store()
        .flow_documents()
        .get(org_id, revision_id, "send_proposal")
        .expect("first frozen document");
    assert_eq!(first_after.fields_json, original_fields);
}

#[tokio::test]
async fn cli_publication_applies_document_validation_and_freezes_documents() {
    let scenario = Scenario::fresh("cli-documents").await;
    let org = scenario.create_org("Org cli", "org-cli-documents").await;
    let org_id: OrgId = org.parse().expect("org id");
    let original_fields = document_fields(&["name"]);
    let (file, _) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &original_fields,
    );
    let cache = RevisionCache::new(8);
    let config = HarnessConfig::default();
    let ops = FlowOperations::new(scenario.store(), &cache, &config);

    let missing = poph_types::FileId::generate().to_string();
    let invalid_source = document_script(
        "document_flow",
        &missing,
        &[r#"document_value("name", source = "collect.address")"#],
    );
    let refused = ops.create(org_id, &invalid_source, true, &Actor::cli());
    let diagnostics = match refused {
        Err(FlowError::InvalidScript(diagnostics)) => diagnostics,
        other => panic!("expected invalid script, got {other:?}"),
    };
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_text() == "FLX31")
    );
    let flows = scenario
        .store()
        .flows()
        .list(org_id, &FlowFilter { status: None }, Page::with_limit(10))
        .expect("flows");
    assert!(flows.is_empty());

    let source = document_script(
        "document_flow",
        &file,
        &[r#"document_value("name", source = "collect.address")"#],
    );
    let creation = ops
        .create(org_id, &source, true, &Actor::cli())
        .expect("cli create publishes");
    let publication = creation.publication.expect("revision 1");
    let frozen = scenario
        .store()
        .flow_documents()
        .get(org_id, publication.revision.id, "send_proposal")
        .expect("frozen document");
    assert_eq!(frozen.fields_json, original_fields);
    assert_eq!(frozen.sha256, DOCUMENT_SHA);

    let updated_fields = document_fields(&["name", "accept"]);
    scenario.save_document_fields(&org, &file, 1, &updated_fields);
    let flow = scenario
        .store()
        .flows()
        .get(org_id, creation.flow.id)
        .expect("flow");
    let stale = ops.publish(org_id, &flow, flow.version, &source, &Actor::cli());
    assert!(matches!(stale, Err(FlowError::InvalidScript(_))));
    let updated_source = document_script(
        "document_flow",
        &file,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
        ],
    );
    let second = ops
        .publish(org_id, &flow, flow.version, &updated_source, &Actor::cli())
        .expect("cli update publishes");
    assert_eq!(second.revision.number, 2);
    let second_document = scenario
        .store()
        .flow_documents()
        .get(org_id, second.revision.id, "send_proposal")
        .expect("second frozen document");
    assert_eq!(second_document.fields_json, updated_fields);
    let first_document = scenario
        .store()
        .flow_documents()
        .get(org_id, publication.revision.id, "send_proposal")
        .expect("first frozen document");
    assert_eq!(first_document.fields_json, original_fields);
}

#[tokio::test]
async fn publication_rejects_absent_foreign_and_unreadable_documents_and_unmapped_fields() {
    let scenario = Scenario::fresh("documents-errors").await;
    let org = scenario.create_org("Org errors", "org-doc-errors").await;
    let other = scenario
        .create_org("Org other errors", "org-other-doc-errors")
        .await;
    let token = scenario.create_token(&org, "author").await;
    let foreign_fields = document_fields(&["name"]);
    let (foreign, _) = scenario.create_document(
        &other,
        "Foreign.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &foreign_fields,
    );
    let missing = poph_types::FileId::generate().to_string();
    let image_fields = document_fields(&[]);
    let (image, _) = scenario.create_document(
        &org,
        "Photo.png",
        "image/png",
        DocumentStatus::Ready,
        None,
        &image_fields,
    );
    let (unsupported, _) = scenario.create_document(
        &org,
        "Locked.pdf",
        "application/pdf",
        DocumentStatus::Unsupported,
        Some(DocumentReason::Encrypted),
        &image_fields,
    );
    let mapped_fields = document_fields(&["name", "accept"]);
    let (document, _) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &mapped_fields,
    );
    let cases: Vec<(String, &str)> = vec![
        (
            document_script(
                "document_flow",
                &foreign,
                &[r#"document_value("name", source = "collect.address")"#],
            ),
            "FLX31",
        ),
        (
            document_script(
                "document_flow",
                &missing,
                &[r#"document_value("name", source = "collect.address")"#],
            ),
            "FLX31",
        ),
        (document_script("document_flow", &image, &[]), "FLX31"),
        (document_script("document_flow", &unsupported, &[]), "FLX31"),
        (
            document_script(
                "document_flow",
                &document,
                &[r#"document_value("name", source = "collect.address")"#],
            ),
            "FLX32",
        ),
        (
            document_script(
                "document_flow",
                &document,
                &[
                    r#"document_value("name", source = "collect.address")"#,
                    r#"document_value("accept", blank = True)"#,
                    r#"document_value("ghost", blank = True)"#,
                ],
            ),
            "FLX32",
        ),
    ];
    for (source, expected) in cases {
        let (status, body) = scenario
            .submit_create(&org, &token, &unique_operation(), &source, "document_flow")
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(code(&body), "invalid_flow");
        let diagnostics = body["details"]["diagnostics"]
            .as_array()
            .expect("diagnostics");
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic["code"] == expected),
            "expected {expected}: {diagnostics:?}"
        );
    }
    let org_id: OrgId = org.parse().expect("org id");
    let flows = scenario
        .store()
        .flows()
        .list(org_id, &FlowFilter { status: None }, Page::with_limit(10))
        .expect("flows");
    assert!(flows.is_empty());

    let valid = document_script(
        "document_flow",
        &document,
        &[
            r#"document_value("name", source = "collect.address")"#,
            r#"document_value("accept", blank = True)"#,
        ],
    );
    let (status, receipt) = scenario
        .submit_create(&org, &token, &unique_operation(), &valid, "document_flow")
        .await;
    assert_eq!(status, StatusCode::CREATED, "{receipt}");
}

#[tokio::test]
async fn delete_and_publish_in_either_order_never_leaves_revision_without_document() {
    let scenario = Scenario::fresh("delete-order").await;
    let org = scenario.create_org("Org order", "org-delete-order").await;
    let token = scenario.create_token(&org, "author").await;
    let org_id: OrgId = org.parse().expect("org id");

    let (file, agent) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &document_fields(&["name"]),
    );
    let source = document_script(
        "document_flow",
        &file,
        &[r#"document_value("name", source = "collect.address")"#],
    );
    let (status, draft) = scenario
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flows"),
            &token,
            Some(json!({ "source": source, "publish": false })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "draft: {draft}");
    let flow_id = draft["id"].as_str().expect("flow id");
    let (status, deleted) = scenario.delete_file(&org, &token, &agent, &file).await;
    assert_eq!(status, StatusCode::OK, "delete first: {deleted}");
    let (status, refused) = scenario
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flows/{flow_id}/publish"),
            &token,
            None,
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert_eq!(code(&refused), "invalid_flow");
    assert!(
        refused["details"]["diagnostics"]
            .as_array()
            .is_some_and(|items| items.iter().any(|diagnostic| diagnostic["code"] == "FLX31"))
    );
    assert!(scenario.revisions(&org, flow_id).is_empty());

    let (file, agent) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &document_fields(&["name"]),
    );
    let source = document_script(
        "document_flow_second",
        &file,
        &[r#"document_value("name", source = "collect.address")"#],
    );
    let (status, receipt) = scenario
        .submit_create(
            &org,
            &token,
            &unique_operation(),
            &source,
            "document_flow_second",
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "publish first: {receipt}");
    let revision_id: RevisionId = receipt["revision"]["id"]
        .as_str()
        .expect("revision id")
        .parse()
        .expect("revision id");
    let (status, blocked) = scenario.delete_file(&org, &token, &agent, &file).await;
    assert_eq!(status, StatusCode::CONFLICT, "publish first: {blocked}");
    assert_eq!(code(&blocked), "document_in_use");
    assert_eq!(
        blocked["details"]["flows"][0]["flow_id"],
        receipt["flow"]["id"]
    );
    let frozen = scenario
        .store()
        .flow_documents()
        .list(org_id, revision_id)
        .expect("frozen documents");
    assert_eq!(frozen.len(), 1);
    assert_eq!(frozen[0].file_id.to_string(), file);
}

#[tokio::test]
async fn publication_transaction_rolls_back_when_the_document_disappears() {
    let scenario = Scenario::fresh("delete-tx").await;
    let org = scenario.create_org("Org tx", "org-delete-tx").await;
    let org_id: OrgId = org.parse().expect("org id");
    let fields = document_fields(&["name"]);
    let (file, agent) = scenario.create_document(
        &org,
        "Proposal.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &fields,
    );
    let file_id: FileId = file.parse().expect("file id");
    let agent_id: AgentId = agent.parse().expect("agent id");
    let source = document_script(
        "document_flow",
        &file,
        &[r#"document_value("name", source = "collect.address")"#],
    );
    let draft = scenario
        .store()
        .flows()
        .create(
            org_id,
            NewFlow {
                slug: "stale_flow".to_owned(),
                name: "Stale flow".to_owned(),
                description: String::new(),
                draft_source: source.clone(),
            },
        )
        .expect("draft flow");
    scenario
        .store()
        .library()
        .delete_audited(org_id, agent_id, file_id, "tester".to_owned())
        .expect("deletes the document");
    let snapshot = NewFlowRevisionDocument {
        component_id: "send_proposal".to_owned(),
        file_id,
        sha256: DOCUMENT_SHA.to_owned(),
        name: "Proposal.pdf".to_owned(),
        fields_json: fields,
    };
    let refused = scenario
        .store()
        .revisions()
        .publish_revision_with_documents(
            org_id,
            draft.id,
            RevisionPublication {
                expected: draft.version,
                source: source.clone(),
                definition_json: "{\"schema_version\":1}".to_owned(),
                schema_version: Some(1),
                resolutions_json: "{}".to_owned(),
                actor_kind: "cli".to_owned(),
                actor_id: None,
            },
            vec![snapshot.clone()],
        );
    assert!(refused.is_err(), "a deleted document cannot be frozen");
    let reloaded = scenario
        .store()
        .flows()
        .get(org_id, draft.id)
        .expect("flow after refusal");
    assert_eq!(reloaded.version, draft.version);
    assert_eq!(reloaded.current_revision, draft.current_revision);
    assert!(scenario.revisions(&org, &draft.id.to_string()).is_empty());

    let (second_file, _) = scenario.create_document(
        &org,
        "Second.pdf",
        "application/pdf",
        DocumentStatus::Ready,
        None,
        &document_fields(&["name"]),
    );
    let second_id: FileId = second_file.parse().expect("second file id");
    let second_agent: AgentId = scenario
        .store()
        .library()
        .by_id(org_id, second_id)
        .expect("second file")
        .agent_id;
    scenario
        .store()
        .library()
        .delete_audited(org_id, second_agent, second_id, "tester".to_owned())
        .expect("deletes the second document");
    let publication = scenario.store().flow_publications().publish_with_documents(
        org_id,
        10,
        poph_store::NewFlowPublication {
            operation_id: unique_operation(),
            request_digest: "digest".to_owned(),
            source: source.clone(),
            source_sha256: sha256_of_source(&source),
            definition_json: "{\"schema_version\":1}".to_owned(),
            schema_version: 1,
            resolutions_json: "{}".to_owned(),
            warnings_json: "[]".to_owned(),
            name: "Stale flow".to_owned(),
            description: String::new(),
            actor_kind: "cli".to_owned(),
            actor_id: None,
            target: poph_store::PublicationTarget::Create {
                slug: "stale_create_flow".to_owned(),
            },
        },
        vec![NewFlowRevisionDocument {
            component_id: "send_proposal".to_owned(),
            file_id: second_id,
            sha256: DOCUMENT_SHA.to_owned(),
            name: "Second.pdf".to_owned(),
            fields_json: document_fields(&["name"]),
        }],
    );
    assert!(publication.is_err(), "the create rolls back as a whole");
    let flows = scenario
        .store()
        .flows()
        .list(org_id, &FlowFilter { status: None }, Page::with_limit(10))
        .expect("flows");
    assert_eq!(flows.len(), 1);
}

#[tokio::test]
async fn concurrent_delete_and_publish_keep_every_revision_with_its_frozen_document() {
    let scenario = Scenario::fresh("delete-race").await;
    let org = scenario.create_org("Org race", "org-delete-race").await;
    let org_id: OrgId = org.parse().expect("org id");
    let fields = document_fields(&["name"]);
    for index in 0..8 {
        let (file, agent) = scenario.create_document(
            &org,
            "Proposal.pdf",
            "application/pdf",
            DocumentStatus::Ready,
            None,
            &fields,
        );
        let file_id: FileId = file.parse().expect("file id");
        let agent_id: AgentId = agent.parse().expect("agent id");
        let source = document_script(
            "document_flow",
            &file,
            &[r#"document_value("name", source = "collect.address")"#],
        );
        let flow = scenario
            .store()
            .flows()
            .create(
                org_id,
                NewFlow {
                    slug: format!("race_{index}"),
                    name: "Race flow".to_owned(),
                    description: String::new(),
                    draft_source: source.clone(),
                },
            )
            .expect("flow");
        let snapshot = NewFlowRevisionDocument {
            component_id: "send_proposal".to_owned(),
            file_id,
            sha256: DOCUMENT_SHA.to_owned(),
            name: "Proposal.pdf".to_owned(),
            fields_json: fields.clone(),
        };
        let barrier = std::sync::Barrier::new(2);
        let (published, deleted) = std::thread::scope(|scope| {
            let publish = scope.spawn(|| {
                barrier.wait();
                scenario
                    .store()
                    .revisions()
                    .publish_revision_with_documents(
                        org_id,
                        flow.id,
                        RevisionPublication {
                            expected: flow.version,
                            source: source.clone(),
                            definition_json: "{\"schema_version\":1}".to_owned(),
                            schema_version: Some(1),
                            resolutions_json: "{}".to_owned(),
                            actor_kind: "cli".to_owned(),
                            actor_id: None,
                        },
                        vec![snapshot.clone()],
                    )
            });
            let delete = scope.spawn(|| {
                barrier.wait();
                scenario.store().library().delete_audited(
                    org_id,
                    agent_id,
                    file_id,
                    "tester".to_owned(),
                )
            });
            (
                publish.join().expect("publish thread"),
                delete.join().expect("delete thread"),
            )
        });
        assert!(deleted.is_ok(), "the delete thread finishes");
        let revisions = scenario
            .store()
            .revisions()
            .list(org_id, flow.id, None, 50)
            .expect("revisions");
        for revision in &revisions {
            let frozen = scenario
                .store()
                .flow_documents()
                .list(org_id, revision.id)
                .expect("frozen documents");
            assert_eq!(
                frozen.len(),
                1,
                "revision {} published without its frozen document",
                revision.number
            );
            assert_eq!(frozen[0].file_id, file_id);
        }
        if published.is_ok() {
            assert_eq!(revisions.len(), 1);
        } else {
            assert!(revisions.is_empty());
        }
    }
}
