use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_files::FileConfig;
use poph_server::ServerState;
use poph_store::{
    ExecutionStart, ExecutionState, FlowChange, NewAgent, NewConversation, NewFlow,
    NewFlowRevisionDocument, NewLibraryFile, RevisionPublication, Status, Store,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{EventActor, ExecutionStatus, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::header::HeaderMap;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_test-global-document-fields";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("hash argon2")
        .to_string()
}

fn fixture(relative: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(relative);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {relative}: {error}"))
}

fn mixed_pdf() -> Vec<u8> {
    fixture("documents/mixed.pdf")
}

fn fake_pdf() -> Vec<u8> {
    fixture("documents/fake.pdf")
}

fn real_extractor_path() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(target) = std::env::var("CARGO_TARGET_DIR") {
        candidates.push(PathBuf::from(target).join("debug").join("poph-extractor"));
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(folder) = executable.parent()
    {
        candidates.push(folder.join("poph-extractor"));
        if let Some(profile) = folder.parent() {
            candidates.push(profile.join("poph-extractor"));
        }
    }
    if let Some(manifest) = option_env!("CARGO_MANIFEST_DIR")
        && let Some(root) = Path::new(manifest).ancestors().nth(2)
    {
        candidates.push(root.join("target").join("debug").join("poph-extractor"));
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            panic!(
                "poph-extractor binary not found; build the poph-files crate before running this test"
            )
        })
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    blobs: PathBuf,
    store: Arc<Store>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-document-fields-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7496;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");
        let blobs = config.blobs();
        let mut files = FileConfig::default(&blobs);
        files.extractor_path = Some(real_extractor_path());
        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_files(files);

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
            folder,
            blobs,
            store,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
        let started = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = self.client.request(method, self.url(path));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.bytes().await.expect("response body").to_vec();
        (status, headers, bytes)
    }

    async fn ask(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        let (status, _, bytes) = self.send(method, path, token, body, if_match).await;
        (status, json_of(&bytes))
    }

    async fn create_org(&self, name: &str, slug: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": name, "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    async fn create_token(&self, org: &str, label: &str, level: Option<&str>) -> String {
        let mut payload = json!({ "label": label });
        if let Some(level) = level {
            payload["access_level"] = json!(level);
        }
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(payload),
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
                Some(json!({ "name": format!("Agent {slug}"), "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create agent: {body}");
        body["id"].as_str().expect("agent id").to_owned()
    }

    async fn upload(
        &self,
        org: &str,
        agent: &str,
        token: &str,
        filename: &str,
        bytes: &[u8],
    ) -> Value {
        let response = self
            .client
            .post(self.url(&format!(
                "/admin/v1/orgs/{org}/agents/{agent}/files?filename={filename}"
            )))
            .bearer_auth(token)
            .header("content-type", "application/octet-stream")
            .body(bytes.to_vec())
            .send()
            .await
            .expect("upload HTTP");
        let status = response.status();
        let body: Value = response.json().await.expect("upload JSON");
        assert_eq!(status, StatusCode::CREATED, "upload: {body}");
        body
    }

    fn library_pdf(&self, org: &str, agent: &str, name: &str, bytes: &[u8]) -> String {
        let org_id: OrgId = org.parse().expect("org id");
        let written = poph_files::blob::write(&self.blobs, org_id, bytes).expect("blob");
        self.store
            .library()
            .create(
                org_id,
                NewLibraryFile {
                    agent_id: agent.parse().expect("agent id"),
                    name: name.to_owned(),
                    description: String::new(),
                    mime: "application/pdf".to_owned(),
                    size_bytes: bytes.len() as u64,
                    sha256: written.sha256.clone(),
                    blob_path: format!("{org_id}/{}", written.sha256),
                },
            )
            .expect("library file")
            .id
            .to_string()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn json_of(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn header(headers: &HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("header `{name}` missing"))
        .to_str()
        .expect("ASCII header")
        .to_owned()
}

fn fields_path(org: &str, agent: &str, file: &str) -> String {
    format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}/fields")
}

fn valid_fields() -> Value {
    json!([
        {
            "key": "nome",
            "label": "Name",
            "type": "text",
            "page": 1,
            "x": 0.12,
            "y": 0.31,
            "w": 0.4,
            "h": 0.05
        },
        {
            "key": "aceite",
            "label": "Accept",
            "type": "boolean",
            "page": 2,
            "x": 0.1,
            "y": 0.1,
            "w": 0.05,
            "h": 0.03
        }
    ])
}

#[allow(clippy::too_many_arguments)]
fn field(key: &str, label: &str, kind: &str, page: u32, x: f64, y: f64, w: f64, h: f64) -> Value {
    json!({
        "key": key,
        "label": label,
        "type": kind,
        "page": page,
        "x": x,
        "y": y,
        "w": w,
        "h": h
    })
}

#[tokio::test]
async fn first_read_inspects_and_stores_the_template() {
    let s = Scenario::new("inspect").await;
    let org = s.create_org("Inspect Org", "inspect-org").await;
    let token = s.create_token(&org, "org", None).await;
    let agent = s.create_agent(&org, &token, "inspect-agent").await;
    let file = s.library_pdf(&org, &agent, "proposal.pdf", &mixed_pdf());

    let path = fields_path(&org, &agent, &file);
    let (status, headers, bytes) = s.send(Method::GET, &path, &token, None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(header(&headers, "etag"), "\"1\"");
    let body = json_of(&bytes);
    assert_eq!(body["version"], json!(1));
    assert_eq!(body["status"], json!("ready"));
    assert!(body["reason"].is_null());
    assert_eq!(body["signed"], json!(false));
    assert_eq!(body["fields"], json!([]));
    assert_eq!(body["used_by"], json!([]));
    let pages = body["pages"].as_array().expect("pages");
    assert_eq!(pages.len(), 6);
    assert_eq!(pages[0]["number"], json!(1));
    assert_eq!(pages[0]["width"], json!(595.0));
    assert_eq!(pages[0]["height"], json!(842.0));
    assert_eq!(pages[2]["width"], json!(842.0));

    let org_id: OrgId = org.parse().unwrap();
    let file_id = file.parse().unwrap();
    let stored = s
        .store
        .document_templates()
        .get(org_id, file_id)
        .expect("read template")
        .expect("template stored");
    assert_eq!(stored.version, 1);
    assert_eq!(stored.status.as_text(), "ready");

    let (status, headers, bytes) = s.send(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, "etag"), "\"1\"");
    assert_eq!(json_of(&bytes)["version"], json!(1));

    let fake = s.library_pdf(&org, &agent, "broken.pdf", &fake_pdf());
    let (status, headers, bytes) = s
        .send(
            Method::GET,
            &fields_path(&org, &agent, &fake),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(header(&headers, "etag"), "\"1\"");
    let body = json_of(&bytes);
    assert_eq!(body["status"], json!("unsupported"));
    assert_eq!(body["reason"], json!("not_pdf"));
    assert_eq!(body["pages"], json!([]));
    assert_eq!(body["fields"], json!([]));
}

#[tokio::test]
async fn save_requires_if_match_and_validates_fields() {
    let s = Scenario::new("save").await;
    let org = s.create_org("Save Org", "save-org").await;
    let token = s.create_token(&org, "org", None).await;
    let agent = s.create_agent(&org, &token, "save-agent").await;
    let file = s.library_pdf(&org, &agent, "proposal.pdf", &mixed_pdf());
    let path = fields_path(&org, &agent, &file);

    let (status, _) = s.ask(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = s
        .ask(
            Method::PUT,
            &path,
            &token,
            Some(json!({ "fields": valid_fields() })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{body}");
    assert_eq!(body["code"], json!("precondition_required"));

    let (status, headers, bytes) = s
        .send(
            Method::PUT,
            &path,
            &token,
            Some(json!({ "fields": valid_fields() })),
            Some(1),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(header(&headers, "etag"), "\"2\"");
    let body = json_of(&bytes);
    assert_eq!(body["version"], json!(2));
    assert_eq!(body["status"], json!("ready"));
    assert_eq!(body["fields"].as_array().map(Vec::len), Some(2));
    assert_eq!(body["fields"][0]["key"], json!("nome"));
    assert_eq!(body["fields"][1]["type"], json!("boolean"));

    let (status, headers, bytes) = s.send(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, "etag"), "\"2\"");
    assert_eq!(json_of(&bytes)["version"], json!(2));

    let (status, body) = s
        .ask(
            Method::PUT,
            &path,
            &token,
            Some(json!({ "fields": valid_fields() })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED, "{body}");
    assert_eq!(body["code"], json!("version_conflict"));
    assert_eq!(body["details"]["expected_version"], json!(1));
    assert_eq!(body["details"]["current_version"], json!(2));

    let over_limit: Vec<Value> = (0..101)
        .map(|index| {
            field(
                &format!("field_{index}"),
                &format!("Field {index}"),
                "text",
                1,
                0.1,
                0.1,
                0.2,
                0.05,
            )
        })
        .collect();
    let invalid = vec![
        (
            "outside page",
            vec![field("a", "A", "text", 1, 0.9, 0.1, 0.2, 0.05)],
        ),
        (
            "negative",
            vec![field("a", "A", "text", 1, -0.1, 0.1, 0.2, 0.05)],
        ),
        (
            "zero width",
            vec![field("a", "A", "boolean", 1, 0.1, 0.1, 0.0, 0.05)],
        ),
        (
            "duplicate key",
            vec![
                field("a", "A", "text", 1, 0.1, 0.1, 0.2, 0.05),
                field("a", "B", "text", 1, 0.1, 0.2, 0.2, 0.05),
            ],
        ),
        (
            "invalid key",
            vec![field("Nome!", "Name", "text", 1, 0.1, 0.1, 0.2, 0.05)],
        ),
        (
            "empty label",
            vec![field("a", "   ", "text", 1, 0.1, 0.1, 0.2, 0.05)],
        ),
        (
            "duplicate label",
            vec![
                field("a", "Name", "text", 1, 0.1, 0.1, 0.2, 0.05),
                field("b", "name", "text", 1, 0.1, 0.2, 0.2, 0.05),
            ],
        ),
        (
            "unknown page",
            vec![field("a", "A", "text", 99, 0.1, 0.1, 0.2, 0.05)],
        ),
        (
            "bad type",
            vec![field("a", "A", "date", 1, 0.1, 0.1, 0.2, 0.05)],
        ),
        ("too many fields", over_limit),
    ];
    for (label, fields) in invalid {
        let (status, body) = s
            .ask(
                Method::PUT,
                &path,
                &token,
                Some(json!({ "fields": fields })),
                Some(2),
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{label}: {body}");
        assert_eq!(
            body["code"],
            json!("invalid_document_fields"),
            "{label}: {body}"
        );
    }

    let (status, _, bytes) = s.send(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&bytes)["version"], json!(2));
    assert_eq!(json_of(&bytes)["fields"].as_array().map(Vec::len), Some(2));

    let org_id: OrgId = org.parse().unwrap();
    let audits = s
        .store
        .audit()
        .list(org_id, poph_store::Page::default())
        .expect("audit");
    let updated = audits
        .iter()
        .filter(|entry| entry.action == "update" && entry.entity == "document_template")
        .count();
    assert_eq!(updated, 1, "one audited update: {audits:?}");
}

#[tokio::test]
async fn preview_generates_pdf_without_writing_and_reports_text_does_not_fit() {
    let s = Scenario::new("preview").await;
    let org = s.create_org("Preview Org", "preview-org").await;
    let token = s.create_token(&org, "org", None).await;
    let agent = s.create_agent(&org, &token, "preview-agent").await;
    let pdf = mixed_pdf();
    let sha = poph_files::blob::sha256_hex(&pdf);
    let file = s.library_pdf(&org, &agent, "proposal.pdf", &pdf);
    let path = format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}/fields/preview");

    let fields = vec![
        field("nome", "Name", "text", 1, 0.1, 0.1, 0.8, 0.08),
        field("aceite", "Accept", "boolean", 1, 0.1, 0.25, 0.05, 0.03),
    ];
    let (status, headers, bytes) = s
        .send(
            Method::POST,
            &path,
            &token,
            Some(json!({
                "fields": fields,
                "values": { "nome": "Ada Lovelace", "aceite": true }
            })),
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    assert_eq!(header(&headers, "content-type"), "application/pdf");
    assert!(bytes.starts_with(b"%PDF-"), "PDF signature");

    let org_id: OrgId = org.parse().unwrap();
    let file_id = file.parse().unwrap();
    assert!(
        s.store
            .document_templates()
            .get(org_id, file_id)
            .expect("read template")
            .is_none(),
        "preview must not store a template"
    );
    let org_blobs: Vec<_> = fs::read_dir(s.blobs.join(&org))
        .expect("blob folder")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(org_blobs, vec![sha], "preview must not write a blob");

    let too_big = vec![
        field("big", "Big", "text", 1, 0.1, 0.2, 0.02, 0.01),
        field("other", "Other", "text", 1, 0.1, 0.3, 0.02, 0.01),
    ];
    let (status, body) = s
        .ask(
            Method::POST,
            &path,
            &token,
            Some(json!({
                "fields": too_big,
                "values": {
                    "big": "This text is far too large for such a tiny field area",
                    "other": "Another impossible value for the second tiny field"
                }
            })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], json!("text_does_not_fit"));
    assert_eq!(body["details"]["fields"], json!(["big", "other"]));

    let (status, body) = s
        .ask(
            Method::POST,
            &path,
            &token,
            Some(json!({
                "fields": [field("a", "A", "text", 1, 0.9, 0.1, 0.2, 0.05)],
                "values": {}
            })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], json!("invalid_document_fields"));

    let fake = s.library_pdf(&org, &agent, "broken.pdf", &fake_pdf());
    let (status, body) = s
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/files/{fake}/fields/preview"),
            &token,
            Some(json!({ "fields": [], "values": {} })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], json!("document_unsupported"));
    assert_eq!(body["details"]["reason"], json!("not_pdf"));
    assert!(
        s.store
            .document_templates()
            .get(org_id, fake.parse().unwrap())
            .expect("read template")
            .is_none()
    );
}

#[tokio::test]
async fn read_only_token_cannot_save_and_reserved_agent_is_refused() {
    let s = Scenario::new("authz").await;
    let org = s.create_org("Authz Org", "authz-org").await;
    let token = s.create_token(&org, "admin", None).await;
    let reader = s.create_token(&org, "reader", Some("read")).await;
    let agent = s.create_agent(&org, &token, "authz-agent").await;
    let file = s.library_pdf(&org, &agent, "proposal.pdf", &mixed_pdf());
    let path = fields_path(&org, &agent, &file);

    let (status, _) = s.ask(Method::GET, &path, &reader, None, None).await;
    assert_eq!(status, StatusCode::OK, "read level reads fields");
    let (status, _) = s
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/documents"),
            &reader,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "read level lists documents");

    let (status, body) = s
        .ask(
            Method::PUT,
            &path,
            &reader,
            Some(json!({ "fields": [] })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["code"], json!("forbidden"));
    let (status, body) = s
        .ask(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}/fields/preview"),
            &reader,
            Some(json!({ "fields": [], "values": {} })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let org_id: OrgId = org.parse().unwrap();
    let reserved = s
        .store
        .agents()
        .create(
            org_id,
            NewAgent {
                name: "Reserved".to_owned(),
                slug: poph_store::SLUG_NO_ASSISTANT.to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("reserved agent");
    let reserved_id = reserved.id.to_string();
    for (method, suffix, body) in [
        (Method::GET, "", None),
        (Method::PUT, "", Some(json!({ "fields": [] }))),
        (
            Method::POST,
            "/preview",
            Some(json!({ "fields": [], "values": {} })),
        ),
    ] {
        let path = format!("/admin/v1/orgs/{org}/agents/{reserved_id}/files/{file}/fields{suffix}");
        let (status, response) = s.ask(method, &path, &token, body, Some(1)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {response}");
    }
}

#[tokio::test]
async fn documents_list_searches_paginates_and_isolates() {
    let s = Scenario::new("documents").await;
    let org = s.create_org("Documents Org", "documents-org").await;
    let token = s.create_token(&org, "org", None).await;
    let other_org = s.create_org("Other Org", "documents-other").await;
    let other_token = s.create_token(&other_org, "other", None).await;
    let agent_a = s.create_agent(&org, &token, "support-agent").await;
    let agent_b = s.create_agent(&org, &token, "sales-agent").await;
    let proposal = s.library_pdf(&org, &agent_a, "Proposal.pdf", &mixed_pdf());
    let contract = s.library_pdf(&org, &agent_b, "Contract.pdf", &mixed_pdf());
    let image = s.upload(&org, &agent_a, &token, "logo.png", PNG).await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let broken = s.library_pdf(&org, &agent_a, "Broken scan.pdf", &fake_pdf());

    let route = format!("/admin/v1/orgs/{org}/documents");
    let (status, _, bytes) = s.send(Method::GET, &route, &token, None, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&bytes)
    );
    let body = json_of(&bytes);
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 3, "{body}");
    assert!(items.iter().all(|item| item["id"] != json!(image)));
    let proposal_item = items
        .iter()
        .find(|item| item["name"] == json!("Proposal.pdf"))
        .expect("proposal item");
    assert_eq!(proposal_item["agent"]["id"], json!(agent_a));
    assert_eq!(proposal_item["agent"]["name"], json!("Agent support-agent"));
    assert_eq!(proposal_item["status"], json!("ready"));
    assert_eq!(proposal_item["version"], json!(0));
    assert_eq!(proposal_item["fields"], json!([]));
    let ids: Vec<String> = items
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "ordered by id");

    let fields = json!([{
        "key": "nome",
        "label": "Name",
        "type": "text",
        "page": 1,
        "x": 0.1,
        "y": 0.1,
        "w": 0.4,
        "h": 0.05
    }]);
    let proposal_fields = fields_path(&org, &agent_a, &proposal);
    let (status, _) = s
        .ask(Method::GET, &proposal_fields, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = s
        .ask(
            Method::PUT,
            &proposal_fields,
            &token,
            Some(json!({ "fields": fields })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = s
        .ask(
            Method::GET,
            &format!("{route}/{proposal}"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], json!(proposal));
    assert_eq!(body["status"], json!("ready"));
    assert_eq!(body["version"], json!(2));
    assert_eq!(
        body["fields"],
        json!([{ "key": "nome", "label": "Name", "type": "text", "page": 1 }])
    );

    let (status, body) = s
        .ask(
            Method::GET,
            &fields_path(&org, &agent_a, &broken),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], json!("unsupported"));
    let (status, body) = s
        .ask(
            Method::GET,
            &format!("{route}/{broken}"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], json!("unsupported"));
    assert_eq!(body["version"], json!(1));
    assert_eq!(body["fields"], json!([]));

    let (status, body) = s
        .ask(
            Method::GET,
            &format!("{route}?search=PROPOSAL"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(proposal));

    let (status, body) = s
        .ask(
            Method::GET,
            &format!("{route}?search=SALES"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(contract));

    let (status, body) = s
        .ask(
            Method::GET,
            &format!("{route}?search=no-such-document"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"], json!([]));
    assert!(body["next_cursor"].is_null());

    let (status, body) = s
        .ask(Method::GET, &format!("{route}?limit=1"), &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let first = body["items"].as_array().unwrap();
    assert_eq!(first.len(), 1);
    let mut seen = vec![first[0]["id"].as_str().unwrap().to_owned()];
    let mut cursor = body["next_cursor"]
        .as_str()
        .expect("next cursor")
        .to_owned();
    assert_eq!(cursor, seen[0]);
    for _ in 0..5 {
        let (status, body) = s
            .ask(
                Method::GET,
                &format!("{route}?limit=1&cursor={cursor}"),
                &token,
                None,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let items = body["items"].as_array().unwrap();
        if items.is_empty() {
            assert!(body["next_cursor"].is_null());
            break;
        }
        let id = items[0]["id"].as_str().unwrap().to_owned();
        assert!(!seen.contains(&id), "repeated document in pagination");
        seen.push(id);
        match body["next_cursor"].as_str() {
            Some(next) => cursor = next.to_owned(),
            None => break,
        }
    }
    seen.sort();
    let mut expected = vec![proposal.clone(), contract.clone(), broken.clone()];
    expected.sort();
    assert_eq!(seen, expected);

    let missing = poph_types::FileId::generate();
    let (status, body) = s
        .ask(Method::GET, &format!("{route}/{image}"), &token, None, None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _) = s
        .ask(
            Method::GET,
            &format!("{route}/{missing}"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = s
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{other_org}/documents"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = s
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/documents/{proposal}"),
            &other_token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, body) = s
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{other_org}/documents/{proposal}"),
            &other_token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = s
        .ask(
            Method::GET,
            &format!("/admin/v1/orgs/{other_org}/documents"),
            &other_token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"], json!([]));
}

#[tokio::test]
async fn delete_is_blocked_when_document_is_in_use() {
    let s = Scenario::new("delete").await;
    let org = s.create_org("Delete Org", "delete-org").await;
    let token = s.create_token(&org, "org", None).await;
    let agent = s.create_agent(&org, &token, "delete-agent").await;
    let pdf = mixed_pdf();
    let sha = poph_files::blob::sha256_hex(&pdf);
    let file = s.library_pdf(&org, &agent, "Proposal.pdf", &pdf);
    let org_id: OrgId = org.parse().unwrap();
    let agent_id = agent.parse().unwrap();
    let file_id = file.parse().unwrap();

    let path = fields_path(&org, &agent, &file);
    let (status, _) = s.ask(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = s
        .ask(
            Method::PUT,
            &path,
            &token,
            Some(json!({ "fields": valid_fields() })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let flow = s
        .store
        .flows()
        .create(
            org_id,
            NewFlow {
                slug: "proposal_flow".to_owned(),
                name: "Proposal flow".to_owned(),
                description: String::new(),
                draft_source: String::new(),
            },
        )
        .expect("flow");
    let revision = s
        .store
        .revisions()
        .publish_revision(
            org_id,
            flow.id,
            RevisionPublication {
                expected: flow.version,
                source: "flow()".to_owned(),
                definition_json: "{}".to_owned(),
                schema_version: Some(1),
                resolutions_json: "{}".to_owned(),
                actor_kind: "admin_token".to_owned(),
                actor_id: None,
            },
        )
        .expect("revision");
    s.store
        .flow_documents()
        .save(
            org_id,
            revision.id,
            vec![NewFlowRevisionDocument {
                component_id: "send_proposal".to_owned(),
                file_id,
                sha256: sha,
                name: "Proposal.pdf".to_owned(),
                fields_json: "[]".to_owned(),
            }],
        )
        .expect("snapshot");
    s.store
        .flows()
        .release(org_id, agent_id, flow.id)
        .expect("release flow");

    let delete_path = format!("/admin/v1/orgs/{org}/agents/{agent}/files/{file}");
    let (status, body) = s
        .ask(Method::DELETE, &delete_path, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], json!("document_in_use"));
    assert_eq!(
        body["details"]["flows"],
        json!([{ "flow_id": flow.id.to_string(), "name": "Proposal flow" }])
    );

    let conversation = s
        .store
        .conversations()
        .create(
            org_id,
            NewConversation {
                agent_id,
                integration_id: None,
                channel: "console".to_owned(),
                external_peer: Some("peer-1".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation");
    let case = s
        .store
        .cases()
        .by_conversation(org_id, conversation.id)
        .expect("case query")
        .expect("conversation case")
        .id;
    s.store
        .executions()
        .start_execution(
            org_id,
            ExecutionStart {
                case,
                flow: flow.id,
                revision: revision.id,
                actor: EventActor::System,
                actor_ref: None,
                jev_decision: None,
                initial_state: ExecutionState {
                    status: ExecutionStatus::Active,
                    current_node: "start".to_owned(),
                    data_json: "{}".to_owned(),
                    acting_actors: Vec::new(),
                    result: None,
                    reason: None,
                },
                inbound_effects: Vec::new(),
                idempotency_key: None,
            },
        )
        .expect("execution");

    let current = s.store.flows().get(org_id, flow.id).expect("flow");
    s.store
        .flows()
        .update(
            org_id,
            flow.id,
            current.version,
            FlowChange {
                status: Some(Status::Inactive),
                ..FlowChange::default()
            },
        )
        .expect("deactivate flow");

    let (status, body) = s
        .ask(Method::DELETE, &delete_path, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "active execution: {body}");
    assert_eq!(body["code"], json!("document_in_use"));
    assert_eq!(body["details"]["flows"].as_array().map(Vec::len), Some(1));

    let (status, body) = s.ask(Method::GET, &path, &token, None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["version"],
        json!(2),
        "blocked delete keeps the template"
    );

    let spare = s.library_pdf(&org, &agent, "Spare.pdf", &mixed_pdf());
    let spare_fields = fields_path(&org, &agent, &spare);
    let (status, _) = s.ask(Method::GET, &spare_fields, &token, None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = s
        .ask(
            Method::PUT,
            &spare_fields,
            &token,
            Some(json!({ "fields": valid_fields() })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let spare_delete = format!("/admin/v1/orgs/{org}/agents/{agent}/files/{spare}");
    let (status, body) = s
        .ask(Method::DELETE, &spare_delete, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["deleted"], json!(true));
    let spare_id: poph_types::FileId = spare.parse().unwrap();
    assert!(
        s.store
            .document_templates()
            .get(org_id, spare_id)
            .expect("template")
            .is_none(),
        "the fields follow the file"
    );
    assert!(s.store.library().get(org_id, agent_id, spare_id).is_err());
}
