use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_files::FileConfig;
use poph_server::ServerState;
use poph_store::{
    Direction, Level as StoreLevel, NewAgent, NewChannelInboxItem, NewConversation, NewDepartment,
    NewMessage, NewOrg, NewOutboxItem, Origin, ReplyDelivery, ReplyThumbnail, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{
    AgentId, ConversationId, DeclaredPlugin, HarnessConfig, IntegrationId, MessageId, OrgId,
};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const PEER: &str = "5511999990100";
const OTHER_PEER: &str = "5511999990101";
const JPEG_HEADER: [u8; 3] = [0xFF, 0xD8, 0xFF];

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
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
        let pair =
            ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519 pair");
        Self {
            key: EncodingKey::from_ed_der(document.as_ref()),
            kid: kid.to_owned(),
            public: base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(pair.public_key().as_ref()),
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
            "sid": "sid-replies",
            "amr": ["pwd"],
            "jti": "jti-replies",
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
        ]),
        ..ExternalAuthConfig::default()
    }
}

fn write_plugin(folder: &Path, kind: &str, reply: bool) -> PathBuf {
    let manifest = json!({
        "name": format!("Plugin {kind}"),
        "kind": kind,
        "version": "0.1.0-test",
        "protocol": 1,
        "capabilities": { "text": true, "reply": reply },
        "limits": {},
        "configuration": { "type": "object", "properties": {} },
        "secrets": { "type": "object", "properties": {} },
    });
    let manifest_text = serde_json::to_string(&manifest).expect("manifest");
    let script = folder.join(format!("{kind}_plugin.py"));
    let code = format!(
        "import json, sys\nmanifest = json.loads({manifest_text:?})\nfor line in sys.stdin:\n    line = line.strip()\n    if not line:\n        continue\n    message = json.loads(line)\n    if message.get(\"type\") == \"handshake\":\n        print(json.dumps({{\"type\": \"handshake_ok\", \"protocol\": 1, \"manifest\": manifest}}), flush=True)\n    elif message.get(\"type\") == \"shutdown\":\n        sys.exit(0)\n"
    );
    fs::write(&script, code).expect("plugin script");
    script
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
    candidates.into_iter().find(|path| path.is_file()).unwrap_or_else(|| {
        panic!("poph-extractor binary not found; build the poph-files crate before running this test")
    })
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../poph-files/tests/fixtures")
        .join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
    org: OrgId,
    other_org: OrgId,
    agent: AgentId,
    other_agent: AgentId,
    integration: IntegrationId,
    dept_a: poph_types::DepartmentId,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::with_whatsapp_reply(label, true).await
    }

    async fn with_whatsapp_reply(label: &str, whatsapp_reply: bool) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-conversation-replies-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let whatsapp_plugin = write_plugin(&dir, "whatsapp", whatsapp_reply);
        let quiet_plugin = write_plugin(&dir, "quiet", false);
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.plugins.integrations = vec![
            DeclaredPlugin {
                kind: "whatsapp".to_owned(),
                program: PathBuf::from("python3"),
                arguments: vec![whatsapp_plugin.display().to_string()],
            },
            DeclaredPlugin {
                kind: "quiet".to_owned(),
                program: PathBuf::from("python3"),
                arguments: vec![quiet_plugin.display().to_string()],
            },
        ];
        config.validate().expect("valid configuration");
        let clock = Arc::new(AtomicI64::new(1_700_000_000_000));
        let store = Arc::new(
            Store::open(&config)
                .expect("opens the database")
                .with_clock(Arc::new(move || clock.fetch_add(10, Ordering::SeqCst))),
        );
        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Reply Org".to_owned(),
                    slug: format!("rp05-{label}"),
                    config_json: String::new(),
                },
                Some(TENANT_A.to_owned()),
            )
            .expect("creates the org")
            .id;
        let other_org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Other Org".to_owned(),
                    slug: format!("rp05-other-{label}"),
                    config_json: String::new(),
                },
                Some(TENANT_B.to_owned()),
            )
            .expect("creates the other org")
            .id;
        let agent = store
            .agents()
            .create(
                org,
                NewAgent {
                    name: "Reply Agent".to_owned(),
                    slug: format!("reply-agent-{label}"),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let other_agent = store
            .agents()
            .create(
                other_org,
                NewAgent {
                    name: "Other Agent".to_owned(),
                    slug: format!("other-agent-{label}"),
                    ..NewAgent::default()
                },
            )
            .expect("creates the other agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        store
            .set_integration_connection_state(org, integration, "connected")
            .expect("connects the integration");
        let dept_a = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates dept a")
            .id;
        let dept_b = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Sales".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates dept b")
            .id;
        store
            .department_memberships()
            .replace(org, dept_a, &["user:alice".to_owned()])
            .expect("adds alice");
        store
            .department_memberships()
            .replace(org, dept_b, &["user:zoe".to_owned()])
            .expect("adds zoe");
        Self {
            dir,
            store,
            config,
            signer,
            org,
            other_org,
            agent,
            other_agent,
            integration,
            dept_a,
        }
    }

    fn state(&self) -> ServerState {
        self.state_with_extractor(None)
    }

    fn state_with_extractor(&self, extractor: Option<PathBuf>) -> ServerState {
        let mut state =
            ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state");
        if let Some(path) = extractor {
            let mut files = FileConfig::default(self.config.blobs());
            files.extractor_path = Some(path);
            state = state.with_files(files);
        }
        state
    }

    fn token(&self, org: OrgId, label: &str, level: Option<StoreLevel>) -> String {
        let secret = format!("secret-{label}-{}", OrgId::generate());
        let created = self
            .store
            .tokens()
            .create_with_access(
                Some(org),
                label,
                &hash_argon2(&secret),
                level,
                poph_store::Audience::Api,
            )
            .expect("creates token");
        format!("poph_{}_{secret}", created.id)
    }

    fn token_actor(&self, bearer: &str) -> String {
        bearer
            .strip_prefix("poph_")
            .and_then(|rest| rest.split('_').next())
            .expect("token id in bearer")
            .to_owned()
    }

    fn external(&self, tenant: &str, subject: &str, role: &str) -> String {
        self.signer.token(subject, tenant, &[role])
    }

    fn set_personal(&self, conversation: ConversationId, owner: &str) {
        let connection =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens database");
        connection
            .execute(
                "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
                rusqlite::params![owner, conversation.to_string()],
            )
            .expect("sets the personal owner");
    }

    fn conversation(
        &self,
        org: OrgId,
        agent: AgentId,
        peer: Option<&str>,
        dept: Option<poph_types::DepartmentId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: if org == self.org {
                        Some(self.integration)
                    } else {
                        None
                    },
                    channel: "whatsapp".to_owned(),
                    external_peer: peer.map(str::to_owned),
                    target_department: dept,
                },
            )
            .expect("creates conversation")
            .id
    }

    fn plain_message(&self, org: OrgId, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: Some("Ana".to_owned()),
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes plain message")
            .id
    }

    fn inbound(
        &self,
        integration: IntegrationId,
        peer: &str,
        external_id: &str,
        text: &str,
    ) -> (ConversationId, MessageId) {
        let event = json!({
            "integration": integration.to_string(),
            "external_id": external_id,
            "peer": peer,
            "sender": null,
            "text": text,
            "attachments": [],
            "occurred_at": 1,
            "metadata": {
                "canal": "whatsapp",
                "remote_jid": format!("{peer}@s.whatsapp.net"),
                "from_me": false,
                "grupo": false,
                "instance": "loja",
            }
        });
        let received = self
            .store
            .inbox()
            .receive_from_channel(
                self.org,
                NewChannelInboxItem {
                    integration_id: integration,
                    channel: "whatsapp".to_owned(),
                    external_id: external_id.to_owned(),
                    peer: peer.to_owned(),
                    event_json: event.to_string(),
                    text: text.to_owned(),
                    attachments: Vec::new(),
                    customer_name: Some("Ana".to_owned()),
                },
            )
            .expect("seeds inbound");
        (received.message.conversation_id, received.message.id)
    }

    fn failed_target(&self, conversation: ConversationId) -> MessageId {
        let turn = self
            .store
            .turns()
            .start(self.org, conversation, None)
            .expect("starts turn")
            .id;
        let (message, item) = self
            .store
            .messages()
            .write_with_output(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Agent,
                    author_name: None,
                    text: "failed".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn),
                },
                NewOutboxItem {
                    conversation_id: conversation,
                    turn_id: turn,
                    seq: 0,
                    kind: "text".to_owned(),
                    content_json: "{\"text\":\"failed\"}".to_owned(),
                },
            )
            .expect("writes outbound");
        self.store
            .outbox()
            .fail_send(self.org, item.id, "permanent", true)
            .expect("fails send");
        message.id
    }

    fn count(&self, sql: &str) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("sqlite");
        conn.query_row(sql, [], |row| row.get(0)).expect("count")
    }

    fn counts(&self) -> (i64, i64, i64, i64, i64) {
        (
            self.count("SELECT count(*) FROM messages"),
            self.count("SELECT count(*) FROM outbox"),
            self.count("SELECT count(*) FROM message_replies"),
            self.count("SELECT count(*) FROM org_events"),
            self.count("SELECT count(*) FROM attachments"),
        )
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn serve(state: ServerState) -> (String, oneshot::Sender<()>) {
    let app = poph_server::router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let (disable, signal) = oneshot::channel();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = signal.await;
            })
            .await;
    });
    (address, disable)
}

struct Response {
    status: reqwest::StatusCode,
    json: Value,
    text: String,
}

async fn call(
    base: &str,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client");
    let mut request = match method {
        "GET" => client.get(format!("{base}{path}")),
        _ => client.post(format!("{base}{path}")),
    };
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn messages_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/messages")
}

fn files_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/files")
}

fn internal_messages_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/internal-conversations/{conversation}/messages")
}

fn internal_files_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/internal-conversations/{conversation}/files")
}

struct Part<'a> {
    name: &'a str,
    filename: Option<&'a str>,
    content_type: Option<&'a str>,
    data: &'a [u8],
}

fn text_part<'a>(name: &'a str, data: &'a str) -> Part<'a> {
    Part {
        name,
        filename: None,
        content_type: None,
        data: data.as_bytes(),
    }
}

fn multipart_body(boundary: &str, parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        match part.filename {
            Some(filename) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n",
                    part.name, filename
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
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(part.data);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

async fn post_multipart(base: &str, path: &str, token: &str, parts: &[Part<'_>]) -> Response {
    let boundary = "rp05-reply-boundary";
    let body = multipart_body(boundary, parts);
    let response = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .expect("HTTP client")
        .post(format!("{base}{path}"))
        .bearer_auth(token)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn jpeg_thumbnail_bytes() -> Vec<u8> {
    let mut bytes = JPEG_HEADER.to_vec();
    bytes.resize(16_000, 0);
    bytes
}

#[tokio::test]
async fn conversation_reply_happy_path_lists_author_rules_and_internal_routes() {
    let c = Scenario::new("happy").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let actor = c.token_actor(&token);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "Is this it?");
    let (base, _disable) = serve(c.state()).await;

    let sent = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "Yes, that is it.",
            "client_message_id": "msg-reply-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let message = &sent.json["message"];
    assert_eq!(message["can_reply"], true);
    assert_eq!(message["reply"]["state"], "linked");
    assert_eq!(message["reply"]["message_id"], target.to_string());
    assert_eq!(message["reply"]["author"]["kind"], "contact");
    assert_eq!(message["reply"]["author"]["id"], Value::Null);
    assert_eq!(message["reply"]["author"]["name"], "Ana");
    assert_eq!(
        message["reply"]["author"]["participant_number"],
        Value::Null
    );
    assert_eq!(message["reply"]["kind"], "text");
    assert_eq!(message["reply"]["text"], "Is this it?");
    assert_eq!(message["reply"]["delivery"], "pending");
    assert_eq!(message["reply"]["thumbnail"], Value::Null);

    let listed = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let items = listed.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["id"], target.to_string());
    assert_eq!(items[0]["can_reply"], true);
    assert_eq!(items[0]["reply"], Value::Null);
    assert_eq!(items[1]["id"], message["id"]);
    assert_eq!(items[1]["can_reply"], true);
    assert_eq!(items[1]["reply"]["state"], "linked");

    let member_message = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "Team message",
            "client_message_id": "msg-member-1",
        })),
    )
    .await;
    assert_eq!(
        member_message.status,
        reqwest::StatusCode::CREATED,
        "{}",
        member_message.text
    );
    let member_id = member_message.json["message"]["id"].clone();
    let member_reply = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "Replying to team",
            "client_message_id": "msg-reply-member",
            "reply_to_message_id": member_id,
        })),
    )
    .await;
    assert_eq!(
        member_reply.status,
        reqwest::StatusCode::CREATED,
        "{}",
        member_reply.text
    );
    assert_eq!(
        member_reply.json["message"]["reply"]["author"]["kind"],
        "member"
    );
    assert_eq!(member_reply.json["message"]["reply"]["author"]["id"], actor);

    let png = fixture("avatar-clean.png");
    let png_target = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "file-target-1"),
            Part {
                name: "file",
                filename: Some("foto.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        png_target.status,
        reqwest::StatusCode::CREATED,
        "{}",
        png_target.text
    );
    let target_file_id = png_target.json["message"]["id"].clone();
    let file_reply = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "file-reply-1"),
            text_part("caption", "here"),
            text_part(
                "reply_to_message_id",
                target_file_id.as_str().expect("target id"),
            ),
            Part {
                name: "file",
                filename: Some("reply.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_reply.status,
        reqwest::StatusCode::CREATED,
        "{}",
        file_reply.text
    );
    assert_eq!(file_reply.json["message"]["can_reply"], true);
    assert_eq!(file_reply.json["message"]["reply"]["state"], "linked");
    assert_eq!(
        file_reply.json["message"]["reply"]["message_id"],
        target_file_id
    );
    assert_eq!(
        file_reply.json["message"]["reply"]["author"]["kind"],
        "member"
    );
    assert_eq!(file_reply.json["message"]["reply"]["author"]["id"], actor);

    let internal = call(
        &base,
        "POST",
        &format!("/admin/v1/orgs/{org}/internal-conversations"),
        Some(&token),
        Some(json!({"title": "Team", "participant_ids": []})),
    )
    .await;
    assert_eq!(
        internal.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal.text
    );
    let internal_id = internal.json["id"]
        .as_str()
        .expect("internal id")
        .to_owned();
    let internal_target = call(
        &base,
        "POST",
        &format!("/admin/v1/orgs/{org}/internal-conversations/{internal_id}/messages"),
        Some(&token),
        Some(json!({"text": "Did anyone see this?"})),
    )
    .await;
    assert_eq!(
        internal_target.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal_target.text
    );
    let internal_target_id = internal_target.json["id"].clone();
    assert_eq!(internal_target.json["can_reply"], true);
    assert_eq!(internal_target.json["reply"], Value::Null);
    let internal_reply = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_id.parse().expect("internal uuid")),
        Some(&token),
        Some(json!({
            "text": "Yes, I did",
            "reply_to_message_id": internal_target_id,
        })),
    )
    .await;
    assert_eq!(
        internal_reply.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal_reply.text
    );
    assert_eq!(internal_reply.json["can_reply"], true);
    assert_eq!(internal_reply.json["reply"]["state"], "linked");
    assert_eq!(
        internal_reply.json["reply"]["message_id"],
        internal_target_id
    );
    assert_eq!(internal_reply.json["reply"]["author"]["kind"], "member");
    assert_eq!(internal_reply.json["reply"]["author"]["id"], actor);
    assert_eq!(internal_reply.json["reply"]["delivery"], Value::Null);

    let internal_file_target = post_multipart(
        &base,
        &internal_files_path(org, internal_id.parse().expect("internal uuid")),
        &token,
        &[
            text_part("client_message_id", "internal-file-target"),
            Part {
                name: "file",
                filename: Some("table.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        internal_file_target.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal_file_target.text
    );
    let internal_file_target_id = internal_file_target.json["id"].clone();
    let internal_file_reply = post_multipart(
        &base,
        &internal_files_path(org, internal_id.parse().expect("internal uuid")),
        &token,
        &[
            text_part("client_message_id", "internal-file-reply"),
            text_part(
                "reply_to_message_id",
                internal_file_target_id.as_str().expect("id"),
            ),
            Part {
                name: "file",
                filename: Some("reply.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        internal_file_reply.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal_file_reply.text
    );
    assert_eq!(internal_file_reply.json["can_reply"], true);
    assert_eq!(internal_file_reply.json["reply"]["state"], "linked");
    assert_eq!(
        internal_file_reply.json["reply"]["message_id"],
        internal_file_target_id
    );
    assert_eq!(internal_file_reply.json["reply"]["delivery"], Value::Null);

    let internal_list = call(
        &base,
        "GET",
        &internal_messages_path(org, internal_id.parse().expect("internal uuid")),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        internal_list.status,
        reqwest::StatusCode::OK,
        "{}",
        internal_list.text
    );
    let internal_items = internal_list.json["items"].as_array().expect("items");
    for item in internal_items {
        assert_eq!(item["can_reply"], true);
        assert!(item.get("reply").is_some());
    }
}

#[tokio::test]
async fn conversation_reply_errors_are_contract_codes_without_writes() {
    let c = Scenario::new("errors").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "original");
    let other_conversation = c.conversation(org, c.agent, Some(OTHER_PEER), Some(c.dept_a));
    let other_target = c.plain_message(org, other_conversation, "other conversation");
    let other_conversation_b =
        c.conversation(c.other_org, c.other_agent, Some("5511888880000"), None);
    let other_org_target = c.plain_message(c.other_org, other_conversation_b, "other org");
    let (base, _disable) = serve(c.state()).await;

    let before = c.counts();
    let missing = MessageId::generate();
    let not_found_body = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "reply",
            "client_message_id": "nf-1",
            "reply_to_message_id": missing.to_string(),
        })),
    )
    .await;
    assert_eq!(
        not_found_body.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        not_found_body.text
    );
    assert_eq!(not_found_body.json["code"], "reply_target_not_found");
    let other_conversation_body = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "reply",
            "client_message_id": "nf-2",
            "reply_to_message_id": other_target.to_string(),
        })),
    )
    .await;
    let other_org_body = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "reply",
            "client_message_id": "nf-3",
            "reply_to_message_id": other_org_target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        other_conversation_body.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        other_conversation_body.text
    );
    assert_eq!(
        other_org_body.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        other_org_body.text
    );
    assert_eq!(not_found_body.text, other_conversation_body.text);
    assert_eq!(not_found_body.text, other_org_body.text);
    assert_eq!(
        other_conversation_body.json["code"],
        "reply_target_not_found"
    );

    let png = fixture("avatar-clean.png");
    let file_not_found = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "nf-file-1"),
            text_part("reply_to_message_id", &missing.to_string()),
            Part {
                name: "file",
                filename: Some("x.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_not_found.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        file_not_found.text
    );
    assert_eq!(file_not_found.json["code"], "reply_target_not_found");

    let before_after_errors = c.counts();
    assert_eq!(
        before_after_errors, before,
        "no message, outbox, reply, event or attachment is written"
    );

    let internal = call(
        &base,
        "POST",
        &format!("/admin/v1/orgs/{org}/internal-conversations"),
        Some(&token),
        Some(json!({"title": "Team", "participant_ids": []})),
    )
    .await;
    let internal_id: ConversationId = internal.json["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");
    let internal_other = call(
        &base,
        "POST",
        &format!("/admin/v1/orgs/{org}/internal-conversations"),
        Some(&token),
        Some(json!({"title": "Other", "participant_ids": []})),
    )
    .await;
    let internal_other_id: ConversationId = internal_other.json["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");
    let internal_other_message = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_other_id),
        Some(&token),
        Some(json!({"text": "from another internal chat"})),
    )
    .await;
    let internal_other_message_id = internal_other_message.json["id"].clone();
    let before_internal = c.counts();
    let internal_not_found = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_id),
        Some(&token),
        Some(json!({
            "text": "reply",
            "reply_to_message_id": missing.to_string(),
        })),
    )
    .await;
    let internal_other_body = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_id),
        Some(&token),
        Some(json!({
            "text": "reply",
            "reply_to_message_id": internal_other_message_id,
        })),
    )
    .await;
    assert_eq!(
        internal_not_found.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        internal_not_found.text
    );
    assert_eq!(internal_not_found.json["code"], "reply_target_not_found");
    assert_eq!(
        internal_other_body.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        internal_other_body.text
    );
    assert_eq!(internal_not_found.text, internal_other_body.text);
    assert_eq!(c.counts(), before_internal, "internal 404 writes nothing");

    let malformed = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "reply",
            "client_message_id": "bad-1",
            "reply_to_message_id": "not-a-message",
        })),
    )
    .await;
    assert_eq!(
        malformed.status,
        reqwest::StatusCode::BAD_REQUEST,
        "{}",
        malformed.text
    );
    assert_eq!(malformed.json["code"], "validation_error");

    let file_malformed = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "bad-file-1"),
            text_part("reply_to_message_id", ""),
            Part {
                name: "file",
                filename: Some("x.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_malformed.status,
        reqwest::StatusCode::BAD_REQUEST,
        "{}",
        file_malformed.text
    );

    let quoted = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "original reply",
            "client_message_id": "keep-reply",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        quoted.status,
        reqwest::StatusCode::CREATED,
        "{}",
        quoted.text
    );
}

#[tokio::test]
async fn conversation_reply_visibility_and_write_level_rules() {
    let c = Scenario::new("visibility").await;
    let org = c.org;
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "visible");
    let (base, _disable) = serve(c.state()).await;
    let zoe = c.external(TENANT_A, "zoe", "operator");
    let viewer = c.external(TENANT_A, "alice", "viewer");
    let read_token = c.token(org, "reader", Some(StoreLevel::Read));
    let write_token = c.token(org, "writer", Some(StoreLevel::Write));

    let zoe_get = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&zoe),
        None,
    )
    .await;
    assert_eq!(
        zoe_get.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        zoe_get.text
    );
    let before = c.counts();
    let zoe_send = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&zoe),
        Some(json!({
            "text": "must not send",
            "client_message_id": "zoe-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        zoe_send.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        zoe_send.text
    );
    assert_eq!(c.counts(), before, "a hidden member writes nothing");

    let viewer_send = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&viewer),
        Some(json!({
            "text": "must not send",
            "client_message_id": "viewer-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        viewer_send.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        viewer_send.text
    );
    let read_send = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&read_token),
        Some(json!({
            "text": "must not send",
            "client_message_id": "read-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        read_send.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        read_send.text
    );
    assert_eq!(c.counts(), before, "a read-only caller writes nothing");

    let read_list = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&read_token),
        None,
    )
    .await;
    assert_eq!(
        read_list.status,
        reqwest::StatusCode::OK,
        "{}",
        read_list.text
    );
    assert_eq!(read_list.json["items"][0]["can_reply"], false);

    let quoted = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&write_token),
        Some(json!({
            "text": "allowed",
            "client_message_id": "writer-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        quoted.status,
        reqwest::StatusCode::CREATED,
        "{}",
        quoted.text
    );
    let viewer_list = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&viewer),
        None,
    )
    .await;
    assert_eq!(
        viewer_list.status,
        reqwest::StatusCode::OK,
        "{}",
        viewer_list.text
    );
    assert_eq!(viewer_list.json["items"][0]["can_reply"], false);
    assert_eq!(viewer_list.json["items"][1]["can_reply"], false);
    assert_eq!(viewer_list.json["items"][1]["reply"]["state"], "linked");

    let alice = c.external(TENANT_A, "alice", "operator");
    let alice_send = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&alice),
        Some(json!({
            "text": "alice allowed",
            "client_message_id": "alice-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(
        alice_send.status,
        reqwest::StatusCode::CREATED,
        "{}",
        alice_send.text
    );
    assert_eq!(alice_send.json["message"]["reply"]["state"], "linked");
}

#[tokio::test]
async fn conversation_reply_idempotency_same_target_and_conflict_for_another() {
    let c = Scenario::new("repeat").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let first = c.plain_message(org, conversation, "primeira");
    let second = c.plain_message(org, conversation, "segunda");
    let (base, _disable) = serve(c.state()).await;
    let body = |target: MessageId| {
        json!({
            "text": "mesma",
            "client_message_id": "same-key",
            "reply_to_message_id": target.to_string(),
        })
    };
    let created = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(body(first)),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let repeated = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(body(first)),
    )
    .await;
    assert_eq!(
        repeated.status,
        reqwest::StatusCode::OK,
        "{}",
        repeated.text
    );
    assert_eq!(repeated.json["repeated"], true);
    assert_eq!(
        repeated.json["message"]["id"],
        created.json["message"]["id"]
    );
    assert_eq!(
        repeated.json["message"]["reply"]["message_id"],
        first.to_string()
    );
    let conflict = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(body(second)),
    )
    .await;
    assert_eq!(
        conflict.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        conflict.text
    );
    assert_eq!(conflict.json["code"], "idempotency_conflict");
    let no_reply_conflict = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({"text": "mesma", "client_message_id": "same-key"})),
    )
    .await;
    assert_eq!(
        no_reply_conflict.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        no_reply_conflict.text
    );
    assert_eq!(no_reply_conflict.json["code"], "idempotency_conflict");
    assert_eq!(
        c.count("SELECT count(*) FROM message_replies WHERE message_id = (SELECT id FROM messages WHERE external_id = 'same-key')"),
        1
    );

    let png = fixture("avatar-clean.png");
    let file_created = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "file-key"),
            text_part("reply_to_message_id", &first.to_string()),
            Part {
                name: "file",
                filename: Some("a.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        file_created.text
    );
    let file_repeated = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "file-key"),
            text_part("reply_to_message_id", &first.to_string()),
            Part {
                name: "file",
                filename: Some("a.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_repeated.status,
        reqwest::StatusCode::OK,
        "{}",
        file_repeated.text
    );
    assert_eq!(file_repeated.json["repeated"], true);
    let file_conflict = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "file-key"),
            text_part("reply_to_message_id", &second.to_string()),
            Part {
                name: "file",
                filename: Some("a.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_conflict.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        file_conflict.text
    );
    assert_eq!(file_conflict.json["code"], "idempotency_conflict");
}

#[tokio::test]
async fn conversation_reply_channel_capability_follows_the_manifest() {
    let c = Scenario::with_whatsapp_reply("capability-off", false).await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "original");
    let quiet: IntegrationId = c
        .store
        .create_integration(org, c.agent, "quiet".to_owned(), "active".to_owned())
        .expect("quiet integration")
        .id
        .parse()
        .expect("id");
    let quiet_conversation = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: c.agent,
                integration_id: Some(quiet),
                channel: "quiet".to_owned(),
                external_peer: Some(PEER.to_owned()),
                target_department: Some(c.dept_a),
            },
        )
        .expect("quiet conversation")
        .id;
    let quiet_target = c.plain_message(org, quiet_conversation, "quiet");
    let test_conversation = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: c.agent,
                integration_id: None,
                channel: "test".to_owned(),
                external_peer: None,
                target_department: Some(c.dept_a),
            },
        )
        .expect("test conversation")
        .id;
    let test_target = c.plain_message(org, test_conversation, "test");
    let (base, _disable) = serve(c.state()).await;

    let list = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(list.status, reqwest::StatusCode::OK, "{}", list.text);
    assert_eq!(list.json["items"][0]["can_reply"], false);
    for (label, conversation_id, target_id) in [
        ("whatsapp-false", conversation, target),
        ("quiet-false", quiet_conversation, quiet_target),
        ("test-undeclared", test_conversation, test_target),
    ] {
        let response = call(
            &base,
            "POST",
            &messages_path(org, conversation_id),
            Some(&token),
            Some(json!({
                "text": "no",
                "client_message_id": format!("unsupported-{label}"),
                "reply_to_message_id": target_id.to_string(),
            })),
        )
        .await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::CONFLICT,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "reply_not_supported", "{label}");
    }
    let png = fixture("avatar-clean.png");
    let before = c.counts();
    let file_unsupported = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "unsupported-file"),
            text_part("reply_to_message_id", &target.to_string()),
            Part {
                name: "file",
                filename: Some("x.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        file_unsupported.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        file_unsupported.text
    );
    assert_eq!(file_unsupported.json["code"], "reply_not_supported");
    assert_eq!(c.counts(), before, "an unsupported reply writes nothing");
}

#[tokio::test]
async fn conversation_reply_rejects_system_tool_failed_and_unaddressable_targets() {
    let c = Scenario::new("not-citable").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let (base, _disable) = serve(c.state()).await;
    let system = c
        .store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::System,
                origin: Origin::Agent,
                author_name: None,
                text: "system event".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("system message")
        .id;
    let tool = c
        .store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Outbound,
                role: Role::Tool,
                origin: Origin::Agent,
                author_name: None,
                text: "tool".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("tool message")
        .id;
    let failed = c.failed_target(conversation);
    let unaddressable = c
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: c.agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: None,
                target_department: Some(c.dept_a),
            },
        )
        .expect("unaddressable conversation")
        .id;
    let unaddressable_target = c.plain_message(org, unaddressable, "without address");
    let normal = c.plain_message(org, conversation, "normal");

    let list = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&token),
        None,
    )
    .await;
    let items = list.json["items"].as_array().expect("items");
    let can_reply_of = |id: &MessageId| {
        items
            .iter()
            .find(|item| item["id"] == id.to_string())
            .and_then(|item| item["can_reply"].as_bool())
            .expect("can_reply")
    };
    assert!(!can_reply_of(&system));
    assert!(!can_reply_of(&tool));
    assert!(!can_reply_of(&failed));
    assert!(can_reply_of(&normal));
    let unaddressable_list = call(
        &base,
        "GET",
        &messages_path(org, unaddressable),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(unaddressable_list.json["items"][0]["can_reply"], false);

    for (label, conversation_id, target_id) in [
        ("system", conversation, system),
        ("tool", conversation, tool),
        ("failed", conversation, failed),
        ("unaddressable", unaddressable, unaddressable_target),
    ] {
        let response = call(
            &base,
            "POST",
            &messages_path(org, conversation_id),
            Some(&token),
            Some(json!({
                "text": "no",
                "client_message_id": format!("reject-{label}"),
                "reply_to_message_id": target_id.to_string(),
            })),
        )
        .await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::CONFLICT,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "reply_not_supported", "{label}");
    }

    let internal = call(
        &base,
        "POST",
        &format!("/admin/v1/orgs/{org}/internal-conversations"),
        Some(&token),
        Some(json!({"title": "Team", "participant_ids": []})),
    )
    .await;
    let internal_id: ConversationId = internal.json["id"]
        .as_str()
        .expect("id")
        .parse()
        .expect("uuid");
    let internal_system = c
        .store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: internal_id,
                direction: Direction::Outbound,
                role: Role::System,
                origin: Origin::Agent,
                author_name: None,
                text: "evento do sistema".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("internal system message")
        .id;
    let internal_person = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_id),
        Some(&token),
        Some(json!({"text": "pessoa"})),
    )
    .await;
    assert_eq!(
        internal_person.status,
        reqwest::StatusCode::CREATED,
        "{}",
        internal_person.text
    );
    assert_eq!(internal_person.json["can_reply"], true);
    let internal_list = call(
        &base,
        "GET",
        &internal_messages_path(org, internal_id),
        Some(&token),
        None,
    )
    .await;
    let internal_items = internal_list.json["items"].as_array().expect("items");
    let system_item = internal_items
        .iter()
        .find(|item| item["id"] == internal_system.to_string())
        .expect("system item");
    assert_eq!(system_item["can_reply"], false);
    let person_item = internal_items
        .iter()
        .find(|item| item["id"] == internal_person.json["id"])
        .expect("person item");
    assert_eq!(person_item["can_reply"], true);
    let internal_reject = call(
        &base,
        "POST",
        &internal_messages_path(org, internal_id),
        Some(&token),
        Some(json!({
            "text": "no",
            "reply_to_message_id": internal_system.to_string(),
        })),
    )
    .await;
    assert_eq!(
        internal_reject.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        internal_reject.text
    );
    assert_eq!(internal_reject.json["code"], "reply_not_supported");
}

#[tokio::test]
async fn conversation_reply_thumbnail_page_limit_keeps_newest_within_one_mebibyte() {
    let c = Scenario::new("thumbs").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "original");
    let resolved = c
        .store
        .replies()
        .resolve_target(org, conversation, target)
        .expect("resolve target");
    let thumbnail = ReplyThumbnail {
        mime: "image/jpeg".to_owned(),
        data: STANDARD.encode(jpeg_thumbnail_bytes()),
    };
    const TOTAL: usize = 60;
    for index in 0..TOTAL {
        let message = c
            .store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    origin: Origin::Human,
                    author_name: Some("Op".to_owned()),
                    text: format!("reply {index:02}"),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("reply message");
        c.store
            .replies()
            .insert_outbound(
                org,
                conversation,
                message.id,
                &resolved,
                Some(ReplyDelivery::Pending),
            )
            .expect("insert reply");
        assert!(
            c.store
                .replies()
                .set_thumbnail(org, message.id, Some(thumbnail.clone()))
                .expect("set thumbnail")
        );
    }
    let (base, _disable) = serve(c.state()).await;
    let listed = call(
        &base,
        "GET",
        &format!("{}?limit=200", messages_path(org, conversation)),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let items = listed.json["items"].as_array().expect("items");
    let replies: Vec<&Value> = items
        .iter()
        .filter(|item| item["reply"].is_object())
        .collect();
    assert_eq!(replies.len(), TOTAL);
    let newest_fit = 49usize;
    for item in &replies {
        let text = item["text"].as_str().expect("text");
        let number: usize = text.trim_start_matches("reply ").parse().expect("number");
        let expected_thumbnail = number >= TOTAL - newest_fit;
        assert_eq!(
            item["reply"]["thumbnail"].is_object(),
            expected_thumbnail,
            "reply {number} thumbnail presence"
        );
        if expected_thumbnail {
            assert_eq!(item["reply"]["thumbnail"]["mime"], "image/jpeg");
            assert!(item["reply"]["thumbnail"]["data"].as_str().is_some());
        }
    }
}

#[tokio::test]
async fn conversation_reply_thumbnail_is_generated_by_the_extractor() {
    let c = Scenario::new("thumbnail-ok").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let (base, _disable) = serve(c.state_with_extractor(Some(real_extractor_path()))).await;
    let png = fixture("avatar-clean.png");
    let original = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "thumb-original"),
            Part {
                name: "file",
                filename: Some("foto.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        original.status,
        reqwest::StatusCode::CREATED,
        "{}",
        original.text
    );
    let original_id = original.json["message"]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let reply = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "beautiful",
            "client_message_id": "thumb-reply",
            "reply_to_message_id": original_id,
        })),
    )
    .await;
    assert_eq!(reply.status, reqwest::StatusCode::CREATED, "{}", reply.text);
    let thumbnail = &reply.json["message"]["reply"]["thumbnail"];
    assert!(thumbnail.is_object(), "{}", reply.text);
    let mime = thumbnail["mime"].as_str().expect("mime");
    assert!(mime == "image/jpeg" || mime == "image/png", "{mime}");
    let data = thumbnail["data"].as_str().expect("data");
    let decoded = STANDARD.decode(data).expect("base64");
    assert!(!decoded.is_empty());
    assert!(decoded.len() <= poph_store::LIMIT_REPLY_THUMBNAIL_BYTES);
    let listed = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&token),
        None,
    )
    .await;
    let reply_item = listed.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == reply.json["message"]["id"])
        .expect("reply item");
    assert_eq!(reply_item["reply"]["thumbnail"]["mime"], mime);
}

#[tokio::test]
async fn conversation_reply_thumbnail_timeout_keeps_the_reply_without_thumbnail() {
    let c = Scenario::new("thumbnail-timeout").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let slow = c.dir.join("slow-extractor.sh");
    fs::write(&slow, "#!/bin/sh\nsleep 10\n").expect("slow script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let (base, _disable) = serve(c.state_with_extractor(Some(slow))).await;
    let png = fixture("avatar-clean.png");
    let original = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "slow-original"),
            Part {
                name: "file",
                filename: Some("foto.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        original.status,
        reqwest::StatusCode::CREATED,
        "{}",
        original.text
    );
    let original_id = original.json["message"]["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let started = Instant::now();
    let reply = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "too late",
            "client_message_id": "slow-reply",
            "reply_to_message_id": original_id,
        })),
    )
    .await;
    let elapsed = started.elapsed();
    assert_eq!(reply.status, reqwest::StatusCode::CREATED, "{}", reply.text);
    assert_eq!(reply.json["message"]["reply"]["state"], "linked");
    assert_eq!(reply.json["message"]["reply"]["thumbnail"], Value::Null);
    assert!(
        elapsed < Duration::from_millis(3000),
        "the extractor timeout must finish the request quickly, took {elapsed:?}"
    );

    let failing = c.dir.join("failing-extractor.sh");
    fs::write(&failing, "#!/bin/sh\nexit 1\n").expect("failing script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&failing, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let (second_base, _second_disable) = serve(c.state_with_extractor(Some(failing))).await;
    let failed_reply = call(
        &second_base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "failed",
            "client_message_id": "failing-reply",
            "reply_to_message_id": original_id,
        })),
    )
    .await;
    assert_eq!(
        failed_reply.status,
        reqwest::StatusCode::CREATED,
        "{}",
        failed_reply.text
    );
    assert_eq!(failed_reply.json["message"]["reply"]["state"], "linked");
    assert_eq!(
        failed_reply.json["message"]["reply"]["thumbnail"],
        Value::Null
    );
}

#[tokio::test]
async fn multiple_files_send_the_quote_only_where_the_client_sends_it() {
    let c = Scenario::new("multi-files").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "original");
    let (base, _disable) = serve(c.state()).await;
    let png = fixture("avatar-clean.png");
    let first = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "multi-1"),
            text_part("reply_to_message_id", &target.to_string()),
            Part {
                name: "file",
                filename: Some("um.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::CREATED, "{}", first.text);
    assert_eq!(first.json["message"]["reply"]["state"], "linked");
    let second = post_multipart(
        &base,
        &files_path(org, conversation),
        &token,
        &[
            text_part("client_message_id", "multi-2"),
            Part {
                name: "file",
                filename: Some("dois.png"),
                content_type: Some("image/png"),
                data: &png,
            },
        ],
    )
    .await;
    assert_eq!(
        second.status,
        reqwest::StatusCode::CREATED,
        "{}",
        second.text
    );
    assert_eq!(second.json["message"]["reply"], Value::Null);
    assert_eq!(c.count("SELECT count(*) FROM message_replies"), 1);
}

#[tokio::test]
async fn conversation_reply_keeps_preview_push_unread_and_events_unchanged() {
    let c = Scenario::new("invariants").await;
    let org = c.org;
    let token = c.token(org, "op", None);
    let (conversation, _target) = c.inbound(c.integration, PEER, "WA-RP-1", "hello");
    let target = c
        .store
        .messages()
        .list(org, conversation, poph_store::Page::with_limit(10))
        .expect("list messages")[0]
        .id;
    let (base, _disable) = serve(c.state()).await;

    let before = call(
        &base,
        "GET",
        &format!("/admin/v1/orgs/{org}/conversations"),
        Some(&token),
        None,
    )
    .await;
    let before_item = before.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == conversation.to_string())
        .expect("conversation item");
    assert_eq!(before_item["unread"], 1);
    let before_outbox = c.count("SELECT count(*) FROM outbox");
    let before_events = c.count("SELECT count(*) FROM org_events");
    let sent = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&token),
        Some(json!({
            "text": "reply with quote",
            "client_message_id": "invariants-1",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let after = call(
        &base,
        "GET",
        &format!("/admin/v1/orgs/{org}/conversations"),
        Some(&token),
        None,
    )
    .await;
    let after_item = after.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == conversation.to_string())
        .expect("conversation item");
    assert_eq!(
        after_item["unread"], 1,
        "outbound reply does not change unread"
    );
    let last = &after_item["last_message"];
    let mut keys: Vec<&str> = last
        .as_object()
        .expect("last message")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    assert_eq!(keys, vec!["at", "author_name", "media", "origin", "text"]);
    assert_eq!(last["text"], "reply with quote");
    assert_eq!(last["origin"], "human");
    assert!(last.get("reply").is_none());
    assert!(last.get("can_reply").is_none());
    assert_eq!(
        c.count("SELECT count(*) FROM outbox"),
        before_outbox + 1,
        "one outbox item as in a message without quote; push reads these events"
    );
    assert_eq!(
        c.count("SELECT count(*) FROM org_events"),
        before_events + 2,
        "message.created and conversation.updated only, as in a message without quote"
    );
    let payload: String = {
        let conn = rusqlite::Connection::open(c.store.harness_path()).expect("sqlite");
        conn.query_row(
            "SELECT payload_json FROM outbox WHERE message_id = ?1",
            [sent.json["message"]["id"].as_str().expect("id")],
            |row| row.get(0),
        )
        .expect("outbox payload")
    };
    let payload: Value = serde_json::from_str(&payload).expect("payload json");
    assert_eq!(
        payload["text"], "**[op]**:\nreply with quote",
        "the queued text keeps the same prefix as a message without quote"
    );
    assert_eq!(c.count("SELECT count(*) FROM push_subscriptions"), 0);
}

#[tokio::test]
async fn personal_conversation_replies_are_hidden_from_other_people() {
    let c = Scenario::new("personal-visibility").await;
    let org = c.org;
    let conversation = c.conversation(org, c.agent, Some(PEER), Some(c.dept_a));
    let target = c.plain_message(org, conversation, "personal reply target");
    c.set_personal(conversation, "user:ana");
    c.store
        .department_memberships()
        .replace(
            org,
            c.dept_a,
            &[
                "user:alice".to_owned(),
                "user:ana".to_owned(),
                "user:bruno".to_owned(),
            ],
        )
        .expect("replaces the department members");
    let ana = c.external(TENANT_A, "ana", "operator");
    let bruno = c.external(TENANT_A, "bruno", "operator");
    let gerente = c.external(TENANT_A, "gerente", "manager");
    let token = c.token(org, "writer", Some(StoreLevel::Write));
    let (base, _disable) = serve(c.state()).await;

    let before = c.counts();
    for (label, other) in [("bruno", &bruno), ("gerente", &gerente), ("token", &token)] {
        let listed = call(
            &base,
            "GET",
            &messages_path(org, conversation),
            Some(other),
            None,
        )
        .await;
        assert_eq!(
            listed.status,
            reqwest::StatusCode::NOT_FOUND,
            "{label} {}",
            listed.text
        );
        assert!(
            !listed.text.contains("personal reply target"),
            "{label} {}",
            listed.text
        );
        let sent = call(
            &base,
            "POST",
            &messages_path(org, conversation),
            Some(other),
            Some(json!({
                "text": "must not send",
                "client_message_id": format!("{label}-personal"),
                "reply_to_message_id": target.to_string(),
            })),
        )
        .await;
        assert_eq!(
            sent.status,
            reqwest::StatusCode::NOT_FOUND,
            "{label} {}",
            sent.text
        );
    }
    assert_eq!(c.counts(), before, "a hidden conversation writes nothing");

    let own_list = call(
        &base,
        "GET",
        &messages_path(org, conversation),
        Some(&ana),
        None,
    )
    .await;
    assert_eq!(
        own_list.status,
        reqwest::StatusCode::OK,
        "{}",
        own_list.text
    );
    let sent = call(
        &base,
        "POST",
        &messages_path(org, conversation),
        Some(&ana),
        Some(json!({
            "text": "owner reply",
            "client_message_id": "ana-personal",
            "reply_to_message_id": target.to_string(),
        })),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["message"]["reply"]["state"], "linked");
}
