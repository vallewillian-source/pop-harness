use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    ConversationStatus, NewAgent, NewCategory, NewKnowledgeGroup, NewLibraryFile, NewOrg, Page,
    Store,
};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT: &str = "tenant-a";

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

    fn token(&self, subject: &str, auth_time: Option<i64>) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": TENANT,
            "roles": ["operator"],
            "scope": [],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 600,
        });
        if let Some(auth_time) = auth_time {
            claims["auth_time"] = json!(auth_time);
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn external_config(jwks_file: PathBuf) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        platform_scopes: BTreeSet::new(),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct Scenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    signer: Signer,
    org: poph_types::OrgId,
    agent: poph_types::AgentId,
    blobs: PathBuf,
    folder: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-assistant-tray-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7485;
        config.auth.mode = AuthMode::External;
        config.auth.external = external_config(jwks);
        config.assistant.enabled = true;
        config.assistant.model = Some("assistant-model".to_owned());
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Assistant Org".to_owned(),
                    slug: "assistant-org".to_owned(),
                    config_json: "{}".to_owned(),
                },
                Some(TENANT.to_owned()),
            )
            .expect("org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Tray importer".to_owned(),
                    slug: "tray-importer".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent")
            .id;
        let server_state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, server_state, async {
                let _ = signal.await;
            })
            .await;
        });
        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("http client"),
            store,
            signer,
            org,
            agent,
            blobs,
            folder,
            shutdown: Some(shutdown),
        };
        scenario.wait_boot().await;
        scenario
    }

    async fn wait_boot(&self) {
        let start = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn token(&self, subject: &str) -> String {
        self.signer.token(subject, Some(now_seconds()))
    }

    fn fresh_token(&self, subject: &str) -> String {
        self.signer.token(subject, Some(now_seconds()))
    }

    fn stale_token(&self, subject: &str) -> String {
        self.signer.token(subject, Some(now_seconds() - 1_000))
    }

    fn token_without_auth_time(&self, subject: &str) -> String {
        self.signer.token(subject, None)
    }

    fn root(&self) -> String {
        format!("{}/admin/v1/orgs/{}/assistant", self.base, self.org)
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.root()));
        request = request.bearer_auth(token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("http request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn create_thread(&self, token: &str) -> Value {
        let (status, thread) = self
            .request(
                Method::POST,
                "/threads",
                token,
                Some(json!({ "title": "Tray thread" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{thread}");
        thread
    }

    async fn create_item(&self, token: &str, thread: &str, body: Value) -> Value {
        let (status, item) = self
            .request(
                Method::POST,
                &format!("/threads/{thread}/tray"),
                token,
                Some(body),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{item}");
        item
    }

    async fn approve(&self, token: &str, thread: &str, items: &[&str]) -> (StatusCode, Value) {
        self.request(
            Method::POST,
            &format!("/threads/{thread}/tray/approve"),
            token,
            Some(json!({ "items": items })),
        )
        .await
    }

    fn add_file(&self, content: &[u8]) -> poph_types::FileId {
        let written = poph_files::blob::write(&self.blobs, self.org, content).expect("blob");
        let blob_path = written
            .path
            .strip_prefix(&self.blobs)
            .expect("blob path")
            .to_string_lossy()
            .replace('\\', "/");
        self.store
            .library()
            .create(
                self.org,
                NewLibraryFile {
                    agent_id: self.agent,
                    name: "import.json".to_owned(),
                    description: String::new(),
                    mime: "application/json".to_owned(),
                    size_bytes: content.len() as u64,
                    sha256: written.sha256,
                    blob_path,
                },
            )
            .expect("file")
            .id
    }

    fn add_group(&self) -> poph_types::KnowledgeGroupId {
        self.store
            .knowledge()
            .create_group(
                self.org,
                NewKnowledgeGroup {
                    name: format!("Group {}", now_seconds()),
                    description: String::new(),
                },
            )
            .expect("group")
            .id
    }

    fn add_category(&self) -> poph_types::ProductCategoryId {
        self.store
            .categories()
            .create(
                self.org,
                NewCategory {
                    name: format!("Category {}", now_seconds()),
                    description: String::new(),
                },
            )
            .expect("category")
            .id
    }

    fn knowledge_items(&self, group: poph_types::KnowledgeGroupId) -> usize {
        self.store
            .knowledge()
            .list_items(self.org, group, Page::default())
            .expect("items")
            .len()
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

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64
}

fn item_body(kind: &str, summary: &str) -> Value {
    json!({
        "kind": kind,
        "summary": summary,
        "payload": {},
        "risk": "R1",
        "destructive": false,
    })
}

#[tokio::test]
async fn creates_lists_and_deletes_a_tray_item() {
    let c = Scenario::new("lifecycle").await;
    let token = c.token("user-a");
    let thread = c.create_thread(&token).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let item = c
        .create_item(&token, &thread_id, item_body("ui", "Save instructions"))
        .await;
    let item_id = item["id"].as_str().expect("item").to_owned();
    assert_eq!(item["state"], "pending");
    assert_eq!(item["kind"], "ui");
    assert!(item["payload"]["conversation_version"].is_number());

    let (status, page) = c
        .request(
            Method::GET,
            &format!("/threads/{thread_id}/tray"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["items"].as_array().expect("items").len(), 1);

    let (status, removed) = c
        .request(
            Method::DELETE,
            &format!("/threads/{thread_id}/tray/{item_id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(removed["removed"], true);

    let (status, page) = c
        .request(
            Method::GET,
            &format!("/threads/{thread_id}/tray"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert!(page["items"].as_array().expect("items").is_empty());
}

#[tokio::test]
async fn another_user_thread_answers_404() {
    let c = Scenario::new("owner").await;
    let owner = c.token("user-a");
    let other = c.token("user-b");
    let thread = c.create_thread(&owner).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();

    let (status, error) = c
        .request(
            Method::GET,
            &format!("/threads/{thread_id}/tray"),
            &other,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");

    let (status, error) = c
        .request(
            Method::POST,
            &format!("/threads/{thread_id}/tray"),
            &other,
            Some(item_body("ui", "Archive assistant")),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
}

#[tokio::test]
async fn approve_two_items_in_order() {
    let c = Scenario::new("order").await;
    let token = c.token("user-a");
    let thread = c.create_thread(&token).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let first = c
        .create_item(&token, &thread_id, item_body("ui", "First"))
        .await;
    let second = c
        .create_item(&token, &thread_id, item_body("ui", "Second"))
        .await;
    let first_id = first["id"].as_str().expect("first").to_owned();
    let second_id = second["id"].as_str().expect("second").to_owned();

    let (status, approved) = c
        .approve(&token, &thread_id, &[&first_id, &second_id])
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["applied"], 2);
    let items = approved["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item["state"] == "applied"));

    let audit = c.store.audit().list(c.org, Page::default()).expect("audit");
    let trail: Vec<String> = audit
        .iter()
        .rev()
        .filter(|entry| entry.action == "assistant_tray_apply")
        .map(|entry| entry.entity_id.clone().unwrap_or_default())
        .collect();
    assert_eq!(trail, vec![first_id, second_id]);
}

#[tokio::test]
async fn a_second_approve_is_a_noop() {
    let c = Scenario::new("idempotent").await;
    let token = c.token("user-a");
    let thread = c.create_thread(&token).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let group = c.add_group();
    let file = c.add_file(br#"[{"title":"First","content":"One row"}]"#);
    let item = c
        .create_item(
            &token,
            &thread_id,
            json!({
                "kind": "server",
                "summary": "Import one knowledge item",
                "payload": {
                    "operation": "knowledge_import",
                    "file_id": file.to_string(),
                    "group_id": group.to_string(),
                },
                "risk": "R2",
                "destructive": false,
            }),
        )
        .await;
    let item_id = item["id"].as_str().expect("item").to_owned();

    let (status, first) = c.approve(&token, &thread_id, &[&item_id]).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["applied"], 1);
    assert_eq!(c.knowledge_items(group), 1);

    let (status, second) = c.approve(&token, &thread_id, &[&item_id]).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["applied"], 0);
    assert_eq!(second["items"][0]["state"], "applied");
    assert_eq!(c.knowledge_items(group), 1);
}

#[tokio::test]
async fn destructive_without_a_fresh_auth_time_is_refused() {
    let c = Scenario::new("reauth").await;
    let missing = c.token_without_auth_time("user-a");
    let stale = c.stale_token("user-a");
    let thread = c.create_thread(&missing).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let group = c.add_group();
    let file = c.add_file(br#"[{"title":"First","content":"One row"}]"#);
    let item = c
        .create_item(
            &missing,
            &thread_id,
            json!({
                "kind": "server",
                "summary": "Import one knowledge item",
                "payload": {
                    "operation": "knowledge_import",
                    "file_id": file.to_string(),
                    "group_id": group.to_string(),
                },
                "risk": "R3",
                "destructive": true,
            }),
        )
        .await;
    let item_id = item["id"].as_str().expect("item").to_owned();

    for token in [&missing, &stale] {
        let (status, error) = c.approve(token, &thread_id, &[&item_id]).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
        assert_eq!(error["code"], "reauth_required");
        assert_eq!(c.knowledge_items(group), 0);
        let (status, page) = c
            .request(
                Method::GET,
                &format!("/threads/{thread_id}/tray"),
                token,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(page["items"][0]["state"], "pending");
    }

    let fresh = c.fresh_token("user-a");
    let (status, approved) = c.approve(&fresh, &thread_id, &[&item_id]).await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["items"][0]["state"], "applied");
    assert_eq!(c.knowledge_items(group), 1);
}

#[tokio::test]
async fn a_stale_ui_item_is_marked_and_not_executed() {
    let c = Scenario::new("stale").await;
    let token = c.token("user-a");
    let thread = c.create_thread(&token).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let item = c
        .create_item(&token, &thread_id, item_body("ui", "Save instructions"))
        .await;
    let item_id = item["id"].as_str().expect("item").to_owned();
    let conversation: poph_types::ConversationId = thread["conversation_id"]
        .as_str()
        .expect("conversation")
        .parse()
        .expect("conversation id");
    let current = c
        .store
        .conversations()
        .get(c.org, conversation)
        .expect("conversation");
    c.store
        .conversations()
        .change_status(
            c.org,
            conversation,
            current.version,
            ConversationStatus::Open,
            None,
        )
        .expect("bumps the conversation version");

    let (status, approved) = c.approve(&token, &thread_id, &[&item_id]).await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["applied"], 0);
    assert_eq!(approved["stale"], 1);
    assert_eq!(approved["items"][0]["state"], "stale");
}

#[tokio::test]
async fn executed_writes_carry_the_assistant_via() {
    let c = Scenario::new("audit").await;
    let token = c.token("user-a");
    let thread = c.create_thread(&token).await;
    let thread_id = thread["id"].as_str().expect("thread").to_owned();
    let turn_id = "01930000-0000-7000-8000-000000000001";
    let group = c.add_group();
    let category = c.add_category();
    let knowledge_file = c
        .add_file(br#"[{"title":"Opening hours","content":"From eight to six","tags":["hours"]}]"#);
    let product_file = c.add_file(
        br#"[{"name":"Plan","description":"Monthly","price_text":"BRL 10","price_cents":1000}]"#,
    );
    let knowledge_item = c
        .create_item(
            &token,
            &thread_id,
            json!({
                "kind": "server",
                "summary": "Import the knowledge base",
                "payload": {
                    "operation": "knowledge_import",
                    "file_id": knowledge_file.to_string(),
                    "group_id": group.to_string(),
                },
                "risk": "R2",
                "destructive": false,
                "turn_id": turn_id,
            }),
        )
        .await;
    let product_item = c
        .create_item(
            &token,
            &thread_id,
            json!({
                "kind": "server",
                "summary": "Import the catalogue",
                "payload": {
                    "operation": "product_import",
                    "file_id": product_file.to_string(),
                    "category_id": category.to_string(),
                },
                "risk": "R2",
                "destructive": false,
                "turn_id": turn_id,
            }),
        )
        .await;

    let (status, approved) = c
        .approve(
            &token,
            &thread_id,
            &[
                knowledge_item["id"].as_str().expect("knowledge item"),
                product_item["id"].as_str().expect("product item"),
            ],
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["applied"], 2);
    assert_eq!(c.knowledge_items(group), 1);
    let products = c
        .store
        .products()
        .list(c.org, Page::default())
        .expect("products");
    assert_eq!(products.len(), 1);
    assert_eq!(products[0].name, "Plan");

    let audit = c.store.audit().list(c.org, Page::default()).expect("audit");
    let via = format!("assistant:{turn_id}");
    let writes: Vec<_> = audit
        .iter()
        .filter(|entry| entry.action == "create" && entry.via.as_deref() == Some(via.as_str()))
        .collect();
    assert_eq!(writes.len(), 2);
    assert!(
        writes
            .iter()
            .all(|entry| entry.actor_id.as_deref() == Some("user:user-a"))
    );
}
