use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_files::blob;
use poph_server::ServerState;
use poph_store::{
    Direction, NewChannelAttachment, NewConversation, NewMessage, NewOrg, NewOutboxItem, Role,
    Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use poph_types::{AgentId, AttachmentId, ConversationId, HarnessConfig, OrgId, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::hmac;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_conversation-media";
const SIGNING_KEY: &str = "conversation-media-test-key";
const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";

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
        ]),
        ..ExternalAuthConfig::default()
    }
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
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

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    blobs: PathBuf,
    store: std::sync::Arc<Store>,
    token_a: String,
    token_b: String,
    org_a: OrgId,
    org_b: OrgId,
    conversation_a: ConversationId,
    conversation_b: ConversationId,
    agent_a: AgentId,
    signer: Signer,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-conversation-media-{label}-{}-{timestamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let signer = Signer::new("key-1");
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");
        let blobs = config.blobs();

        let store = std::sync::Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(std::sync::Arc::clone(&store), config)
            .expect("server state")
            .with_media_signing_key(Secret::new(SIGNING_KEY.to_owned()));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let mut scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            folder,
            blobs,
            store,
            token_a: String::new(),
            token_b: String::new(),
            org_a: OrgId::generate(),
            org_b: OrgId::generate(),
            conversation_a: ConversationId::generate(),
            conversation_b: ConversationId::generate(),
            agent_a: AgentId::generate(),
            signer,
            disable: Some(disable),
        };
        scenario.wait_boot().await;
        scenario.prepare().await;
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

    async fn prepare(&mut self) {
        self.org_a = self.create_org("Org A", "org-a");
        self.org_b = self.create_org("Org B", "org-b");
        self.token_a = self.create_token(self.org_a, "org a").await;
        self.token_b = self.create_token(self.org_b, "org b").await;
        self.agent_a = self
            .create_agent(self.org_a, &self.token_a, "agent-a")
            .await;
        let agent_b = self
            .create_agent(self.org_b, &self.token_b, "agent-b")
            .await;
        self.conversation_a = self.seed_conversation(self.org_a, self.agent_a);
        self.conversation_b = self.seed_conversation(self.org_b, agent_b);
        self.seed_message(self.org_a, self.conversation_a);
        self.seed_message(self.org_b, self.conversation_b);
    }

    fn create_org(&self, name: &str, slug: &str) -> OrgId {
        let tenant = if slug == "org-a" { TENANT_A } else { TENANT_B };
        self.store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: name.to_owned(),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                Some(tenant.to_owned()),
            )
            .expect("creates the org")
            .id
    }

    fn external(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, TENANT_A, roles)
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

    async fn create_token(&self, org: OrgId, label: &str) -> String {
        let (status, body) = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                Some(json!({ "label": label })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token").to_owned()
    }

    async fn create_agent(&self, org: OrgId, token: &str, slug: &str) -> AgentId {
        let (status, body) = self
            .ask_with_token(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/agents"),
                token,
                Some(json!({ "name": format!("Agent {slug}"), "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create agent: {body}");
        body["id"]
            .as_str()
            .expect("agent id")
            .parse()
            .expect("agent id")
    }

    fn seed_conversation(&self, org: OrgId, agent: AgentId) -> ConversationId {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "test".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("conversation")
            .id
    }

    fn seed_message(&self, org: OrgId, conversation: ConversationId) -> AttachmentId {
        let written = blob::write(&self.blobs, org, PNG).expect("write blob");
        let message = self
            .store
            .messages()
            .write_with_attachments(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: "here is the file".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                &[NewChannelAttachment {
                    name: "photo.png".to_owned(),
                    mime: "image/png".to_owned(),
                    size_bytes: PNG.len() as u64,
                    sha256: written.sha256.clone(),
                    blob_path: format!("{org}/{}", written.sha256),
                    extracted_text: None,
                    extraction_status: "skipped",
                    stored_at: None,
                }],
            )
            .expect("message with attachment");
        serde_json::from_str::<Vec<String>>(&message.attachments_json)
            .expect("attachment ids")
            .first()
            .expect("attachment id")
            .parse()
            .expect("attachment id")
    }

    fn seed_file(
        &self,
        org: OrgId,
        conversation: ConversationId,
        name: &str,
        mime: &str,
        bytes: &[u8],
    ) -> AttachmentId {
        let written = blob::write(&self.blobs, org, bytes).expect("write blob");
        let message = self
            .store
            .messages()
            .write_with_attachments(
                org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: "sent a file".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: poph_store::Origin::Agent,
                    author_name: None,
                },
                &[NewChannelAttachment {
                    name: name.to_owned(),
                    mime: mime.to_owned(),
                    size_bytes: bytes.len() as u64,
                    sha256: written.sha256.clone(),
                    blob_path: format!("{org}/{}", written.sha256),
                    extracted_text: None,
                    extraction_status: "skipped",
                    stored_at: None,
                }],
            )
            .expect("message with attachment");
        serde_json::from_str::<Vec<String>>(&message.attachments_json)
            .expect("attachment ids")
            .first()
            .expect("attachment id")
            .parse()
            .expect("attachment id")
    }

    async fn ask(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.ask_with_token(method, path, TOKEN_GLOBAL, body).await
    }

    async fn ask_with_token(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn download(
        &self,
        path: &str,
        token: &str,
    ) -> (StatusCode, reqwest::header::HeaderMap, Vec<u8>) {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .expect("HTTP request");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.bytes().await.expect("body").to_vec();
        (status, headers, bytes)
    }

    async fn first_attachment(&self) -> Value {
        let route = format!(
            "/admin/v1/orgs/{}/conversations/{}/messages",
            self.org_a, self.conversation_a
        );
        let (status, body) = self
            .ask_with_token(Method::GET, &route, &self.token_a, None)
            .await;
        assert_eq!(status, StatusCode::OK, "messages: {body}");
        body["items"][0]["attachments"][0].clone()
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

#[tokio::test]
async fn messages_list_the_signed_url_of_each_attachment() {
    let c = Scenario::new("listing").await;
    let attachment = c.first_attachment().await;
    let id = attachment["id"].as_str().expect("attachment id");
    assert_eq!(attachment["name"], "photo.png");
    assert_eq!(attachment["mime"], "image/png");
    assert_eq!(attachment["size_bytes"], PNG.len());
    let url = attachment["url"].as_str().expect("signed url");
    assert!(
        url.starts_with(&format!(
            "/admin/v1/orgs/{}/conversations/{}/attachments/{id}?exp=",
            c.org_a, c.conversation_a
        )),
        "{url}"
    );
    let query = url.split_once('?').expect("query").1;
    let exp: u64 = query
        .split('&')
        .find_map(|part| part.strip_prefix("exp="))
        .expect("exp")
        .parse()
        .expect("numeric exp");
    let now = now_seconds();
    assert!(exp > now, "{exp} > {now}");
    assert!(exp <= now + 600, "{exp} within the short ttl");
    assert!(query.contains("&sig="), "{url}");

    let (status, headers, bytes) = c.download(url, &c.token_a).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG, "bytes identical to the stored blob");
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(headers["content-length"], PNG.len().to_string());
    assert_eq!(
        headers["x-content-sha256"],
        blob::sha256_hex(PNG),
        "sha256 of the served content"
    );
}

#[tokio::test]
async fn agent_file_reply_is_listed_with_its_attachment_after_the_turn() {
    let c = Scenario::new("agent-file-reply").await;
    let conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000200".to_owned()),
                target_department: None,
            },
        )
        .expect("whatsapp conversation");
    let turn = c
        .store
        .turns()
        .start(c.org_a, conversation.id, Some(c.agent_a))
        .expect("agent turn");
    let sha256 = "b".repeat(64);
    let blob_ref = format!("{}/{sha256}", c.org_a);
    c.store
        .outbox()
        .enqueue(
            c.org_a,
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 31,
                kind: "file".to_owned(),
                content_json: json!({
                    "blob_ref": blob_ref,
                    "file_id": "0190a1f6-a5cd-7000-8000-000000000001",
                    "name": "catalog.pdf",
                    "mime": "application/pdf",
                    "size_bytes": 4096,
                    "sha256": sha256,
                })
                .to_string(),
            },
        )
        .expect("queues the file output");
    let after = c
        .store
        .org_events()
        .list_since(c.org_a, None, 1000)
        .expect("lists events before the reply")
        .last()
        .map(|event| event.seq)
        .unwrap_or(0);
    let (message, _) = c
        .store
        .messages()
        .write_with_output(
            c.org_a,
            NewMessage {
                conversation_id: conversation.id,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: poph_store::Origin::Agent,
                author_name: None,
                text: "I am sending the catalog.".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: Some(turn.id),
            },
            NewOutboxItem {
                conversation_id: conversation.id,
                turn_id: turn.id,
                seq: 0,
                kind: "text".to_owned(),
                content_json: json!({"text": "I am sending the catalog."}).to_string(),
            },
        )
        .expect("writes the agent reply");
    let events = c
        .store
        .org_events()
        .list_since(c.org_a, Some(after), 1000)
        .expect("lists events after the reply");
    let created = events
        .iter()
        .find(|event| {
            event.kind == "message.created"
                && event.conversation_id == Some(conversation.id)
                && serde_json::from_str::<Value>(&event.payload)
                    .ok()
                    .and_then(|payload| {
                        payload
                            .get("message_id")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .as_deref()
                    == Some(message.id.to_string().as_str())
        })
        .expect("the agent reply publishes message.created");
    assert_eq!(
        serde_json::from_str::<Value>(&created.payload).expect("payload")["direction"],
        "out"
    );

    let route = format!(
        "/admin/v1/orgs/{}/conversations/{}/messages",
        c.org_a, conversation.id
    );
    let (status, body) = c
        .ask_with_token(Method::GET, &route, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::OK, "messages: {body}");
    let reply = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == message.id.to_string())
        .expect("agent reply in the detail");
    let attachments = reply["attachments"].as_array().expect("attachments");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["name"], "catalog.pdf");
    assert_eq!(attachments[0]["mime"], "application/pdf");
    assert_eq!(attachments[0]["size_bytes"], 4096);
    assert!(attachments[0]["url"].is_string());
}

#[tokio::test]
async fn bad_or_expired_signature_answers_403_while_the_bearer_alone_reads() {
    let c = Scenario::new("signature").await;
    let attachment = c.first_attachment().await;
    let url = attachment["url"].as_str().expect("signed url").to_owned();
    let (path, query) = url.split_once('?').expect("query");

    let (status, headers, bytes) = c.download(path, &c.token_a).await;
    assert_eq!(status, StatusCode::OK, "bearer only");
    assert_eq!(bytes, PNG, "bytes without the signature");
    assert_eq!(headers["content-type"], "image/png");

    let mut tampered = url.clone();
    let last = tampered.pop().expect("signature character");
    tampered.push(if last == '0' { '1' } else { '0' });
    assert!(!query.is_empty(), "query present");

    let (status, body) = c
        .ask_with_token(Method::GET, &tampered, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "tampered: {body}");
    assert_eq!(code(&body), "invalid_signature");

    let (status, body) = c
        .ask_with_token(
            Method::GET,
            &format!("{path}?exp={}", now_seconds() + 60),
            &c.token_a,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "unsigned exp: {body}");
    assert_eq!(code(&body), "invalid_signature");

    let id: AttachmentId = attachment["id"].as_str().expect("id").parse().expect("id");
    let exp = now_seconds().saturating_sub(10);
    let expired = format!(
        "{path}?{}",
        signed_query(c.org_a, c.conversation_a, id, exp)
    );
    let (status, body) = c
        .ask_with_token(Method::GET, &expired, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "expired: {body}");
    assert_eq!(code(&body), "invalid_signature");
}

#[tokio::test]
async fn attachment_of_another_organization_answers_404() {
    let c = Scenario::new("isolation").await;
    let foreign = format!(
        "/admin/v1/orgs/{}/conversations/{}/attachments/{}",
        c.org_a,
        c.conversation_a,
        c.seed_message(c.org_b, c.conversation_b)
    );
    let (status, body) = c
        .ask_with_token(Method::GET, &foreign, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "foreign attachment: {body}");

    let attachment = c.first_attachment().await;
    let path = attachment["url"]
        .as_str()
        .expect("signed url")
        .split_once('?')
        .expect("query")
        .0
        .to_owned();
    let (status, body) = c.ask_with_token(Method::GET, &path, &c.token_b, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "foreign token: {body}");
}

#[tokio::test]
async fn messages_publish_the_media_contract_fields_and_last_message_media() {
    let c = Scenario::new("contract-fields").await;
    let first = c.first_attachment().await;
    let attachment_id: AttachmentId = first["id"].as_str().expect("id").parse().expect("id");
    let connection = rusqlite::Connection::open(c.store.harness_path()).expect("sqlite");
    connection
        .execute(
            "UPDATE attachments
                SET name = 'voice-message.ogg', mime = 'audio/ogg', media_state = 'ready',
                    media_reason = NULL, kind = 'audio', voice = 1, forwarded = 1,
                    dangerous = 0, duration_ms = 42000, extraction_status = 'ok',
                    extraction_reason = NULL, extraction_truncated = 1,
                    transcription_status = 'ok', transcription_text = 'hello there',
                    transcription_language = 'en',
                    transcription_model = 'whisper-large-v3-turbo',
                    transcription_cost_micros = 1250
              WHERE id = ?1",
            [attachment_id.to_string()],
        )
        .expect("updates the attachment");
    let route = format!(
        "/admin/v1/orgs/{}/conversations/{}/messages",
        c.org_a, c.conversation_a
    );
    let (status, body) = c
        .ask_with_token(Method::GET, &route, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let attachment = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|item| item["attachments"].as_array())
        .flatten()
        .find(|attachment| attachment["id"] == attachment_id.to_string())
        .expect("attachment in the listing");
    assert_eq!(attachment["name"], "voice-message.ogg");
    assert_eq!(attachment["mime"], "audio/ogg");
    assert_eq!(attachment["size_bytes"], PNG.len());
    assert!(attachment["url"].is_string());
    assert_eq!(attachment["media_state"], "ready");
    assert_eq!(attachment["media_reason"], Value::Null);
    assert_eq!(attachment["kind"], "audio");
    assert_eq!(attachment["voice"], true);
    assert_eq!(attachment["forwarded"], true);
    assert_eq!(attachment["dangerous"], false);
    assert_eq!(attachment["duration_ms"], 42000);
    assert_eq!(attachment["extraction_status"], "ok");
    assert_eq!(attachment["extraction_reason"], Value::Null);
    assert_eq!(attachment["extraction_truncated"], true);
    assert_eq!(attachment["transcription_status"], "ok");
    assert_eq!(attachment["transcription_text"], "hello there");
    assert_eq!(attachment["transcription_language"], "en");
    assert_eq!(attachment["transcription_model"], "whisper-large-v3-turbo");
    assert_eq!(attachment["transcription_cost_micros"], 1250);

    let empty_conversation = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000009999".to_owned()),
                target_department: None,
            },
        )
        .expect("conversation without attachment")
        .id;
    c.store
        .messages()
        .write(
            c.org_a,
            NewMessage {
                conversation_id: empty_conversation,
                direction: Direction::Outbound,
                role: Role::Assistant,
                origin: poph_store::Origin::Agent,
                author_name: None,
                text: "plain text message".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("message without attachment");

    let list_route = format!("/admin/v1/orgs/{}/conversations?limit=200", c.org_a);
    let (status, list) = c
        .ask_with_token(Method::GET, &list_route, &c.token_a, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let items = list["items"].as_array().expect("items");
    let with_media = items
        .iter()
        .find(|item| item["id"] == c.conversation_a.to_string())
        .expect("conversation with media");
    assert_eq!(
        with_media["last_message"]["media"],
        json!({
            "kind": "audio",
            "duration_ms": 42000,
            "name": "voice-message.ogg",
            "transcription": "hello there",
        })
    );
    let without_media = items
        .iter()
        .find(|item| item["id"] == empty_conversation.to_string())
        .expect("conversation without media");
    assert_eq!(without_media["last_message"]["media"], Value::Null);
    assert_eq!(without_media["last_message"]["text"], "plain text message");
}

#[tokio::test]
async fn active_types_are_never_served_as_displayable() {
    let c = Scenario::new("safe-mime").await;
    let cases: [(&str, &str, &[u8]); 4] = [
        ("page.html", "text/html", b"<html><body>hello</body></html>"),
        (
            "drawing.svg",
            "image/svg+xml",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        ),
        ("program.exe", "application/x-msdownload", b"MZ\x90\x00fake"),
        ("notes.txt", "text/plain", b"plain notes"),
    ];
    for (name, mime, bytes) in cases {
        let id = c.seed_file(c.org_a, c.conversation_a, name, mime, bytes);
        let route = format!(
            "/admin/v1/orgs/{}/conversations/{}/attachments/{id}",
            c.org_a, c.conversation_a
        );
        let (status, headers, body) = c.download(&route, &c.token_a).await;
        assert_eq!(status, StatusCode::OK, "{name}");
        assert_eq!(body, bytes, "{name}");
        assert_eq!(
            headers["content-type"], "application/octet-stream",
            "{name}"
        );
        let disposition = headers["content-disposition"]
            .to_str()
            .expect("disposition");
        assert!(
            disposition.starts_with("attachment;"),
            "{name}: {disposition}"
        );
        assert_eq!(headers["x-content-type-options"], "nosniff", "{name}");
        assert_eq!(
            headers["content-security-policy"], "default-src 'none'; sandbox",
            "{name}"
        );
        assert_eq!(headers["accept-ranges"], "bytes", "{name}");
    }

    let audio_id = c.seed_file(
        c.org_a,
        c.conversation_a,
        "voice.ogg",
        "audio/ogg",
        b"OggSfake-audio",
    );
    let audio_route = format!(
        "/admin/v1/orgs/{}/conversations/{}/attachments/{audio_id}",
        c.org_a, c.conversation_a
    );
    let (status, headers, _) = c.download(&audio_route, &c.token_a).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "audio/ogg");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(disposition.starts_with("inline;"), "{disposition}");

    let pdf_id = c.seed_file(
        c.org_a,
        c.conversation_a,
        "report.pdf",
        "application/pdf",
        b"%PDF-1.4\n%fake\n",
    );
    let pdf_route = format!(
        "/admin/v1/orgs/{}/conversations/{}/attachments/{pdf_id}",
        c.org_a, c.conversation_a
    );
    let (status, headers, _) = c.download(&pdf_route, &c.token_a).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/pdf");
    let disposition = headers["content-disposition"]
        .to_str()
        .expect("disposition");
    assert!(disposition.starts_with("inline;"), "{disposition}");
}

#[tokio::test]
async fn personal_conversation_media_is_hidden_from_other_people() {
    let c = Scenario::new("personal-media").await;
    let personal = c
        .store
        .conversations()
        .create(
            c.org_a,
            NewConversation {
                agent_id: c.agent_a,
                integration_id: None,
                channel: "test".to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("personal conversation")
        .id;
    c.set_personal(personal, "user:ana");
    let attachment = c.seed_message(c.org_a, personal);
    let ana = c.external("ana", &["operator"]);
    let bruno = c.external("bruno", &["operator"]);
    let gerente = c.external("gerente", &["manager"]);
    let token = c.token_a.clone();
    let messages_path = format!(
        "/admin/v1/orgs/{}/conversations/{personal}/messages",
        c.org_a
    );

    let (status, body) = c
        .ask_with_token(Method::GET, &messages_path, &ana, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let url = body["items"][0]["attachments"][0]["url"]
        .as_str()
        .expect("signed url")
        .to_owned();
    let (status, _, bytes) = c.download(&url, &ana).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, PNG);

    let query = signed_query(c.org_a, personal, attachment, now_seconds() + 600);
    let absolute = format!(
        "/admin/v1/orgs/{}/conversations/{personal}/attachments/{attachment}?{query}",
        c.org_a
    );
    for (label, other) in [("bruno", &bruno), ("gerente", &gerente), ("token", &token)] {
        let (status, body) = c
            .ask_with_token(Method::GET, &messages_path, other, None)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} messages {body}");
        let (status, _, _) = c.download(&absolute, other).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} signed attachment");
        let (status, _, _) = c.download(&url, other).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{label} listed attachment");
    }
}
