use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::{Stream, StreamExt};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_evolution::{ATTACHMENT_CAP, ConfigEvolution, EvolutionClient, SECRET_HEADER};
use poph_server::ServerState;
use poph_server::evolution::EvolutionChannel;
use poph_store::{
    Direction, NewAgent, NewChannelInboxItem, NewConversation, NewDepartment, NewDeviceMessage,
    NewMessage, NewOrg, NewOutboxItem, Origin, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, ConversationId, HarnessConfig, IntegrationId, MessageId, OrgId, Secret};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const WEBHOOK_SECRET: &str = "webhook-secret-rx04-test";
const EVOLUTION_KEY: &str = "evolution-key-rx04-test";
const PEER: &str = "5511999990000";
const PEER_JID: &str = "5511999990000@s.whatsapp.net";
const CANARY: &str = "CANARY-LEAK 5511999990010@s.whatsapp.net";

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
            "sid": "sid-reactions",
            "amr": ["pwd"],
            "jti": "jti-reactions",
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

const MODE_SUCCESS: u8 = 0;
const MODE_REFUSE: u8 = 1;
const MODE_SLOW: u8 = 2;

#[derive(Clone, Default)]
struct FakeEvolution {
    calls: Arc<std::sync::Mutex<Vec<Value>>>,
    mode: Arc<AtomicU8>,
    delay_ms: Arc<AtomicU64>,
    active: Arc<AtomicUsize>,
    max_active: Arc<AtomicUsize>,
    sent: Arc<AtomicU64>,
}

impl FakeEvolution {
    fn calls(&self) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn call_count(&self) -> usize {
        self.calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .len()
    }

    fn set_mode(&self, mode: u8) {
        self.mode.store(mode, Ordering::SeqCst);
    }

    fn set_delay(&self, delay: Duration) {
        self.delay_ms
            .store(delay.as_millis() as u64, Ordering::SeqCst);
    }

    fn max_active(&self) -> usize {
        self.max_active.load(Ordering::SeqCst)
    }

    fn reset_max_active(&self) {
        self.max_active.store(0, Ordering::SeqCst);
    }
}

async fn send_reaction(
    State(fake): State<FakeEvolution>,
    Path(_instance): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let active = fake.active.fetch_add(1, Ordering::SeqCst) + 1;
    fake.max_active.fetch_max(active, Ordering::SeqCst);
    fake.calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(body.clone());
    let mode = fake.mode.load(Ordering::SeqCst);
    let delay = fake.delay_ms.load(Ordering::SeqCst);
    if delay > 0 {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    let response = match mode {
        MODE_REFUSE => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "message": CANARY })),
        ),
        MODE_SLOW => {
            tokio::time::sleep(Duration::from_secs(11)).await;
            (StatusCode::OK, Json(json!({})))
        }
        _ => {
            let n = fake.sent.fetch_add(1, Ordering::SeqCst) + 1;
            let seconds = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .expect("clock")
                .as_secs() as i64;
            (
                StatusCode::OK,
                Json(json!({
                    "key": {
                        "id": format!("env-{n}"),
                        "remoteJid": body["key"]["remoteJid"],
                        "fromMe": true,
                    },
                    "messageTimestamp": seconds,
                })),
            )
        }
    };
    fake.active.fetch_sub(1, Ordering::SeqCst);
    response
}

async fn start_fake_evolution(fake: FakeEvolution) -> String {
    let router = Router::new()
        .route("/message/sendReaction/{instance}", post(send_reaction))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port of the fake Evolution");
    let address = listener
        .local_addr()
        .expect("address of the fake Evolution");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    format!("http://{address}")
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
    fake: FakeEvolution,
    evo_url: String,
    org: OrgId,
    other_org: OrgId,
    agent: AgentId,
    integration: IntegrationId,
    unconnected: IntegrationId,
    dept_a: poph_types::DepartmentId,
    dept_b: poph_types::DepartmentId,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-conversation-reactions-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.validate().expect("valid configuration");
        let store = Arc::new(Store::open(&config).expect("opens the database"));

        let org = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Reaction Org".to_owned(),
                    slug: format!("rx04-{label}"),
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
                    slug: format!("rx04-other-{label}"),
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
                    name: "Reaction Agent".to_owned(),
                    slug: "rx04-agent".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
            .id;
        let integration: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the integration")
            .id
            .parse()
            .expect("integration id");
        store
            .set_integration_connection_state(org, integration, "connected")
            .expect("marks the integration connected");
        let unconnected: IntegrationId = store
            .create_integration(org, agent, "whatsapp".to_owned(), "active".to_owned())
            .expect("creates the unconnected integration")
            .id
            .parse()
            .expect("unconnected integration id");
        let dept_a = store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: "Support".to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the first department")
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
            .expect("creates the second department")
            .id;
        let fake = FakeEvolution::default();
        let evo_url = start_fake_evolution(fake.clone()).await;
        Self {
            dir,
            store,
            config,
            signer,
            fake,
            evo_url,
            org,
            other_org,
            agent,
            integration,
            unconnected,
            dept_a,
            dept_b,
        }
    }

    fn channel(&self, with_client: bool) -> EvolutionChannel {
        let client = with_client.then(|| {
            EvolutionClient::new(
                ConfigEvolution::new(
                    self.evo_url.clone(),
                    "loja",
                    Secret::new(EVOLUTION_KEY.to_owned()),
                )
                .expect("fake Evolution configuration"),
            )
            .expect("fake Evolution client")
        });
        EvolutionChannel {
            org: self.org,
            instance: "loja".to_owned(),
            integration: self.integration,
            secret: Some(Secret::new(WEBHOOK_SECRET.to_owned())),
            client,
            attachment_limit: ATTACHMENT_CAP,
        }
    }

    fn state(&self) -> ServerState {
        self.state_with(vec![self.channel(true)])
    }

    fn state_with(&self, channels: Vec<EvolutionChannel>) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone())
            .expect("server state")
            .with_evolution_channels(channels)
    }

    fn org_token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("secret-{label}");
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash_argon2(&secret))
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
    }

    fn token_actor(&self, bearer: &str) -> String {
        bearer
            .strip_prefix("poph_")
            .and_then(|rest| rest.split('_').next())
            .expect("token id in the bearer")
            .to_owned()
    }

    fn external(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn member(&self, department: poph_types::DepartmentId, actor: &str) {
        self.store
            .department_memberships()
            .replace(self.org, department, &[actor.to_owned()])
            .expect("replaces the members");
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

    fn seed_inbound(
        &self,
        integration: IntegrationId,
        peer: &str,
        external_id: &str,
    ) -> (ConversationId, MessageId) {
        let event = json!({
            "integration": integration.to_string(),
            "external_id": external_id,
            "peer": peer,
            "sender": null,
            "text": "seed message",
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
                    text: "seed message".to_owned(),
                    attachments: Vec::new(),
                    customer_name: None,
                },
            )
            .expect("seeds the inbound message");
        (received.message.conversation_id, received.message.id)
    }

    fn seed_device(&self, peer: &str, external_id: &str) -> (ConversationId, MessageId) {
        let received = self
            .store
            .inbox()
            .receive_from_device(
                self.org,
                NewDeviceMessage {
                    integration_id: self.integration,
                    channel: "whatsapp".to_owned(),
                    peer: peer.to_owned(),
                    external_id: external_id.to_owned(),
                    text: "from the phone".to_owned(),
                    media: None,
                    occurred_at: 1_795_177_000_000,
                },
            )
            .expect("seeds the device message");
        (received.conversation, received.message.id)
    }

    fn seed_outbound(
        &self,
        conversation: ConversationId,
        peer: &str,
        external_id: &str,
    ) -> MessageId {
        let turn = self
            .store
            .turns()
            .start(self.org, conversation, None)
            .expect("starts the turn")
            .id;
        let (reply, item) = self
            .store
            .messages()
            .write_with_output(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Outbound,
                    role: Role::Assistant,
                    text: "reply".to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: Some(turn),
                    origin: Origin::Agent,
                    author_name: None,
                },
                NewOutboxItem {
                    conversation_id: conversation,
                    turn_id: turn,
                    seq: 0,
                    kind: "text".to_owned(),
                    content_json: "{\"text\":\"reply\"}".to_owned(),
                },
            )
            .expect("writes the outbound message");
        self.store
            .outbox()
            .confirm_send_with_id(self.org, item.id, Some(external_id))
            .expect("confirms the outbound message");
        let _ = peer;
        reply.id
    }

    fn whatsapp_conversation(
        &self,
        peer: &str,
        department: Option<poph_types::DepartmentId>,
    ) -> ConversationId {
        self.store
            .conversations()
            .create(
                self.org,
                NewConversation {
                    agent_id: self.agent,
                    integration_id: Some(self.integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
            .id
    }

    fn plain_message(&self, conversation: ConversationId, text: &str) -> MessageId {
        self.store
            .messages()
            .write(
                self.org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                    origin: Origin::Agent,
                    author_name: None,
                },
            )
            .expect("writes the plain message")
            .id
    }

    fn dirty_chats(&self, peer: &str) -> i64 {
        let conn =
            rusqlite::Connection::open(self.store.harness_path()).expect("opens the database");
        conn.query_row(
            "SELECT count(*) FROM message_reaction_dirty_chats
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3",
            rusqlite::params![self.org.to_string(), self.integration.to_string(), peer,],
            |row| row.get(0),
        )
        .expect("counts the dirty chats")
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
    status: StatusCode,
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
        "PUT" => client.put(format!("{base}{path}")),
        "DELETE" => client.delete(format!("{base}{path}")),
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

fn reaction_path(org: OrgId, conversation: ConversationId, message: MessageId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/messages/{message}/reaction")
}

fn messages_path(org: OrgId, conversation: ConversationId) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/messages")
}

fn batch_path(org: OrgId, conversation: ConversationId, query: &str) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/reactions?{query}")
}

fn account_group(response: &Value) -> Option<&Value> {
    response["reactions"]
        .as_array()
        .expect("reaction groups")
        .iter()
        .find(|group| {
            group["reactors"]
                .as_array()
                .expect("reactors")
                .iter()
                .any(|actor| actor["kind"] == "account")
        })
}

#[tokio::test]
async fn put_sets_changes_and_removes_the_account_reaction() {
    let c = Scenario::new("set").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-1");
    let token = c.org_token(c.org, "op-one");
    let actor = c.token_actor(&token);
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    let set = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    assert_eq!(set.json["message_id"], message.to_string());
    assert_eq!(set.json["revision"], 1);
    assert_eq!(set.json["can_react"], true);
    let group = account_group(&set.json).expect("the account reaction");
    assert_eq!(group["emoji"], "👍");
    assert_eq!(group["count"], 1);
    assert_eq!(group["reactors"][0]["kind"], "account");
    assert_eq!(group["reactors"][0]["operator_actor_id"], actor);
    assert_eq!(group["reactors"][0]["operator_name"], "op-one");

    let calls = c.fake.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["key"]["id"], "WA-MSG-1");
    assert_eq!(calls[0]["key"]["remoteJid"], PEER_JID);
    assert_eq!(calls[0]["key"]["fromMe"], false);
    assert_eq!(calls[0]["key"].get("participant"), None);
    assert_eq!(calls[0]["reaction"], "👍");

    let stored = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(stored.reactions_revision, 1);
    assert!(stored.can_react);
    assert_eq!(stored.reactions[0].emoji, "👍");
    assert_eq!(
        stored.reactions[0].reactors[0].operator_actor_id.as_deref(),
        Some(actor.as_str())
    );

    let changed = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text);
    assert_eq!(changed.json["revision"], 2);
    assert_eq!(
        account_group(&changed.json).expect("the changed reaction")["emoji"],
        "❤️"
    );

    let removed = call(&base, "DELETE", &path, Some(&token), None).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(removed.json["revision"], 3);
    assert_eq!(removed.json["reactions"], json!([]));
    let calls = c.fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1]["reaction"], "❤️");
    assert_eq!(calls[2]["reaction"], "");

    let removed_again = call(&base, "DELETE", &path, Some(&token), None).await;
    assert_eq!(
        removed_again.status,
        StatusCode::OK,
        "{}",
        removed_again.text
    );
    assert_eq!(
        removed_again.json["revision"], 3,
        "removing nothing changes nothing"
    );
    assert_eq!(c.fake.call_count(), 3, "no extra channel call");

    let _ = disable.send(());
}

#[tokio::test]
async fn noop_on_a_closed_conversation_returns_the_unchanged_state() {
    let c = Scenario::new("closed-noop").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-CLOSED-NOOP");
    let other = c
        .seed_inbound(c.integration, PEER, "WA-MSG-CLOSED-NOOP-2")
        .1;
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    let set = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);
    assert_eq!(set.json["revision"], 1);

    c.store
        .conversations()
        .close_by_agent(c.org, conversation, c.agent, "done".to_owned())
        .expect("closes the conversation");

    let again = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text);
    assert_eq!(
        again.json["revision"], 1,
        "the same value keeps the revision"
    );
    assert_eq!(
        again.json["can_react"], false,
        "a closed conversation cannot be reacted to"
    );
    assert_eq!(
        account_group(&again.json).expect("the kept reaction")["emoji"],
        "👍"
    );
    assert_eq!(
        c.fake.call_count(),
        1,
        "the no-op never reaches the channel"
    );

    let changed = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::CONFLICT, "{}", changed.text);
    assert_eq!(changed.json["code"], "conversation_closed");

    let removed = call(&base, "DELETE", &path, Some(&token), None).await;
    assert_eq!(removed.status, StatusCode::CONFLICT, "{}", removed.text);
    assert_eq!(removed.json["code"], "conversation_closed");

    let nothing_to_remove = call(
        &base,
        "DELETE",
        &reaction_path(c.org, conversation, other),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        nothing_to_remove.status,
        StatusCode::OK,
        "{}",
        nothing_to_remove.text
    );
    assert_eq!(nothing_to_remove.json["revision"], 0);
    assert_eq!(nothing_to_remove.json["reactions"], json!([]));
    assert_eq!(
        c.fake.call_count(),
        1,
        "refusals and no-ops never reach the channel"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn setting_the_current_value_again_is_a_noop() {
    let c = Scenario::new("noop").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-NOOP");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    let first = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text);
    assert_eq!(first.json["revision"], 1);

    let again = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text);
    assert_eq!(
        again.json["revision"], 1,
        "the same value keeps the revision"
    );

    let without_selector = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤" })),
    )
    .await;
    assert_eq!(
        without_selector.status,
        StatusCode::OK,
        "{}",
        without_selector.text
    );
    assert_eq!(
        without_selector.json["revision"], 1,
        "a variation selector alone is the same reaction"
    );
    assert_eq!(
        c.fake.call_count(),
        1,
        "the no-op never reaches the channel"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn invalid_emoji_is_rejected_before_any_channel_call() {
    let c = Scenario::new("invalid").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-INVALID");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    for emoji in ["", "a", "ab", "hello", ":smile:", "👍👍", "👍a", "#", "🏽"] {
        let response = call(
            &base,
            "PUT",
            &path,
            Some(&token),
            Some(json!({ "emoji": emoji })),
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{emoji:?}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "invalid_emoji", "{emoji:?}");
    }
    let missing = call(&base, "PUT", &path, Some(&token), Some(json!({}))).await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST, "{}", missing.text);
    let long = "👨‍👩‍👧‍👦".repeat(6);
    let too_long = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": long })),
    )
    .await;
    assert_eq!(
        too_long.status,
        StatusCode::BAD_REQUEST,
        "{}",
        too_long.text
    );
    assert_eq!(too_long.json["code"], "invalid_emoji");
    assert_eq!(
        c.fake.call_count(),
        0,
        "validation happens before the channel"
    );

    for emoji in ["👨‍👩‍👧‍👦", "👍🏽", "🇧🇷", "1️⃣"] {
        let response = call(
            &base,
            "PUT",
            &path,
            Some(&token),
            Some(json!({ "emoji": emoji })),
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::OK,
            "{emoji:?}: {}",
            response.text
        );
        assert_eq!(
            account_group(&response.json).expect("the account reaction")["emoji"],
            emoji
        );
    }

    let _ = disable.send(());
}

#[tokio::test]
async fn closed_unavailable_disconnected_and_missing_targets_are_refused() {
    let c = Scenario::new("refusals").await;
    let token = c.org_token(c.org, "op-one");

    let (closed_conv, closed_msg) = c.seed_inbound(c.integration, PEER, "WA-MSG-CLOSED");
    c.store
        .conversations()
        .close_by_agent(c.org, closed_conv, c.agent, "done".to_owned())
        .expect("closes the conversation");

    let plain_conv = c.whatsapp_conversation("5511777700000", None);
    let plain_msg = c.plain_message(plain_conv, "no channel id");

    let internal_conv = c
        .store
        .conversations()
        .create(
            c.org,
            NewConversation {
                agent_id: c.agent,
                integration_id: None,
                channel: "internal".to_owned(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("creates the internal conversation")
        .id;
    let internal_msg = c.plain_message(internal_conv, "internal");

    let (site_conv, _) = c
        .store
        .site_chat()
        .create(c.org, c.agent, "rx04-site-ref".to_owned())
        .expect("creates the site conversation");
    let site_msg = c.plain_message(site_conv, "site");

    let (unconnected_conv, unconnected_msg) =
        c.seed_inbound(c.unconnected, "5511666600000", "WA-MSG-UNCONNECTED");
    let (other_conv, _other_msg) = c.seed_inbound(c.integration, "5511555500000", "WA-MSG-OTHER");

    let (base, disable) = serve(c.state()).await;

    let closed = call(
        &base,
        "PUT",
        &reaction_path(c.org, closed_conv, closed_msg),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(closed.status, StatusCode::CONFLICT, "{}", closed.text);
    assert_eq!(closed.json["code"], "conversation_closed");

    for (conv, msg) in [
        (plain_conv, plain_msg),
        (internal_conv, internal_msg),
        (site_conv, site_msg),
    ] {
        let refused = call(
            &base,
            "PUT",
            &reaction_path(c.org, conv, msg),
            Some(&token),
            Some(json!({ "emoji": "👍" })),
        )
        .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
        assert_eq!(refused.json["code"], "reaction_unavailable");
    }

    let disconnected = call(
        &base,
        "PUT",
        &reaction_path(c.org, unconnected_conv, unconnected_msg),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        disconnected.status,
        StatusCode::CONFLICT,
        "{}",
        disconnected.text
    );
    assert_eq!(disconnected.json["code"], "channel_disconnected");

    c.store
        .reactions()
        .apply(
            c.org,
            poph_store::NewReaction {
                integration_id: c.unconnected,
                chat_key: "5511666600000",
                chat_alias: None,
                target_external_id: "WA-MSG-UNCONNECTED",
                reactor_key: poph_store::REACTOR_KEY_ACCOUNT,
                reactor_kind: poph_store::ReactorKind::Account,
                reactor_alias: None,
                reactor_name: None,
                emoji: "👍",
                source_ts_ms: 1_700_000_000_000,
                source_ts_precision: poph_store::TimestampPrecision::Millisecond,
                source_event_id: "env-delete-disconnected",
                operator_actor_id: None,
                operator_name: None,
                source: poph_store::ReactionSource::Webhook,
                requested_at_ms: None,
            },
        )
        .expect("seeds the current account reaction");
    let disconnected_delete = call(
        &base,
        "DELETE",
        &reaction_path(c.org, unconnected_conv, unconnected_msg),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        disconnected_delete.status,
        StatusCode::CONFLICT,
        "{}",
        disconnected_delete.text
    );
    assert_eq!(disconnected_delete.json["code"], "channel_disconnected");
    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    let dirty: i64 = conn
        .query_row(
            "SELECT count(*) FROM message_reaction_dirty_chats
              WHERE org_id = ?1 AND integration_id = ?2 AND chat_key = ?3",
            rusqlite::params![
                c.org.to_string(),
                c.unconnected.to_string(),
                "5511666600000",
            ],
            |row| row.get(0),
        )
        .expect("counts the dirty chats");
    assert_eq!(
        dirty, 0,
        "a disconnected channel is refused before any send"
    );

    let wrong_conversation = call(
        &base,
        "PUT",
        &reaction_path(c.org, other_conv, closed_msg),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        wrong_conversation.status,
        StatusCode::NOT_FOUND,
        "{}",
        wrong_conversation.text
    );

    let missing_message = call(
        &base,
        "PUT",
        &reaction_path(c.org, other_conv, MessageId::generate()),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        missing_message.status,
        StatusCode::NOT_FOUND,
        "{}",
        missing_message.text
    );

    let missing_conversation = call(
        &base,
        "PUT",
        &reaction_path(c.org, ConversationId::generate(), closed_msg),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        missing_conversation.status,
        StatusCode::NOT_FOUND,
        "{}",
        missing_conversation.text
    );

    assert_eq!(c.fake.call_count(), 0, "refusals never reach the channel");

    let _ = disable.send(());
}

#[tokio::test]
async fn levels_wrong_org_and_unauthenticated_are_refused() {
    let c = Scenario::new("levels").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-LEVELS");
    let other_token = c.org_token(c.other_org, "op-other");
    let viewer = c.external(TENANT_A, "vera", &["viewer"]);
    let foreign = c.external(TENANT_B, "vera", &["operator"]);
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    let unauthenticated = call(&base, "PUT", &path, None, Some(json!({ "emoji": "👍" }))).await;
    assert_eq!(
        unauthenticated.status,
        StatusCode::UNAUTHORIZED,
        "{}",
        unauthenticated.text
    );

    let read_level = call(
        &base,
        "PUT",
        &path,
        Some(&viewer),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        read_level.status,
        StatusCode::FORBIDDEN,
        "{}",
        read_level.text
    );
    assert_eq!(read_level.json["code"], "forbidden");

    let read_level_delete = call(&base, "DELETE", &path, Some(&viewer), None).await;
    assert_eq!(
        read_level_delete.status,
        StatusCode::FORBIDDEN,
        "{}",
        read_level_delete.text
    );

    let wrong_org = call(
        &base,
        "PUT",
        &path,
        Some(&other_token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        wrong_org.status,
        StatusCode::FORBIDDEN,
        "{}",
        wrong_org.text
    );

    let foreign_tenant = call(
        &base,
        "PUT",
        &path,
        Some(&foreign),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        foreign_tenant.status,
        StatusCode::FORBIDDEN,
        "{}",
        foreign_tenant.text
    );

    assert_eq!(
        c.fake.call_count(),
        0,
        "refused identities never reach the channel"
    );

    let listed = call(
        &base,
        "GET",
        &messages_path(c.org, conversation),
        Some(&viewer),
        None,
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);
    let item = listed.json["items"]
        .as_array()
        .expect("message items")
        .iter()
        .find(|item| item["id"] == message.to_string())
        .expect("the seeded message");
    assert_eq!(item["can_react"], false, "a read-level caller cannot react");

    let viewer_batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &format!("message_ids={message}")),
        Some(&viewer),
        None,
    )
    .await;
    assert_eq!(viewer_batch.status, StatusCode::OK, "{}", viewer_batch.text);
    assert_eq!(
        viewer_batch.json["items"][0]["can_react"], false,
        "the batch read masks can_react for a read-level caller"
    );
    assert_eq!(viewer_batch.json["items"][0]["reactions"], json!([]));

    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let by_operator = call(
        &base,
        "PUT",
        &path,
        Some(&ana),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(by_operator.status, StatusCode::OK, "{}", by_operator.text);
    let group = account_group(&by_operator.json).expect("the operator reaction");
    assert_eq!(group["reactors"][0]["operator_actor_id"], "user:ana");
    assert_eq!(group["reactors"][0]["operator_name"], "ana");

    let _ = disable.send(());
}

#[tokio::test]
async fn device_and_outbound_messages_send_the_stored_key() {
    let c = Scenario::new("outbound").await;
    let (device_conv, device_msg) = c.seed_device(PEER, "WA-MSG-DEVICE");
    let conv = c.whatsapp_conversation("5511444400000", None);
    let outbound_msg = c.seed_outbound(conv, "5511444400000", "WA-MSG-OUTBOUND");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;

    let device_response = call(
        &base,
        "PUT",
        &reaction_path(c.org, device_conv, device_msg),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        device_response.status,
        StatusCode::OK,
        "{}",
        device_response.text
    );

    let outbound_response = call(
        &base,
        "PUT",
        &reaction_path(c.org, conv, outbound_msg),
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(
        outbound_response.status,
        StatusCode::OK,
        "{}",
        outbound_response.text
    );

    let calls = c.fake.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["key"]["id"], "WA-MSG-DEVICE");
    assert_eq!(calls[0]["key"]["fromMe"], true);
    assert_eq!(calls[1]["key"]["id"], "WA-MSG-OUTBOUND");
    assert_eq!(calls[1]["key"]["remoteJid"], "5511444400000@s.whatsapp.net");
    assert_eq!(calls[1]["key"]["fromMe"], true);

    let _ = disable.send(());
}

#[tokio::test]
async fn client_abort_during_the_send_keeps_the_dirty_mark_and_the_retry_converges() {
    let c = Scenario::new("abort").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-ABORT");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    c.fake.set_mode(MODE_SLOW);
    let aborted = {
        let base = base.clone();
        let path = path.clone();
        let token = token.clone();
        tokio::spawn(async move {
            call(
                &base,
                "PUT",
                &path,
                Some(&token),
                Some(json!({ "emoji": "👍" })),
            )
            .await
        })
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while c.fake.call_count() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the call reaches the channel"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    aborted.abort();
    let _ = aborted.await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(
        c.dirty_chats(PEER),
        1,
        "the mark written before the call survives the cancelled future"
    );
    let stored = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(
        stored.reactions_revision, 0,
        "nothing is persisted by the aborted call"
    );
    assert!(stored.reactions.is_empty());

    c.fake.set_mode(MODE_SUCCESS);
    let retried = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.text);
    assert_eq!(retried.json["revision"], 1);
    assert_eq!(
        c.dirty_chats(PEER),
        0,
        "the confirmed retry clears the mark"
    );
    assert_eq!(
        c.fake.call_count(),
        2,
        "the aborted attempt and the retry both called"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn refused_send_persists_nothing_and_unknown_outcome_marks_the_chat_dirty() {
    let c = Scenario::new("failures").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-FAILURES");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    c.fake.set_mode(MODE_REFUSE);
    let refused = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_GATEWAY, "{}", refused.text);
    assert_eq!(refused.json["code"], "channel_send_failed");
    assert!(
        !refused.text.contains("CANARY"),
        "channel text never leaks: {}",
        refused.text
    );
    assert_eq!(c.dirty_chats(PEER), 0, "a refused send is a known outcome");
    let stored = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(
        stored.reactions_revision, 0,
        "nothing is persisted on refusal"
    );
    assert!(stored.reactions.is_empty());

    c.fake.set_mode(MODE_SLOW);
    let unknown = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        unknown.status,
        StatusCode::GATEWAY_TIMEOUT,
        "{}",
        unknown.text
    );
    assert_eq!(unknown.json["code"], "channel_outcome_unknown");
    assert_eq!(
        c.dirty_chats(PEER),
        1,
        "the chat is marked for reconciliation"
    );
    let stored = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(
        stored.reactions_revision, 0,
        "nothing is persisted on unknown outcome"
    );
    assert!(stored.reactions.is_empty());

    c.fake.set_mode(MODE_SUCCESS);
    let retried = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(retried.status, StatusCode::OK, "{}", retried.text);
    assert_eq!(retried.json["revision"], 1);
    assert_eq!(c.dirty_chats(PEER), 0, "a confirmed retry clears the mark");
    assert_eq!(c.fake.call_count(), 3);

    let _ = disable.send(());
}

#[tokio::test]
async fn fast_changes_are_serialized_and_the_last_call_wins() {
    let c = Scenario::new("concurrent").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-CONCURRENT");
    let token_a = c.org_token(c.org, "op-a");
    let token_b = c.org_token(c.org, "op-b");
    let actor_a = c.token_actor(&token_a);
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    c.fake.set_delay(Duration::from_millis(400));
    c.fake.reset_max_active();
    let mut handles = Vec::new();
    let spawn_put = |token: &str, emoji: &str| {
        let base = base.clone();
        let path = path.clone();
        let token = token.to_owned();
        let emoji = emoji.to_owned();
        tokio::spawn(async move {
            call(
                &base,
                "PUT",
                &path,
                Some(&token),
                Some(json!({ "emoji": emoji })),
            )
            .await
        })
    };
    handles.push(spawn_put(&token_a, "👍"));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while c.fake.call_count() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the first call reaches the channel"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    handles.push(spawn_put(&token_b, "❤️"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    handles.push(spawn_put(&token_a, "😂"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut statuses = Vec::new();
    for handle in handles {
        let response = handle.await.expect("the request task");
        assert_eq!(response.status, StatusCode::OK, "{}", response.text);
        statuses.push(response.json["revision"].as_u64().expect("revision"));
    }
    assert_eq!(statuses, vec![1, 2, 3], "responses come back in call order");
    assert_eq!(
        c.fake.max_active(),
        1,
        "one channel call at a time per message"
    );

    let calls = c.fake.calls();
    let order: Vec<&str> = calls
        .iter()
        .map(|call| call["reaction"].as_str().expect("reaction"))
        .collect();
    assert_eq!(
        order,
        vec!["👍", "❤️", "😂"],
        "the channel sees the request order"
    );

    let stored = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(stored.reactions_revision, 3);
    assert_eq!(stored.reactions.len(), 1);
    assert_eq!(
        stored.reactions[0].emoji, "😂",
        "the last channel call wins"
    );
    assert_eq!(
        stored.reactions[0].reactors[0].operator_actor_id.as_deref(),
        Some(actor_a.as_str()),
        "the last operator is the attribution"
    );

    let _ = disable.send(());
}

fn listed_item(response: &Response, message: MessageId) -> &Value {
    response.json["items"]
        .as_array()
        .expect("message items")
        .iter()
        .find(|item| item["id"] == message.to_string())
        .unwrap_or_else(|| panic!("the message is in the page: {}", response.text))
}

#[tokio::test]
async fn message_list_carries_reaction_fields_from_one_batch_read() {
    let c = Scenario::new("list").await;
    let (conversation, first) = c.seed_inbound(c.integration, PEER, "WA-MSG-LIST-1");
    let second = c.seed_inbound(c.integration, PEER, "WA-MSG-LIST-2").1;
    let third = c.plain_message(conversation, "without a channel id");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;

    let set = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, first),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);

    let before = c.store.reads_done();
    let listed = call(
        &base,
        "GET",
        &messages_path(c.org, conversation),
        Some(&token),
        None,
    )
    .await;
    let first_delta = c.store.reads_done() - before;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text);

    let first_item = listed_item(&listed, first);
    assert_eq!(first_item["reactions_revision"], 1);
    assert_eq!(first_item["can_react"], true);
    assert_eq!(
        account_group(first_item).expect("the listed reaction")["emoji"],
        "👍"
    );
    let second_item = listed_item(&listed, second);
    assert_eq!(second_item["reactions_revision"], 0);
    assert_eq!(second_item["reactions"], json!([]));
    assert_eq!(second_item["can_react"], true);
    let third_item = listed_item(&listed, third);
    assert_eq!(third_item["reactions_revision"], 0);
    assert_eq!(third_item["reactions"], json!([]));
    assert_eq!(
        third_item["can_react"], false,
        "no channel id means no reaction target"
    );

    for n in 0..5 {
        c.plain_message(conversation, &format!("extra {n}"));
    }
    let before = c.store.reads_done();
    let listed_more = call(
        &base,
        "GET",
        &messages_path(c.org, conversation),
        Some(&token),
        None,
    )
    .await;
    let second_delta = c.store.reads_done() - before;
    assert_eq!(listed_more.status, StatusCode::OK, "{}", listed_more.text);
    assert_eq!(
        listed_more.json["items"].as_array().expect("items").len(),
        8
    );
    assert_eq!(
        first_delta, second_delta,
        "the reaction read is one batch query, not one per message"
    );
    assert!(
        first_delta <= 6,
        "a constant handful of reads, got {first_delta}"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn batch_read_returns_only_ids_of_the_conversation() {
    let c = Scenario::new("batch").await;
    let (conversation, first) = c.seed_inbound(c.integration, PEER, "WA-MSG-BATCH-1");
    let second = c.seed_inbound(c.integration, PEER, "WA-MSG-BATCH-2").1;
    let (other_conversation, other) =
        c.seed_inbound(c.integration, "5511333300000", "WA-MSG-BATCH-OTHER");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;

    let set = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, first),
        Some(&token),
        Some(json!({ "emoji": "😂" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);

    let query = format!("message_ids={first},{other},{second},{first}");
    let batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &query),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(batch.status, StatusCode::OK, "{}", batch.text);
    let items = batch.json["items"].as_array().expect("batch items");
    let ids: Vec<&str> = items
        .iter()
        .map(|item| item["message_id"].as_str().expect("message id"))
        .collect();
    assert_eq!(
        ids,
        vec![first.to_string().as_str(), second.to_string().as_str()],
        "ids of other conversations are omitted and duplicates collapse"
    );
    assert_eq!(items[0]["reactions_revision"], 1);
    assert_eq!(items[0]["can_react"], true);
    assert_eq!(
        account_group(&items[0]).expect("the batched reaction")["emoji"],
        "😂"
    );
    assert_eq!(items[1]["reactions_revision"], 0);
    assert_eq!(items[1]["reactions"], json!([]));
    assert_eq!(items[1]["can_react"], true);

    let missing = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, ""),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST, "{}", missing.text);

    let malformed = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, "message_ids=not-an-id"),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        malformed.status,
        StatusCode::BAD_REQUEST,
        "{}",
        malformed.text
    );

    let many: Vec<String> = (0..101)
        .map(|_| MessageId::generate().to_string())
        .collect();
    let too_many = call(
        &base,
        "GET",
        &batch_path(
            c.org,
            conversation,
            &format!("message_ids={}", many.join(",")),
        ),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(
        too_many.status,
        StatusCode::BAD_REQUEST,
        "{}",
        too_many.text
    );

    let other_batch = call(
        &base,
        "GET",
        &batch_path(c.org, other_conversation, &format!("message_ids={first}")),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(other_batch.status, StatusCode::OK, "{}", other_batch.text);
    assert_eq!(
        other_batch.json["items"],
        json!([]),
        "a message of another conversation is never returned"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn foreign_department_and_assignee_rules_apply_to_reads() {
    let c = Scenario::new("visibility").await;
    let conversation = c.whatsapp_conversation(PEER, Some(c.dept_a));
    let message = c.seed_outbound(conversation, PEER, "WA-MSG-VISIBILITY");
    c.member(c.dept_a, "user:ana");
    c.member(c.dept_b, "user:zoe");
    let token = c.org_token(c.org, "op-one");
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let zoe = c.external(TENANT_A, "zoe", &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let foreign_batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &format!("message_ids={message}")),
        Some(&zoe),
        None,
    )
    .await;
    assert_eq!(
        foreign_batch.status,
        StatusCode::NOT_FOUND,
        "{}",
        foreign_batch.text
    );

    let foreign_list = call(
        &base,
        "GET",
        &messages_path(c.org, conversation),
        Some(&zoe),
        None,
    )
    .await;
    assert_eq!(
        foreign_list.status,
        StatusCode::NOT_FOUND,
        "{}",
        foreign_list.text
    );

    let foreign_put = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, message),
        Some(&zoe),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(
        foreign_put.status,
        StatusCode::NOT_FOUND,
        "{}",
        foreign_put.text
    );
    assert_eq!(c.fake.call_count(), 0);

    let own_batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &format!("message_ids={message}")),
        Some(&ana),
        None,
    )
    .await;
    assert_eq!(own_batch.status, StatusCode::OK, "{}", own_batch.text);
    assert_eq!(own_batch.json["items"][0]["can_react"], true);

    c.store
        .conversations()
        .assign_audited(
            c.org,
            conversation,
            Some("user:zoe".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation to the foreign operator");

    let assigned_batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &format!("message_ids={message}")),
        Some(&zoe),
        None,
    )
    .await;
    assert_eq!(
        assigned_batch.status,
        StatusCode::OK,
        "{}",
        assigned_batch.text
    );

    let set = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, message),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);

    c.store
        .conversations()
        .close_by_agent(c.org, conversation, c.agent, "done".to_owned())
        .expect("closes the conversation");
    let closed_batch = call(
        &base,
        "GET",
        &batch_path(c.org, conversation, &format!("message_ids={message}")),
        Some(&token),
        None,
    )
    .await;
    assert_eq!(closed_batch.status, StatusCode::OK, "{}", closed_batch.text);
    assert_eq!(
        closed_batch.json["items"][0]["can_react"], false,
        "a closed conversation cannot be reacted to"
    );
    assert_eq!(
        account_group(&closed_batch.json["items"][0]).expect("the kept reaction")["emoji"],
        "👍"
    );

    let _ = disable.send(());
}

struct SseClient {
    stream: Pin<Box<dyn Stream<Item = reqwest::Result<Bytes>> + Send>>,
    buffer: Vec<u8>,
}

impl SseClient {
    fn new(response: reqwest::Response) -> Self {
        Self {
            stream: Box::pin(response.bytes_stream()),
            buffer: Vec::new(),
        }
    }

    async fn next_event(&mut self) -> Value {
        loop {
            if let Some(end) = self.buffer.windows(2).position(|pair| pair == b"\n\n") {
                let frame =
                    String::from_utf8(self.buffer.drain(..end + 2).collect()).expect("event utf8");
                let Some(data) = frame.lines().find_map(|line| line.strip_prefix("data: ")) else {
                    continue;
                };
                return serde_json::from_str(data).expect("event JSON");
            }
            let chunk = self
                .stream
                .next()
                .await
                .expect("stream still open")
                .expect("stream data");
            self.buffer.extend_from_slice(&chunk);
        }
    }

    async fn event_within(&mut self, limit: Duration) -> Option<Value> {
        tokio::time::timeout(limit, self.next_event()).await.ok()
    }
}

async fn connect_sse(base: &str, token: &str, org: OrgId, after: u64) -> SseClient {
    let response = Client::new()
        .get(format!("{base}/admin/v1/orgs/{org}/events?after={after}"))
        .bearer_auth(token)
        .send()
        .await
        .expect("opens the stream");
    assert_eq!(response.status(), StatusCode::OK, "the stream opens");
    SseClient::new(response)
}

#[tokio::test]
async fn reaction_events_reach_only_the_visible_readers() {
    let c = Scenario::new("sse").await;
    let conversation = c.whatsapp_conversation(PEER, Some(c.dept_a));
    let message = c.seed_outbound(conversation, PEER, "WA-MSG-SSE");
    c.member(c.dept_a, "user:ana");
    c.member(c.dept_b, "user:zoe");
    let token = c.org_token(c.org, "op-one");
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let zoe = c.external(TENANT_A, "zoe", &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let mut after = 0u64;
    for event in c
        .store
        .org_events()
        .list_visible_since(c.org, None, Some(0), 200)
        .expect("reads the stored events")
    {
        after = after.max(event.seq);
    }

    let mut ana_feed = connect_sse(&base, &ana, c.org, after).await;
    let mut zoe_feed = connect_sse(&base, &zoe, c.org, after).await;

    let set = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, message),
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.text);

    let event = ana_feed
        .event_within(Duration::from_secs(5))
        .await
        .expect("the department operator receives the reaction event");
    assert_eq!(event["kind"], "message.reactions");
    assert_eq!(event["conversation_id"], conversation.to_string());
    let payload = event["payload"].as_object().expect("the event payload");
    let keys: Vec<&str> = payload.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["conversation_id", "message_id", "revision"]);
    assert_eq!(payload["conversation_id"], conversation.to_string());
    assert_eq!(payload["message_id"], message.to_string());
    assert_eq!(payload["revision"], 1);
    let serialized = serde_json::to_string(&event).expect("serializes the event");
    assert!(
        !serialized.contains("👍"),
        "no emoji in the event: {serialized}"
    );
    assert!(
        !serialized.contains(PEER),
        "no peer identifier in the event: {serialized}"
    );
    assert!(
        !serialized.contains('@'),
        "no address in the event: {serialized}"
    );

    assert!(
        zoe_feed
            .event_within(Duration::from_millis(1200))
            .await
            .is_none(),
        "the foreign department operator receives no reaction event"
    );

    c.store
        .conversations()
        .assign_audited(
            c.org,
            conversation,
            Some("user:zoe".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation to the foreign operator");

    let changed = call(
        &base,
        "PUT",
        &reaction_path(c.org, conversation, message),
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.text);

    let mut assigned_event = None;
    for _ in 0..6 {
        let event = zoe_feed
            .event_within(Duration::from_secs(5))
            .await
            .expect("the assignee receives the reaction events");
        if event["kind"] == "message.reactions" && event["payload"]["revision"] == 2 {
            assigned_event = Some(event);
            break;
        }
    }
    let assigned_event = assigned_event.expect("the revision 2 reaction event");
    assert_eq!(assigned_event["payload"]["message_id"], message.to_string());

    let _ = disable.send(());
}

async fn deliver_connection_state(
    base: &str,
    org: OrgId,
    instance: &str,
    state: &str,
) -> (StatusCode, Value, String) {
    let response = Client::new()
        .post(format!("{base}/webhook/evolution/{org}/{instance}"))
        .header(SECRET_HEADER, WEBHOOK_SECRET)
        .json(&json!({
            "event": "connection.update",
            "instance": instance,
            "apikey": EVOLUTION_KEY,
            "data": { "state": state }
        }))
        .send()
        .await
        .expect("connection webhook request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json, text)
}

#[tokio::test]
async fn disconnected_channel_refuses_reaction_until_reconnected() {
    let c = Scenario::new("disconnected-send").await;
    let (conversation, message) = c.seed_inbound(c.integration, PEER, "WA-MSG-DISCONNECTED-SEND");
    let token = c.org_token(c.org, "op-one");
    let (base, disable) = serve(c.state()).await;
    let path = reaction_path(c.org, conversation, message);

    let connected = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(connected.status, StatusCode::OK, "{}", connected.text);
    assert_eq!(connected.json["revision"], 1);
    assert_eq!(c.fake.call_count(), 1);

    let (status, body, text) = deliver_connection_state(&base, c.org, "loja", "disconnected").await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["effect"], "state", "{text}");
    let stored = c
        .store
        .get_org_integration(c.org, c.integration)
        .expect("reads the integration");
    assert_eq!(stored.connection_state, "disconnected");

    let refused = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(refused.json["code"], "channel_disconnected");
    assert_eq!(c.fake.call_count(), 1, "the sink receives no reaction");
    assert_eq!(
        c.dirty_chats(PEER),
        0,
        "the refused send marks no dirty chat"
    );

    let refused_delete = call(&base, "DELETE", &path, Some(&token), None).await;
    assert_eq!(
        refused_delete.status,
        StatusCode::CONFLICT,
        "{}",
        refused_delete.text
    );
    assert_eq!(refused_delete.json["code"], "channel_disconnected");
    assert_eq!(c.fake.call_count(), 1, "the sink receives no removal");
    assert_eq!(c.dirty_chats(PEER), 0, "the refusal marks no dirty chat");

    let kept = c
        .store
        .reactions()
        .reactions_for(c.org, conversation, &[message])
        .expect("reads the stored reactions")
        .remove(&message)
        .expect("a view for the message");
    assert_eq!(kept.reactions_revision, 1);
    assert_eq!(kept.reactions[0].emoji, "👍");

    let (status, body, text) = deliver_connection_state(&base, c.org, "loja", "open").await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["effect"], "state", "{text}");
    let stored = c
        .store
        .get_org_integration(c.org, c.integration)
        .expect("reads the integration");
    assert_eq!(stored.connection_state, "connected");

    let reconnected = call(
        &base,
        "PUT",
        &path,
        Some(&token),
        Some(json!({ "emoji": "❤️" })),
    )
    .await;
    assert_eq!(reconnected.status, StatusCode::OK, "{}", reconnected.text);
    assert_eq!(reconnected.json["revision"], 2);
    let calls = c.fake.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1]["reaction"], "❤️");

    let _ = disable.send(());
}

#[tokio::test]
async fn personal_conversation_reactions_are_hidden_from_other_people() {
    let c = Scenario::new("personal-visibility").await;
    let conversation = c.whatsapp_conversation("5511999990199", Some(c.dept_a));
    c.set_personal(conversation, "user:ana");
    c.store
        .department_memberships()
        .replace(
            c.org,
            c.dept_a,
            &["user:ana".to_owned(), "user:bruno".to_owned()],
        )
        .expect("replaces the department members");
    let message = c.seed_outbound(conversation, "5511999990199", "WA-MSG-PERSONAL");
    let ana = c.external(TENANT_A, "ana", &["operator"]);
    let bruno = c.external(TENANT_A, "bruno", &["operator"]);
    let gerente = c.external(TENANT_A, "gerente", &["manager"]);
    let token = c.org_token(c.org, "org");
    let (base, disable) = serve(c.state()).await;
    let batch = batch_path(c.org, conversation, &format!("message_ids={message}"));
    let reaction = reaction_path(c.org, conversation, message);
    let messages = messages_path(c.org, conversation);

    for (label, other) in [("bruno", &bruno), ("gerente", &gerente), ("token", &token)] {
        let response = call(&base, "GET", &batch, Some(other), None).await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "{label} batch {}",
            response.text
        );
        let response = call(&base, "GET", &messages, Some(other), None).await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "{label} messages {}",
            response.text
        );
        let response = call(
            &base,
            "PUT",
            &reaction,
            Some(other),
            Some(json!({ "emoji": "👍" })),
        )
        .await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "{label} put {}",
            response.text
        );
        let response = call(&base, "DELETE", &reaction, Some(other), None).await;
        assert_eq!(
            response.status,
            StatusCode::NOT_FOUND,
            "{label} delete {}",
            response.text
        );
    }
    assert_eq!(
        c.fake.call_count(),
        0,
        "a hidden conversation sends nothing"
    );

    let own_batch = call(&base, "GET", &batch, Some(&ana), None).await;
    assert_eq!(own_batch.status, StatusCode::OK, "{}", own_batch.text);
    assert_eq!(own_batch.json["items"][0]["can_react"], true);
    let put = call(
        &base,
        "PUT",
        &reaction,
        Some(&ana),
        Some(json!({ "emoji": "👍" })),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text);
    assert_eq!(c.fake.call_count(), 1);
    let removed = call(&base, "DELETE", &reaction, Some(&ana), None).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text);
    assert_eq!(c.fake.call_count(), 2);

    let _ = disable.send(());
}
