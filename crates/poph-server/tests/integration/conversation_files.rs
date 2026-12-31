use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::Uri;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{IntegrationOwner, NewAgent, NewConversation, NewDepartment, NewOrg, Store};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, MediaBackend, MediaS3Config};
use poph_types::{
    AgentId, AttachmentId, ConversationId, DepartmentId, HarnessConfig, IntegrationId, OrgId,
    Secret,
};
use rand_core::OsRng;
use reqwest::header::{CONTENT_TYPE, HeaderMap};
use reqwest::{Client, StatusCode};
use ring::hmac;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const LIMIT: u64 = 8 * 1024;
const SIGNING_KEY: &str = "conversation-files-test-key";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const PEER: &str = "5511000000000";
const OTHER_PEER: &str = "5511000000001";
const FOREIGN_PEER: &str = "100000000000001@lid";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";
const PDF: &[u8] = b"%PDF-1.4\n%fake\n";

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
        .expect("jwks")
    }

    fn token(&self, subject: &str, tenant: &str, roles: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": tenant,
            "roles": roles,
            "scope": [],
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
        });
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
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("manager".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
            ("owner".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

fn create_integration(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    kind: &str,
    phone: &str,
) -> IntegrationId {
    let admin = store
        .create_integration_with_config(
            org,
            agent,
            kind.to_owned(),
            "active".to_owned(),
            json!({"phone": phone}),
            None,
        )
        .expect("creates the integration");
    let integration: IntegrationId = admin.id.parse().expect("integration id");
    store
        .set_integration_connection_state(org, integration, "connected")
        .expect("connects the integration");
    integration
}

fn add_member(store: &Store, org: OrgId, department: DepartmentId, actor: &str) {
    let connection = rusqlite::Connection::open(store.harness_path()).expect("opens sqlite");
    connection
        .execute(
            "INSERT INTO department_memberships (org_id, department_id, actor_id)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![org.to_string(), department.to_string(), actor],
        )
        .expect("adds the member");
}

fn create_conversation(
    store: &Store,
    org: OrgId,
    agent: AgentId,
    integration: Option<IntegrationId>,
    channel: &str,
    peer: Option<&str>,
    department: Option<DepartmentId>,
) -> ConversationId {
    store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: integration,
                channel: channel.to_owned(),
                external_peer: peer.map(str::to_owned),
                target_department: department,
            },
        )
        .expect("creates the conversation")
        .id
}

fn png_of_len(len: usize) -> Vec<u8> {
    assert!(len >= PNG.len());
    let mut bytes = PNG.to_vec();
    bytes.resize(len, 0);
    bytes
}

fn dead_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    port
}

fn sha256_of(bytes: &[u8]) -> String {
    poph_files::blob::sha256_hex(bytes)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn signed_query(
    org: OrgId,
    conversation: ConversationId,
    attachment: AttachmentId,
    exp: u64,
) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, SIGNING_KEY.as_bytes());
    let tag = hmac::sign(
        &key,
        format!("{org}/{conversation}/{attachment}/{exp}").as_bytes(),
    );
    format!("exp={exp}&sig={}", hex(tag.as_ref()))
}

struct Env {
    folder: PathBuf,
    config: HarnessConfig,
    store: Arc<Store>,
    signer: Signer,
    org: OrgId,
    org_b: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    first: DepartmentId,
    whatsapp: ConversationId,
    site: ConversationId,
    test_conversation: ConversationId,
    other_whatsapp: ConversationId,
    org_b_conversation: ConversationId,
}

impl Env {
    fn new(label: &str) -> Self {
        Self::with(label, |_| {})
    }

    fn with(label: &str, configure: impl FnOnce(&mut HarnessConfig)) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let index = NEXT.fetch_add(1, Ordering::SeqCst);
        let folder = std::env::temp_dir().join(format!(
            "poph-conversation-files-{label}-{}-{index}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");

        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.media.max_file_bytes = LIMIT;
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        configure(&mut config);
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {label}"),
                    slug: format!("org-{label}-{index}"),
                    config_json: String::new(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("creates the org")
            .id;
        let org_b = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org B {label}"),
                    slug: format!("org-b-{label}-{index}"),
                    config_json: String::new(),
                },
                Some(TENANT_B.to_owned()),
            )
            .expect("creates the second org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Ana".to_owned(),
                    slug: format!("agent-{label}-{index}"),
                    ..Default::default()
                },
            )
            .expect("creates the agent")
            .id;
        let agent_b = store
            .agents()
            .create(
                org_b,
                NewAgent {
                    name: "Bia".to_owned(),
                    slug: format!("agent-b-{label}-{index}"),
                    ..Default::default()
                },
            )
            .expect("creates the second agent")
            .id;
        let integration = create_integration(&store, org, agent, "whatsapp", PEER);
        let first = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "First".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the first department")
            .id;
        let second = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Second".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the second department")
            .id;
        add_member(&store, org, first, "user:alice");
        add_member(&store, org, first, "user:bob");
        add_member(&store, org, second, "user:zoe");
        let whatsapp = create_conversation(
            &store,
            org,
            agent,
            Some(integration),
            "whatsapp",
            Some(PEER),
            Some(first),
        );
        let site = store
            .site_chat()
            .create(org, agent, "arq04-site".to_owned())
            .expect("creates the site conversation")
            .0;
        let test_conversation =
            create_conversation(&store, org, agent, None, "test", None, Some(first));
        let other_whatsapp = create_conversation(
            &store,
            org,
            agent,
            Some(integration),
            "whatsapp",
            Some(OTHER_PEER),
            Some(first),
        );
        let org_b_conversation = create_conversation(
            &store,
            org_b,
            agent_b,
            None,
            "whatsapp",
            Some(FOREIGN_PEER),
            None,
        );
        Self {
            folder,
            config,
            store,
            signer,
            org,
            org_b,
            agent,
            integration,
            first,
            whatsapp,
            site,
            test_conversation,
            other_whatsapp,
            org_b_conversation,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_media_signing_key(Secret::new(SIGNING_KEY.to_owned()))
    }

    fn state_without_key(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn alice(&self) -> String {
        self.signer.token("alice", TENANT_A, &["operator"])
    }

    fn bob(&self) -> String {
        self.signer.token("bob", TENANT_A, &["operator"])
    }

    fn zoe(&self) -> String {
        self.signer.token("zoe", TENANT_A, &["operator"])
    }

    fn vera(&self) -> String {
        self.signer.token("vera", TENANT_A, &["viewer"])
    }

    fn bia(&self) -> String {
        self.signer.token("bia", TENANT_B, &["admin"])
    }

    fn manager(&self) -> String {
        self.signer.token("manager", TENANT_A, &["manager"])
    }

    fn org_token(&self, label: &str) -> String {
        let secret = format!("secret-{label}");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(secret.as_bytes(), &salt)
            .expect("argon2 hash")
            .to_string();
        let created = self
            .store
            .tokens()
            .create(Some(self.org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn blobs(&self) -> PathBuf {
        self.config.blobs()
    }

    fn leftover_uploads(&self) -> Vec<String> {
        fs::read_dir(&self.config.data.directory)
            .expect("data directory")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".upload-"))
            .collect()
    }

    fn sql<T: rusqlite::types::FromSql>(&self, sql: &str, params: impl rusqlite::Params) -> T {
        let connection = rusqlite::Connection::open(self.store.harness_path()).expect("sqlite");
        connection
            .query_row(sql, params, |row| row.get(0))
            .expect("scalar query")
    }

    fn execute(&self, sql: &str, params: impl rusqlite::Params) -> usize {
        let connection = rusqlite::Connection::open(self.store.harness_path()).expect("sqlite");
        connection.execute(sql, params).expect("execute sql")
    }

    fn messages(&self, conversation: ConversationId) -> i64 {
        self.sql(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            [conversation.to_string()],
        )
    }

    fn outbox(&self, conversation: ConversationId) -> i64 {
        self.sql(
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            [conversation.to_string()],
        )
    }

    fn attachments(&self, org: OrgId) -> i64 {
        self.sql(
            "SELECT count(*) FROM attachments WHERE org_id = ?1",
            [org.to_string()],
        )
    }

    fn conversations_path(&self, conversation: ConversationId, org: OrgId) -> String {
        format!("/admin/v1/orgs/{org}/conversations/{conversation}/files")
    }

    fn internal_files_path(&self, conversation: ConversationId) -> String {
        format!(
            "/admin/v1/orgs/{}/internal-conversations/{conversation}/files",
            self.org
        )
    }

    fn attachment_path(
        &self,
        org: OrgId,
        conversation: ConversationId,
        attachment: AttachmentId,
    ) -> String {
        format!("/admin/v1/orgs/{org}/conversations/{conversation}/attachments/{attachment}")
    }

    fn close(&self, conversation: ConversationId) {
        self.store
            .conversations()
            .close_by_agent(self.org, conversation, self.agent, "done".to_owned())
            .expect("closes the conversation");
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Server {
    base: String,
    client: Client,
    disable: Option<oneshot::Sender<()>>,
}

impl Server {
    async fn start(state: ServerState) -> Self {
        let app = poph_server::router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            disable: Some(disable),
        }
    }

    fn path(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
    }
}

struct Part<'a> {
    name: &'a str,
    filename: Option<&'a str>,
    content_type: Option<&'a str>,
    extra_header: Option<&'a str>,
    data: &'a [u8],
}

fn text_part<'a>(name: &'a str, data: &'a str) -> Part<'a> {
    Part {
        name,
        filename: None,
        content_type: None,
        extra_header: None,
        data: data.as_bytes(),
    }
}

fn file_part<'a>(filename: &'a str, content_type: &'a str, data: &'a [u8]) -> Part<'a> {
    Part {
        name: "file",
        filename: Some(filename),
        content_type: Some(content_type),
        extra_header: None,
        data,
    }
}

fn multipart_body(boundary: &str, parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match part.filename {
            Some(filename) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{}\"; filename=\"{filename}\"\r\n",
                    part.name
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{}\"\r\n", part.name).as_bytes(),
            ),
        }
        if let Some(content_type) = part.content_type {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        if let Some(extra) = part.extra_header {
            body.extend_from_slice(format!("{extra}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(part.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn parse_body(text: &str) -> Value {
    if text.trim().is_empty() {
        Value::Null
    } else {
        serde_json::from_str(text).unwrap_or(Value::String(text.to_owned()))
    }
}

async fn post_multipart(
    server: &Server,
    path: &str,
    token: &str,
    parts: &[Part<'_>],
) -> (StatusCode, Value, String) {
    let boundary = "arq04-files-boundary";
    let body = multipart_body(boundary, parts);
    let mut request = server
        .client
        .post(server.path(path))
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body);
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = parse_body(&text);
    (status, json, text)
}

async fn upload(
    server: &Server,
    path: &str,
    token: &str,
    client_message_id: &str,
    caption: Option<&str>,
    filename: &str,
    bytes: &[u8],
) -> (StatusCode, Value) {
    let mut parts = vec![
        text_part("client_message_id", client_message_id),
        file_part(filename, "application/octet-stream", bytes),
    ];
    if let Some(caption) = caption {
        parts.push(text_part("caption", caption));
    }
    let (status, json, _) = post_multipart(server, path, token, &parts).await;
    (status, json)
}

async fn download(server: &Server, path: &str, token: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    download_request(server, path, token, None).await
}

async fn download_with_range(
    server: &Server,
    path: &str,
    token: &str,
    range: &str,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    download_request(server, path, token, Some(range)).await
}

async fn download_request(
    server: &Server,
    path: &str,
    token: &str,
    range: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = server.client.get(server.path(path));
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    if let Some(range) = range {
        request = request.header("range", range);
    }
    let response = request.send().await.expect("HTTP request");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.bytes().await.expect("body").to_vec();
    (status, headers, bytes)
}

async fn get_json(server: &Server, path: &str, token: &str) -> (StatusCode, Value) {
    let response = server
        .client
        .get(server.path(path))
        .bearer_auth(token)
        .send()
        .await
        .expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    (status, parse_body(&text))
}

async fn post_json(server: &Server, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
    let response = server
        .client
        .post(server.path(path))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await
        .expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    (status, parse_body(&text))
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn attachment_id_of(body: &Value) -> AttachmentId {
    body["message"]["attachments"][0]["id"]
        .as_str()
        .expect("attachment id")
        .parse()
        .expect("attachment id")
}

#[derive(Clone, Default)]
struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

impl Capture {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn capture_logs() -> (Capture, tracing::subscriber::DefaultGuard) {
    let capture = Capture::default();
    let destination = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .without_time()
        .with_writer(move || destination.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);
    (capture, guard)
}

#[tokio::test]
async fn exactly_the_limit_is_stored_downloaded_and_queued() {
    let env = Env::new("limit");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let file = png_of_len(LIMIT as usize);
    let sha = sha256_of(&file);
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "limit-key",
        Some("Test caption"),
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["repeated"], false);
    assert_eq!(body["transferred"], true);
    assert_eq!(body["conversation"]["status"], "transferred");
    assert_eq!(body["conversation"]["assignee_id"], "user:alice");
    assert_eq!(body["message"]["author_id"], "user:alice");
    assert_eq!(body["message"]["author_name"], "alice");
    assert_eq!(body["message"]["text"], "Test caption");
    assert_eq!(body["outbox"]["kind"], "file");
    assert_eq!(body["outbox"]["state"], "pending");
    let attachment = body["message"]["attachments"][0].clone();
    assert_eq!(attachment["name"], "photo.png");
    assert_eq!(attachment["mime"], "image/png");
    assert_eq!(attachment["size_bytes"], LIMIT);
    let attachment_id = attachment_id_of(&body);

    let message_id: String = env.sql(
        "SELECT id FROM messages WHERE conversation_id = ?1",
        [env.whatsapp.to_string()],
    );
    assert_eq!(body["message"]["id"], message_id.as_str());
    assert_eq!(
        env.sql::<String>("SELECT text FROM messages WHERE id = ?1", [&message_id]),
        "Test caption"
    );
    assert_eq!(
        env.sql::<String>(
            "SELECT author_id FROM messages WHERE id = ?1",
            [&message_id]
        ),
        "user:alice"
    );
    let stored_at: Option<i64> = env.sql(
        "SELECT stored_at FROM attachments WHERE id = ?1",
        [attachment_id.to_string()],
    );
    assert!(stored_at.is_some(), "stored_at is set on upload");
    assert_eq!(
        env.sql::<String>(
            "SELECT name FROM attachments WHERE id = ?1",
            [attachment_id.to_string()]
        ),
        "photo.png"
    );
    assert_eq!(
        env.sql::<String>(
            "SELECT mime FROM attachments WHERE id = ?1",
            [attachment_id.to_string()]
        ),
        "image/png"
    );
    assert_eq!(
        env.sql::<String>(
            "SELECT sha256 FROM attachments WHERE id = ?1",
            [attachment_id.to_string()]
        ),
        sha
    );
    assert_eq!(
        env.sql::<String>(
            "SELECT blob_path FROM attachments WHERE id = ?1",
            [attachment_id.to_string()]
        ),
        format!("{}/{}", env.org, sha)
    );
    let payload: Value = serde_json::from_str(&env.sql::<String>(
        "SELECT payload_json FROM outbox WHERE conversation_id = ?1",
        [env.whatsapp.to_string()],
    ))
    .expect("outbox payload");
    assert_eq!(payload["blob_ref"], format!("{}/{}", env.org, sha));
    assert_eq!(payload["file_id"], attachment_id.to_string());
    assert_eq!(payload["name"], "photo.png");
    assert_eq!(payload["mime"], "image/png");
    assert_eq!(payload["size_bytes"], LIMIT);
    assert_eq!(payload["sha256"], sha);
    assert_eq!(payload["caption"], "Test caption");
    assert_eq!(
        env.sql::<String>(
            "SELECT kind FROM outbox WHERE conversation_id = ?1",
            [env.whatsapp.to_string()]
        ),
        "file"
    );

    let local = fs::read(env.blobs().join(env.org.to_string()).join(&sha)).expect("local blob");
    assert_eq!(local, file, "local working copy keeps the exact bytes");

    let (status, headers, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment_id),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, file, "downloaded bytes equal the uploaded file");
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["content-length"], LIMIT.to_string());
    assert_eq!(headers["x-content-sha256"], sha.as_str());
    assert_eq!(headers["etag"], format!("\"{sha}\""));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    assert_eq!(headers["cache-control"], "private, max-age=0");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(
        disposition.starts_with("inline; filename=\"photo.png\""),
        "{disposition}"
    );
}

#[tokio::test]
async fn missing_or_empty_file_is_refused() {
    let env = Env::new("missing");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body, _) = post_multipart(
        &server,
        &path,
        &alice,
        &[text_part("client_message_id", "no-file")],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "file");

    let (status, body, _) = post_multipart(
        &server,
        &path,
        &alice,
        &[
            text_part("client_message_id", "empty-file"),
            file_part("empty.png", "image/png", b""),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "file");

    let (status, body, _) = post_multipart(
        &server,
        &path,
        &alice,
        &[
            text_part("client_message_id", "two-files"),
            file_part("one.png", "image/png", PNG),
            file_part("two.png", "image/png", PNG),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "file");

    let (status, body, _) = post_multipart(
        &server,
        &path,
        &alice,
        &[file_part("photo.png", "image/png", PNG)],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "client_message_id");

    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
    assert_eq!(env.attachments(env.org), 0);
}

#[tokio::test]
async fn limit_plus_one_is_refused_even_when_the_part_declares_a_small_content_length() {
    let env = Env::new("lying-length");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let file = png_of_len(LIMIT as usize + 1);
    let path = env.conversations_path(env.whatsapp, env.org);
    let boundary = "arq04-lying-boundary";
    let parts = vec![
        text_part("client_message_id", "lying-length"),
        Part {
            name: "file",
            filename: Some("photo.png"),
            content_type: Some("image/png"),
            extra_header: Some("Content-Length: 8"),
            data: &file,
        },
    ];
    let body = multipart_body(boundary, &parts);
    let response = server
        .client
        .post(server.path(&path))
        .bearer_auth(&alice)
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = parse_body(&text);
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{json}");
    assert_eq!(code(&json), "file_too_large");
    assert_eq!(json["details"]["limit_bytes"], LIMIT);
    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
    assert!(
        !env.blobs()
            .join(env.org.to_string())
            .join(sha256_of(&file))
            .exists()
    );
}

#[tokio::test]
async fn limit_plus_one_is_refused_with_chunked_transfer() {
    let env = Env::new("chunked");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let file = png_of_len(LIMIT as usize + 1);
    let path = env.conversations_path(env.whatsapp, env.org);
    let boundary = "arq04-chunked-boundary";
    let parts = vec![
        text_part("client_message_id", "chunked-length"),
        file_part("photo.png", "image/png", &file),
    ];
    let body = multipart_body(boundary, &parts);
    let chunks: Vec<Result<Vec<u8>, std::io::Error>> =
        body.chunks(1024).map(|chunk| Ok(chunk.to_vec())).collect();
    let stream = futures::stream::iter(chunks);
    let response = server
        .client
        .post(server.path(&path))
        .bearer_auth(&alice)
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(reqwest::Body::wrap_stream(stream))
        .send()
        .await
        .expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = parse_body(&text);
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{json}");
    assert_eq!(code(&json), "file_too_large");
    assert_eq!(json["details"]["limit_bytes"], LIMIT);
    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
}

#[tokio::test]
async fn unaccepted_types_answer_415() {
    let env = Env::new("types");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let cases: [(&str, &str, &[u8]); 4] = [
        ("program.exe", "application/octet-stream", PNG),
        (
            "drawing.svg",
            "image/svg+xml",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        ),
        (
            "bundle.zip",
            "application/zip",
            b"PK\x03\x04\x00\x00\x00\x00",
        ),
        ("photo.pdf", "application/pdf", PNG),
    ];
    for (index, (filename, content_type, bytes)) in cases.iter().enumerate() {
        let key = format!("type-{index}");
        let (status, body, text) = post_multipart(
            &server,
            &path,
            &alice,
            &[
                text_part("client_message_id", &key),
                file_part(filename, content_type, bytes),
            ],
        )
        .await;
        assert_eq!(
            status,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{filename}: {text}"
        );
        assert_eq!(code(&body), "file_type_not_accepted", "{filename}");
        assert!(
            !body["message"]
                .as_str()
                .unwrap_or_default()
                .contains(filename),
            "the refusal does not echo the file name: {body}"
        );
    }
    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
    assert_eq!(env.attachments(env.org), 0);
    assert!(
        env.leftover_uploads().is_empty(),
        "refused uploads leave no temporary file: {:?}",
        env.leftover_uploads()
    );
}

#[tokio::test]
async fn caption_and_client_message_id_are_validated() {
    let env = Env::new("fields");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let long_caption = "a".repeat(1025);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "caption-too-long",
        Some(&long_caption),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "caption");

    let accepted_caption = "b".repeat(1024);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "caption-limit",
        Some(&accepted_caption),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["message"]["text"].as_str().map(str::len), Some(1024));

    let long_id = "c".repeat(129);
    let (status, body) = upload(&server, &path, &alice, &long_id, None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "client_message_id");

    let (status, body, _) = post_multipart(
        &server,
        &path,
        &alice,
        &[file_part("photo.png", "image/png", PNG)],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&body), "validation_error");
    assert_eq!(body["details"]["field"], "client_message_id");

    let max_id = "d".repeat(128);
    let (status, body) = upload(&server, &path, &alice, &max_id, None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}

#[tokio::test]
async fn idempotent_repeat_returns_200_and_a_different_content_409() {
    let env = Env::new("idempotency");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, first) = upload(
        &server,
        &path,
        &alice,
        "same-key",
        Some("First caption"),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let message_id = first["message"]["id"].clone();
    let attachment_id = first["message"]["attachments"][0]["id"].clone();
    let outbox_id = first["outbox"]["id"].clone();

    let (status, repeated) = upload(
        &server,
        &path,
        &alice,
        "same-key",
        Some("First caption"),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["repeated"], true);
    assert_eq!(repeated["message"]["id"], message_id);
    assert_eq!(repeated["message"]["attachments"][0]["id"], attachment_id);
    assert_eq!(repeated["outbox"]["id"], outbox_id);
    assert_eq!(env.messages(env.whatsapp), 1);
    assert_eq!(env.outbox(env.whatsapp), 1);

    let (status, conflict) = upload(
        &server,
        &path,
        &alice,
        "same-key",
        Some("Second caption"),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(code(&conflict), "idempotency_conflict");

    let mut other_file = PNG.to_vec();
    other_file.extend_from_slice(b"other");
    let (status, conflict) = upload(
        &server,
        &path,
        &alice,
        "same-key",
        Some("First caption"),
        "photo.png",
        &other_file,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(code(&conflict), "idempotency_conflict");
    assert_eq!(env.messages(env.whatsapp), 1);
    assert_eq!(env.outbox(env.whatsapp), 1);
}

#[tokio::test]
async fn closed_whatsapp_conversation_reopens_to_sender() {
    let env = Env::new("closed");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let closed = create_conversation(
        &env.store,
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some(OTHER_PEER),
        Some(env.first),
    );
    env.close(closed);
    let path = env.conversations_path(closed, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "closed-key",
        Some("Closed"),
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["reopened"], true);
    assert_eq!(body["repeated"], false);
    assert_eq!(body["transferred"], false);
    assert_eq!(body["conversation"]["status"], "transferred");
    assert_eq!(body["conversation"]["assignee_id"], "user:alice");
    assert_eq!(env.messages(closed), 1);
    assert_eq!(env.outbox(closed), 1);
    assert_eq!(env.attachments(env.org), 1);
}

#[tokio::test]
async fn channels_without_files_answer_409_files_not_supported() {
    let env = Env::new("channels");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    for conversation in [env.site, env.test_conversation] {
        let path = env.conversations_path(conversation, env.org);
        let (status, body) = upload(
            &server,
            &path,
            &alice,
            "channel-key",
            None,
            "photo.png",
            PNG,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(code(&body), "files_not_supported");
        assert_eq!(env.messages(conversation), 0);
        assert_eq!(env.outbox(conversation), 0);
    }
    assert_eq!(env.attachments(env.org), 0);
}

#[tokio::test]
async fn visibility_and_organization_rules_answer_404() {
    let env = Env::new("visibility");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let zoe = env.zoe();
    let bia = env.bia();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "visible-key",
        None,
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment_id = attachment_id_of(&body);

    let (status, body) = upload(&server, &path, &zoe, "hidden-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(code(&body), "not_found");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment_id),
        &zoe,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let cross_org_path = env.conversations_path(env.org_b_conversation, env.org);
    let (status, body) = upload(
        &server,
        &cross_org_path,
        &alice,
        "cross-org-key",
        None,
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.org_b_conversation, attachment_id),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let foreign_org_path = env.conversations_path(env.org_b_conversation, env.org_b);
    let (status, body) = upload(
        &server,
        &foreign_org_path,
        &bia,
        "foreign-key",
        None,
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let foreign_attachment = attachment_id_of(&body);
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.org_b_conversation, foreign_attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org_b, env.org_b_conversation, foreign_attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.other_whatsapp, attachment_id),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.whatsapp, AttachmentId::generate()),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(env.messages(env.whatsapp), 1);
    assert_eq!(env.messages(env.other_whatsapp), 0);
}

#[tokio::test]
async fn viewer_cannot_upload_but_can_download() {
    let env = Env::new("viewer");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let vera = env.vera();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(&server, &path, &alice, "file-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment_id = attachment_id_of(&body);

    let (status, body) = upload(&server, &path, &vera, "viewer-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(code(&body), "forbidden");

    let (status, headers, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment_id),
        &vera,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);
    assert_eq!(headers["content-type"], "image/png");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment_id),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
}

#[tokio::test]
async fn internal_files_follow_participant_rules_and_list_attachments() {
    let env = Env::new("internal");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let bob = env.bob();
    let zoe = env.zoe();
    let vera = env.vera();
    let (status, created) = post_json(
        &server,
        &format!("/admin/v1/orgs/{}/internal-conversations", env.org),
        &alice,
        json!({"title": "Operations", "participant_ids": ["user:bob"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let conversation: ConversationId = created["id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let path = env.internal_files_path(conversation);

    let (status, bob_file) = upload(
        &server,
        &path,
        &bob,
        "internal-bob",
        Some("Look at this"),
        "sheet.pdf",
        PDF,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{bob_file}");
    assert_eq!(bob_file["channel"], "internal");
    assert_eq!(bob_file["author_id"], "user:bob");
    assert_eq!(bob_file["author_name"], "bob");
    assert_eq!(bob_file["text"], "Look at this");
    assert_eq!(bob_file["attachments"][0]["name"], "sheet.pdf");
    assert_eq!(bob_file["attachments"][0]["mime"], "application/pdf");
    assert_eq!(bob_file["attachments"][0]["size_bytes"], PDF.len());
    let bob_attachment: AttachmentId = bob_file["attachments"][0]["id"]
        .as_str()
        .expect("attachment id")
        .parse()
        .expect("attachment id");
    let url = bob_file["attachments"][0]["url"].as_str().expect("url");
    assert!(
        url.starts_with(&format!(
            "/admin/v1/orgs/{}/conversations/{conversation}/attachments/{bob_attachment}?exp=",
            env.org
        )),
        "{url}"
    );

    let (status, alice_file) = upload(
        &server,
        &path,
        &alice,
        "internal-alice",
        None,
        "diagram.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{alice_file}");
    assert_eq!(alice_file["text"], "");
    assert_eq!(alice_file["attachments"][0]["name"], "diagram.png");
    let alice_attachment: AttachmentId = alice_file["attachments"][0]["id"]
        .as_str()
        .expect("attachment id")
        .parse()
        .expect("attachment id");
    assert_eq!(env.outbox(conversation), 0);
    assert_eq!(env.messages(conversation), 2);
    let stored_at: Option<i64> = env.sql(
        "SELECT stored_at FROM attachments WHERE id = ?1",
        [alice_attachment.to_string()],
    );
    assert!(stored_at.is_some());

    let (status, listed) = get_json(
        &server,
        &format!(
            "/admin/v1/orgs/{}/internal-conversations/{conversation}/messages",
            env.org
        ),
        &bob,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    let items = listed["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["attachments"][0]["name"], "sheet.pdf");
    assert_eq!(items[1]["attachments"][0]["name"], "diagram.png");
    assert_eq!(items[1]["attachments"][0]["mime"], "image/png");
    assert_eq!(items[1]["attachments"][0]["size_bytes"], PNG.len());
    assert!(items[1]["attachments"][0]["url"].is_string());

    let (status, text_message) = post_json(
        &server,
        &format!(
            "/admin/v1/orgs/{}/internal-conversations/{conversation}/messages",
            env.org
        ),
        &alice,
        json!({"text": "Plain text"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{text_message}");
    assert_eq!(text_message["attachments"], json!([]));

    let (status, list) = get_json(
        &server,
        &format!("/admin/v1/orgs/{}/internal-conversations", env.org),
        &bob,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let item = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == conversation.to_string())
        .expect("internal conversation");
    assert_eq!(item["last_message"]["text"], "Plain text");

    let (status, _) = upload(
        &server,
        &path,
        &alice,
        "internal-file-only",
        None,
        "latest.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, list) = get_json(
        &server,
        &format!("/admin/v1/orgs/{}/internal-conversations", env.org),
        &bob,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let item = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == conversation.to_string())
        .expect("internal conversation");
    assert_eq!(item["last_message"]["text"], "latest.png");

    let (status, body) = upload(&server, &path, &zoe, "outsider-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(code(&body), "not_found");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, conversation, alice_attachment),
        &zoe,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = get_json(
        &server,
        &env.attachment_path(env.org, conversation, alice_attachment),
        &vera,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = upload(
        &server,
        &path,
        &vera,
        "viewer-internal",
        None,
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, headers, bytes) = download(
        &server,
        &env.attachment_path(env.org, conversation, bob_attachment),
        &bob,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PDF);
    assert_eq!(headers["content-type"], "application/pdf");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(
        disposition.starts_with("inline; filename=\"sheet.pdf\""),
        "{disposition}"
    );
}

#[tokio::test]
async fn download_works_with_bearer_only_and_validates_a_sent_signature() {
    let env = Env::new("download");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(&server, &path, &alice, "signed-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment_id = attachment_id_of(&body);
    let base = env.attachment_path(env.org, env.whatsapp, attachment_id);
    let signed = body["message"]["attachments"][0]["url"]
        .as_str()
        .expect("signed url")
        .to_owned();

    let (status, _, bytes) = download(&server, &signed, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);

    let (status, _, bytes) = download(&server, &base, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);

    let mut tampered = signed.clone();
    let last = tampered.pop().expect("signature character");
    tampered.push(if last == '0' { '1' } else { '0' });
    let (status, bad) = get_json(&server, &tampered, &alice).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{bad}");
    assert_eq!(code(&bad), "invalid_signature");

    let expired = format!(
        "{base}?{}",
        signed_query(
            env.org,
            env.whatsapp,
            attachment_id,
            now_seconds().saturating_sub(10)
        )
    );
    let (status, bad) = get_json(&server, &expired, &alice).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{bad}");
    assert_eq!(code(&bad), "invalid_signature");
}

#[tokio::test]
async fn download_without_a_signing_key_accepts_the_bearer_alone() {
    let env = Env::new("no-key");
    let server = Server::start(env.state_without_key()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(&server, &path, &alice, "no-key", None, "photo.png", PNG).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["message"]["attachments"][0]["url"], Value::Null);
    let attachment_id = attachment_id_of(&body);
    let base = env.attachment_path(env.org, env.whatsapp, attachment_id);
    let (status, _, bytes) = download(&server, &base, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);
    let (status, bad) = get_json(
        &server,
        &format!(
            "{base}?{}",
            signed_query(env.org, env.whatsapp, attachment_id, now_seconds() + 60)
        ),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{bad}");
    assert_eq!(code(&bad), "invalid_signature");
}

fn child_runs(test: &str, values: &[(&str, &str)]) -> bool {
    let marker = format!("POPH_ARQ04_CHILD_{}", test.len());
    if std::env::var(&marker).as_deref() == Ok(test) {
        return true;
    }
    let exe = std::env::current_exe().expect("current test executable");
    let exact = format!("conversation_files::{test}");
    let mut command = std::process::Command::new(exe);
    command.args(["--exact", &exact, "--nocapture"]);
    for (name, value) in values {
        command.env(name, value);
    }
    command.env(marker, test);
    let output = command.output().expect("child test process");
    assert!(
        output.status.success(),
        "child `{test}` failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[tokio::test]
async fn store_unavailable_answers_503_and_records_nothing() {
    if !child_runs(
        "store_unavailable_answers_503_and_records_nothing",
        &[
            ("POPH_ARQ04_DEAD_ACCESS", "test-access"),
            ("POPH_ARQ04_DEAD_SECRET", "test-secret"),
        ],
    ) {
        return;
    }
    let port = dead_port();
    let env = Env::with("unavailable", |config| {
        config.media.backend = MediaBackend::S3;
        config.media.s3 = Some(MediaS3Config {
            endpoint: format!("http://127.0.0.1:{port}"),
            bucket: "pop-harness-media-test".to_owned(),
            access_key_env: "POPH_ARQ04_DEAD_ACCESS".to_owned(),
            secret_key_env: "POPH_ARQ04_DEAD_SECRET".to_owned(),
            ..MediaS3Config::default()
        });
    });
    let state = env.state();
    assert!(state.media().is_s3());
    let server = Server::start(state).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "unavailable-key",
        Some("Never stored"),
        "photo.png",
        &png_of_len(64),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(code(&body), "storage_unavailable");
    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
    assert_eq!(env.attachments(env.org), 0);

    let (status, created) = post_json(
        &server,
        &format!("/admin/v1/orgs/{}/internal-conversations", env.org),
        &alice,
        json!({"title": "Unavailable", "participant_ids": ["user:bob"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let internal: ConversationId = created["id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let internal_path = env.internal_files_path(internal);
    let (status, body) = upload(
        &server,
        &internal_path,
        &alice,
        "unavailable-internal",
        None,
        "photo.png",
        &png_of_len(64),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(code(&body), "storage_unavailable");
    assert_eq!(env.messages(internal), 0);
    assert_eq!(env.outbox(internal), 0);
    assert_eq!(env.attachments(env.org), 0);

    let metrics = server
        .client
        .get(server.path("/metrics"))
        .send()
        .await
        .expect("metrics")
        .text()
        .await
        .expect("metrics body");
    assert!(
        metrics.contains("poph_media_uploads_total{source=\"console\",outcome=\"error\"} 2"),
        "{metrics}"
    );
}

#[tokio::test]
async fn ui_config_publishes_the_configured_limit() {
    let env = Env::new("ui");
    let server = Server::start(env.state()).await;
    let (status, body) = get_json(&server, "/admin/v1/ui-config", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["max_file_bytes"], LIMIT);
    assert_eq!(body["product_name"], "POP Harness");
}

#[tokio::test]
async fn logs_never_contain_caption_file_name_or_credentials() {
    if !child_runs(
        "logs_never_contain_caption_file_name_or_credentials",
        &[
            ("POPH_ARQ04_LOG_ACCESS", "log-access-value-42"),
            ("POPH_ARQ04_LOG_SECRET", "log-secret-value-42"),
        ],
    ) {
        return;
    }
    let (capture, _guard) = capture_logs();
    let env = Env::new("logs-ok");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "log-key",
        Some("secret-caption-ok-42"),
        "confidential-name-ok-42.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment_id = attachment_id_of(&body);
    let (status, _, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment_id),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);
    drop(server);
    drop(env);

    let port = dead_port();
    let env = Env::with("logs-s3", |config| {
        config.media.backend = MediaBackend::S3;
        config.media.s3 = Some(MediaS3Config {
            endpoint: format!("http://127.0.0.1:{port}"),
            bucket: "pop-harness-media-test".to_owned(),
            access_key_env: "POPH_ARQ04_LOG_ACCESS".to_owned(),
            secret_key_env: "POPH_ARQ04_LOG_SECRET".to_owned(),
            ..MediaS3Config::default()
        });
    });
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "log-key-2",
        Some("secret-caption-fail-43"),
        "confidential-name-fail-43.png",
        &png_of_len(64),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    drop(server);
    drop(env);

    let log = capture.text();
    assert!(
        log.contains("conversation file recorded"),
        "the success notice was captured: {log}"
    );
    assert!(
        log.contains("conversation file could not be stored in the media store"),
        "the storage failure notice was captured: {log}"
    );
    assert!(
        log.contains("attachment content served"),
        "the download notice was captured: {log}"
    );
    for forbidden in [
        "secret-caption-ok-42",
        "confidential-name-ok-42.png",
        "secret-caption-fail-43",
        "confidential-name-fail-43.png",
        "log-access-value-42",
        "log-secret-value-42",
    ] {
        assert!(
            !log.contains(forbidden),
            "the log leaked `{forbidden}`: {log}"
        );
    }
}

fn s3_test_variables() -> Option<(String, String, String)> {
    let endpoint = std::env::var("POPH_TEST_S3_ENDPOINT").ok()?;
    let region = std::env::var("POPH_TEST_S3_REGION").ok()?;
    let bucket = std::env::var("POPH_TEST_S3_BUCKET").ok()?;
    for name in [
        "POPH_TEST_S3_ENDPOINT",
        "POPH_TEST_S3_REGION",
        "POPH_TEST_S3_BUCKET",
        "POPH_TEST_S3_ACCESS_KEY",
        "POPH_TEST_S3_SECRET_KEY",
    ] {
        if std::env::var(name)
            .map(|value| value.trim().is_empty())
            .unwrap_or(true)
        {
            return None;
        }
    }
    Some((endpoint, region, bucket))
}

#[tokio::test]
async fn s3_upload_uses_the_store_and_falls_back_to_the_local_copy() {
    let Some((endpoint, region, bucket)) = s3_test_variables() else {
        eprintln!("SKIPPED: POPH_TEST_S3_* variables are not set");
        return;
    };
    let prefix = format!(
        "arq04-{}-{}/",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or(0)
    );
    let env = Env::with("s3", |config| {
        config.media.backend = MediaBackend::S3;
        config.media.s3 = Some(MediaS3Config {
            endpoint,
            region,
            bucket,
            prefix,
            path_style: true,
            access_key_env: "POPH_TEST_S3_ACCESS_KEY".to_owned(),
            secret_key_env: "POPH_TEST_S3_SECRET_KEY".to_owned(),
        });
    });
    let state = env.state();
    let media = state.media();
    assert!(media.is_s3());
    let server = Server::start(state).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);

    let mut first_file = PNG.to_vec();
    first_file.extend_from_slice(b"s3-first");
    let first_sha = sha256_of(&first_file);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "s3-first",
        Some("Stored in the bucket"),
        "photo.png",
        &first_file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let first_attachment = attachment_id_of(&body);
    assert!(
        media
            .exists(env.org, &first_sha)
            .await
            .expect("head object"),
        "the object exists in the bucket"
    );
    let stored_at: Option<i64> = env.sql(
        "SELECT stored_at FROM attachments WHERE id = ?1",
        [first_attachment.to_string()],
    );
    assert!(stored_at.is_some());

    let local_first = env.blobs().join(env.org.to_string()).join(&first_sha);
    fs::remove_file(&local_first).expect("removes the local copy");
    let (status, _, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, first_attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        bytes, first_file,
        "stored_at is set and the local copy was missing: read from the store"
    );

    media
        .delete(env.org, &first_sha)
        .await
        .expect("delete object");
    poph_files::blob::write(&env.blobs(), env.org, &first_file).expect("restore local copy");
    let (status, _, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, first_attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        bytes, first_file,
        "the object is missing: fall back to the local copy"
    );

    let mut second_file = PNG.to_vec();
    second_file.extend_from_slice(b"s3-second");
    let second_sha = sha256_of(&second_file);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "s3-second",
        None,
        "photo.png",
        &second_file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let second_attachment = attachment_id_of(&body);
    let local_second = env.blobs().join(env.org.to_string()).join(&second_sha);
    fs::remove_file(&local_second).expect("removes the second local copy");
    env.execute(
        "UPDATE attachments SET stored_at = NULL WHERE id = ?1",
        [second_attachment.to_string()],
    );
    let (status, _, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, second_attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        bytes, second_file,
        "stored_at is NULL and the local copy was missing: fall back to the store"
    );

    media
        .delete(env.org, &second_sha)
        .await
        .expect("delete second");
    media
        .delete(env.org, &first_sha)
        .await
        .expect("delete first again");
}

#[tokio::test]
async fn repeated_closed_and_unknown_conversation_statuses() {
    let env = Env::new("statuses");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let missing = ConversationId::generate();
    let path = env.conversations_path(missing, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "missing-key",
        None,
        "photo.png",
        PNG,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(code(&body), "not_found");
}

#[tokio::test]
async fn limit_plus_one_is_refused_with_a_lying_request_content_length() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let env = Env::new("lying-request");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let file = png_of_len(LIMIT as usize + 1);
    let path = env.conversations_path(env.whatsapp, env.org);
    let boundary = "arq04-lying-request-boundary";
    let parts = vec![
        text_part("client_message_id", "lying-request"),
        file_part("photo.png", "image/png", &file),
    ];
    let body = multipart_body(boundary, &parts);
    let mut chunked = Vec::new();
    for chunk in body.chunks(1024) {
        chunked.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
        chunked.extend_from_slice(chunk);
        chunked.extend_from_slice(b"\r\n");
    }
    chunked.extend_from_slice(b"0\r\n\r\n");
    let address = server.base.trim_start_matches("http://").to_owned();
    let mut stream = tokio::net::TcpStream::connect(&address)
        .await
        .expect("connect");
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {alice}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: 8\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.expect("head");
    stream.write_all(&chunked).await.expect("body");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.expect("read");
    let text = String::from_utf8_lossy(&response);
    let (head, payload) = text.split_once("\r\n\r\n").expect("HTTP response");
    assert!(head.starts_with("HTTP/1.1 413"), "{head}");
    let json = parse_body(payload);
    assert_eq!(code(&json), "file_too_large", "{json}");
    assert_eq!(json["details"]["limit_bytes"], LIMIT);
    assert_eq!(env.messages(env.whatsapp), 0);
    assert_eq!(env.outbox(env.whatsapp), 0);
    assert_eq!(env.attachments(env.org), 0);
}

#[derive(Clone)]
struct FakeS3 {
    bucket: String,
    objects: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl FakeS3 {
    fn stored(&self) -> usize {
        self.objects.lock().expect("fake s3 lock").len()
    }
}

fn parse_s3_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.strip_prefix("bytes=")?;
    let (start, end) = spec.split_once('-')?;
    let start: u64 = start.parse().ok()?;
    let last = len.checked_sub(1)?;
    let end: u64 = if end.is_empty() {
        last
    } else {
        end.parse::<u64>().ok()?.min(last)
    };
    if start > end || start >= len {
        return None;
    }
    Some((start, end))
}

async fn fake_s3_handler(
    State(fake): State<FakeS3>,
    method: axum::http::Method,
    uri: Uri,
    headers: axum::http::HeaderMap,
    body: Bytes,
) -> Response {
    let path = uri.path().trim_start_matches('/');
    let prefix = format!("{}/", fake.bucket);
    let key = path.strip_prefix(&prefix).unwrap_or("");
    match method {
        axum::http::Method::HEAD => {
            if key.is_empty() {
                return axum::http::StatusCode::OK.into_response();
            }
            let objects = fake.objects.lock().expect("fake s3 lock");
            let Some(bytes) = objects.get(key) else {
                return axum::http::StatusCode::NOT_FOUND.into_response();
            };
            let mut response = axum::http::StatusCode::OK.into_response();
            if let Ok(value) = axum::http::HeaderValue::from_str(&bytes.len().to_string()) {
                response
                    .headers_mut()
                    .insert(axum::http::header::CONTENT_LENGTH, value);
            }
            response
        }
        axum::http::Method::PUT => {
            if key.is_empty() {
                return axum::http::StatusCode::BAD_REQUEST.into_response();
            }
            fake.objects
                .lock()
                .expect("fake s3 lock")
                .insert(key.to_owned(), body.to_vec());
            axum::http::StatusCode::OK.into_response()
        }
        axum::http::Method::GET => {
            if key.is_empty() {
                return axum::http::StatusCode::OK.into_response();
            }
            let objects = fake.objects.lock().expect("fake s3 lock");
            let Some(bytes) = objects.get(key) else {
                return axum::http::StatusCode::NOT_FOUND.into_response();
            };
            if let Some(range) = headers
                .get(axum::http::header::RANGE)
                .and_then(|value| value.to_str().ok())
            {
                let Some((start, end)) = parse_s3_range(range, bytes.len() as u64) else {
                    let mut response =
                        axum::http::StatusCode::RANGE_NOT_SATISFIABLE.into_response();
                    if let Ok(value) =
                        axum::http::HeaderValue::from_str(&format!("bytes */{}", bytes.len()))
                    {
                        response
                            .headers_mut()
                            .insert(axum::http::header::CONTENT_RANGE, value);
                    }
                    return response;
                };
                let slice = bytes[start as usize..=end as usize].to_vec();
                let mut response = (axum::http::StatusCode::PARTIAL_CONTENT, slice).into_response();
                if let Ok(value) = axum::http::HeaderValue::from_str(&format!(
                    "bytes {start}-{end}/{}",
                    bytes.len()
                )) {
                    response
                        .headers_mut()
                        .insert(axum::http::header::CONTENT_RANGE, value);
                }
                if let Ok(value) = axum::http::HeaderValue::from_str(&(end - start + 1).to_string())
                {
                    response
                        .headers_mut()
                        .insert(axum::http::header::CONTENT_LENGTH, value);
                }
                return response;
            }
            let length = bytes.len();
            let mut response = (axum::http::StatusCode::OK, bytes.clone()).into_response();
            if let Ok(value) = axum::http::HeaderValue::from_str(&length.to_string()) {
                response
                    .headers_mut()
                    .insert(axum::http::header::CONTENT_LENGTH, value);
            }
            response
        }
        _ => axum::http::StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn start_fake_s3(bucket: &str) -> (String, FakeS3) {
    let fake = FakeS3 {
        bucket: bucket.to_owned(),
        objects: Arc::new(Mutex::new(HashMap::new())),
    };
    let app = axum::Router::new()
        .fallback(fake_s3_handler)
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake s3 port");
    let address = listener.local_addr().expect("fake s3 address");
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{address}"), fake)
}

fn ogg_opus() -> Vec<u8> {
    let mut bytes = b"OggS".to_vec();
    bytes.extend_from_slice(&[0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    bytes.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00]);
    bytes.extend_from_slice(b"OpusHead");
    bytes.extend_from_slice(&[0x01, 0x02, 0x38, 0x01, 0x80, 0xbb, 0x00, 0x00]);
    bytes
}

fn peak_rss_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(value) = line.strip_prefix("VmHWM:") {
            let kb: u64 = value.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

#[tokio::test]
async fn html_upload_is_accepted_and_served_as_octet_stream_attachment() {
    let env = Env::new("html-safe");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let html = b"<html><body>hello</body></html>";
    let (status, body) = upload(&server, &path, &alice, "html-key", None, "page.html", html).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    assert_eq!(body["message"]["attachments"][0]["mime"], "text/html");
    let (status, headers, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, html);
    assert_eq!(headers["content-type"], "application/octet-stream");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(disposition.starts_with("attachment;"), "{disposition}");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    assert_eq!(headers["accept-ranges"], "bytes");
}

#[tokio::test]
async fn audio_upload_is_accepted_and_served_inline() {
    let env = Env::new("audio-upload");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let audio = ogg_opus();
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "audio-key",
        None,
        "voice-message.ogg",
        &audio,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    assert_eq!(body["message"]["attachments"][0]["mime"], "audio/ogg");
    let (status, headers, bytes) = download(
        &server,
        &env.attachment_path(env.org, env.whatsapp, attachment),
        &alice,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, audio);
    assert_eq!(headers["content-type"], "audio/ogg");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(disposition.starts_with("inline;"), "{disposition}");
}

#[tokio::test]
async fn attachment_range_serves_local_bytes_and_rejects_invalid_ranges() {
    let env = Env::new("range-local");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let file = png_of_len(1024);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "range-local-key",
        None,
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    let route = env.attachment_path(env.org, env.whatsapp, attachment);

    let (status, headers, bytes) = download(&server, &route, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, file);
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-length"], file.len().to_string());
    assert_eq!(headers["content-type"], "image/png");

    let (status, headers, bytes) = download_with_range(&server, &route, &alice, "bytes=0-0").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, vec![file[0]]);
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-0/{}", file.len())
    );
    assert_eq!(headers["content-length"], "1");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-type"], "image/png");

    let (status, headers, bytes) =
        download_with_range(&server, &route, &alice, "bytes=100-199").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file[100..=199].to_vec());
    assert_eq!(
        headers["content-range"],
        format!("bytes 100-199/{}", file.len())
    );
    assert_eq!(headers["content-length"], "100");

    let (status, headers, bytes) =
        download_with_range(&server, &route, &alice, "bytes=1000-").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file[1000..].to_vec());
    assert_eq!(
        headers["content-range"],
        format!("bytes 1000-1023/{}", file.len())
    );

    let (status, headers, bytes) = download_with_range(&server, &route, &alice, "bytes=-16").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file[1008..].to_vec());
    assert_eq!(
        headers["content-range"],
        format!("bytes 1008-1023/{}", file.len())
    );

    let (status, headers, bytes) =
        download_with_range(&server, &route, &alice, "bytes=0-99999").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file);
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-1023/{}", file.len())
    );

    for invalid in ["bytes=1024-", "bytes=10-5", "bytes=abc", "bytes=0-1,4-5"] {
        let (status, headers, bytes) = download_with_range(&server, &route, &alice, invalid).await;
        assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE, "{invalid}");
        assert_eq!(
            headers["content-range"],
            format!("bytes */{}", file.len()),
            "{invalid}"
        );
        assert!(bytes.is_empty(), "{invalid}");
    }
}

#[tokio::test]
async fn range_reads_keep_org_and_personal_line_access_checks() {
    let env = Env::new("range-access");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let bob = env.bob();
    let bia = env.bia();
    let file = png_of_len(64);
    let company_path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &company_path,
        &alice,
        "range-company",
        None,
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let company_attachment = attachment_id_of(&body);
    let company_route = env.attachment_path(env.org, env.whatsapp, company_attachment);

    let (status, headers, bytes) =
        download_with_range(&server, &company_route, &bob, "bytes=0-0").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, vec![file[0]]);
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-0/{}", file.len())
    );

    let (status, headers, bytes) =
        download_with_range(&server, &company_route, &bia, "bytes=0-0").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(headers.get("content-range").is_none());
    let json = parse_body(&String::from_utf8_lossy(&bytes));
    assert_eq!(code(&json), "forbidden");

    let integration = env
        .store
        .create_org_integration(
            env.org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("member line integration");
    let personal_agent = integration.agent_id;
    let personal_integration: IntegrationId = integration.id.parse().expect("integration id");
    env.store
        .set_integration_connection_state(env.org, personal_integration, "connected")
        .expect("connects the member line");
    let personal = create_conversation(
        &env.store,
        env.org,
        personal_agent,
        Some(personal_integration),
        "whatsapp",
        Some("5511000000777"),
        None,
    );
    let personal_path = env.conversations_path(personal, env.org);
    let (status, body) = upload(
        &server,
        &personal_path,
        &alice,
        "range-personal",
        None,
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let personal_attachment = attachment_id_of(&body);
    let personal_route = env.attachment_path(env.org, personal, personal_attachment);

    let (status, headers, bytes) =
        download_with_range(&server, &personal_route, &alice, "bytes=0-0").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, vec![file[0]]);
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-0/{}", file.len())
    );

    for range in ["bytes=0-0", "bytes=99999-"] {
        let (status, headers, bytes) =
            download_with_range(&server, &personal_route, &bob, range).await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{range}: {}",
            String::from_utf8_lossy(&bytes)
        );
        let json = parse_body(&String::from_utf8_lossy(&bytes));
        assert_eq!(code(&json), "not_found", "{range}");
        assert!(headers.get("content-range").is_none(), "{range}");
    }

    let (status, headers, _) =
        download_with_range(&server, &personal_route, &bia, "bytes=0-0").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(headers.get("content-range").is_none());
}

#[tokio::test]
async fn s3_range_reads_stream_from_the_media_store() {
    if !child_runs(
        "s3_range_reads_stream_from_the_media_store",
        &[
            ("POPH_ARQ09_S3_ACCESS", "fake-s3-access"),
            ("POPH_ARQ09_S3_SECRET", "fake-s3-secret"),
        ],
    ) {
        return;
    }
    let (endpoint, fake) = start_fake_s3("pop-harness-media-test").await;
    let env = Env::with("s3-range", move |config| {
        config.media.backend = MediaBackend::S3;
        config.media.s3 = Some(MediaS3Config {
            endpoint,
            region: "us-east-1".to_owned(),
            bucket: "pop-harness-media-test".to_owned(),
            prefix: "range-prefix/".to_owned(),
            path_style: true,
            access_key_env: "POPH_ARQ09_S3_ACCESS".to_owned(),
            secret_key_env: "POPH_ARQ09_S3_SECRET".to_owned(),
        });
    });
    let state = env.state();
    let media = state.media();
    assert!(media.is_s3());
    let server = Server::start(state).await;
    let alice = env.alice();
    let file = png_of_len(512);
    let sha = sha256_of(&file);
    let path = env.conversations_path(env.whatsapp, env.org);
    let (status, body) = upload(
        &server,
        &path,
        &alice,
        "s3-range-key",
        None,
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    assert!(media.exists(env.org, &sha).await.expect("head object"));
    assert_eq!(fake.stored(), 1);
    let local = env.blobs().join(env.org.to_string()).join(&sha);
    fs::remove_file(&local).expect("removes the local copy");
    let route = env.attachment_path(env.org, env.whatsapp, attachment);

    let (status, headers, bytes) = download(&server, &route, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, file);
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-length"], file.len().to_string());
    assert_eq!(headers["content-type"], "image/png");

    let (status, headers, bytes) = download_with_range(&server, &route, &alice, "bytes=0-0").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, vec![file[0]]);
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-0/{}", file.len())
    );
    assert_eq!(headers["content-length"], "1");

    let (status, headers, bytes) =
        download_with_range(&server, &route, &alice, "bytes=100-199").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file[100..=199].to_vec());
    assert_eq!(
        headers["content-range"],
        format!("bytes 100-199/{}", file.len())
    );

    let (status, headers, bytes) = download_with_range(&server, &route, &alice, "bytes=-16").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(bytes, file[496..].to_vec());
    assert_eq!(
        headers["content-range"],
        format!("bytes 496-511/{}", file.len())
    );

    for invalid in ["bytes=512-", "bytes=10-5"] {
        let (status, headers, bytes) = download_with_range(&server, &route, &alice, invalid).await;
        assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE, "{invalid}");
        assert_eq!(
            headers["content-range"],
            format!("bytes */{}", file.len()),
            "{invalid}"
        );
        assert!(bytes.is_empty(), "{invalid}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hundred_megabyte_upload_streams_to_disk_within_memory_budget() {
    const TEST_NAME: &str =
        "conversation_files::hundred_megabyte_upload_streams_to_disk_within_memory_budget";
    const MARKER: &str = "POPH_ARQ09_MEMORY_CHILD";
    if std::env::var(MARKER).as_deref() != Ok(TEST_NAME) {
        let output =
            std::process::Command::new(std::env::current_exe().expect("current test executable"))
                .args(["--exact", TEST_NAME, "--nocapture"])
                .env(MARKER, TEST_NAME)
                .output()
                .expect("child test process");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = format!("{stdout}\n{stderr}");
        if let Some(line) = combined.lines().find(|line| line.contains("peak RSS")) {
            eprintln!("{line}");
        }
        assert!(
            output.status.success(),
            "child `{TEST_NAME}` failed:\n{combined}"
        );
        return;
    }
    const SIZE: u64 = 104_857_600;
    const CHUNK: usize = 64 * 1024;
    let env = Env::with("hundred-megabytes", |config| {
        config.media.max_file_bytes = SIZE;
    });
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let path = env.conversations_path(env.whatsapp, env.org);
    let boundary = "arq09-hundred-boundary";
    let prefix = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"client_message_id\"\r\n\r\nhundred-megabytes\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"large.png\"\r\nContent-Type: image/png\r\n\r\n"
    )
    .into_bytes();
    let suffix = format!("\r\n--{boundary}--\r\n").into_bytes();
    let mut first = PNG.to_vec();
    first.resize(CHUNK, 0);
    let remaining = SIZE;
    let prefix_stream = futures::stream::once(async move { Ok::<Vec<u8>, std::io::Error>(prefix) });
    let data_stream = futures::stream::unfold(
        (Some(first), remaining),
        |(first, remaining_pending)| async move {
            let remaining_now = remaining_pending;
            if remaining_now == 0 {
                return None;
            }
            let chunk = match first {
                Some(bytes) => bytes,
                None => {
                    let take = remaining_now.min(CHUNK as u64) as usize;
                    vec![0u8; take]
                }
            };
            let consumed = chunk.len() as u64;
            Some((
                Ok::<Vec<u8>, std::io::Error>(chunk),
                (None, remaining_now.saturating_sub(consumed)),
            ))
        },
    );
    let suffix_stream = futures::stream::once(async move { Ok::<Vec<u8>, std::io::Error>(suffix) });
    let body_stream = prefix_stream.chain(data_stream).chain(suffix_stream);
    let response = server
        .client
        .post(server.path(&path))
        .bearer_auth(&alice)
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(reqwest::Body::wrap_stream(body_stream))
        .send()
        .await
        .expect("upload request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body = parse_body(&text);
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    assert!(
        env.leftover_uploads().is_empty(),
        "the upload temporary file is removed: {:?}",
        env.leftover_uploads()
    );
    let stored_size: i64 = env.sql(
        "SELECT size_bytes FROM attachments WHERE id = ?1",
        [attachment.to_string()],
    );
    assert_eq!(stored_size, SIZE as i64);
    let sha: String = env.sql(
        "SELECT sha256 FROM attachments WHERE id = ?1",
        [attachment.to_string()],
    );
    let blob = env.blobs().join(env.org.to_string()).join(&sha);
    assert_eq!(
        fs::metadata(&blob).expect("stored blob").len(),
        SIZE,
        "the whole file reached the blob"
    );
    if let Some(peak) = peak_rss_bytes() {
        eprintln!(
            "100 MiB upload peak RSS: {peak} bytes ({} MiB) measured from /proc/self/status VmHWM",
            peak / (1024 * 1024)
        );
        assert!(
            peak < 150 * 1024 * 1024,
            "peak RSS {} bytes exceeded the 150 MB budget",
            peak
        );
    }
}

#[tokio::test]
async fn personal_conversation_files_and_attachments_are_hidden_from_other_people() {
    let env = Env::new("personal-visibility");
    let server = Server::start(env.state()).await;
    let alice = env.alice();
    let bob = env.bob();
    let manager = env.manager();
    let token = env.org_token("org");
    let personal = create_conversation(
        &env.store,
        env.org,
        env.agent,
        Some(env.integration),
        "whatsapp",
        Some("5511000000888"),
        Some(env.first),
    );
    env.execute(
        "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
        rusqlite::params!["user:alice", personal.to_string()],
    );
    let file = png_of_len(96);
    let personal_path = env.conversations_path(personal, env.org);
    let (status, body) = upload(
        &server,
        &personal_path,
        &alice,
        "personal-owner-file",
        None,
        "photo.png",
        &file,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let attachment = attachment_id_of(&body);
    let route = env.attachment_path(env.org, personal, attachment);
    let messages = format!(
        "/admin/v1/orgs/{}/conversations/{personal}/messages",
        env.org
    );
    let (status, body) = get_json(&server, &messages, &alice).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _, bytes) = download(&server, &route, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, file);
    let message_count = env.messages(personal);
    let attachment_count = env.attachments(env.org);

    for (label, other) in [("bruno", &bob), ("gerente", &manager), ("token", &token)] {
        let (status, body) = upload(
            &server,
            &personal_path,
            other,
            &format!("personal-{label}"),
            None,
            "photo.png",
            &file,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} upload {body}");
        let (status, body) = get_json(&server, &messages, other).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} messages {body}");
        let (status, _, _) = download(&server, &route, other).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} download");
    }
    assert_eq!(env.messages(personal), message_count);
    assert_eq!(env.attachments(env.org), attachment_count);
}
