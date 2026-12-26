use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    Agent, Conversation, Direction, HumanMessageOutcome, IntegrationOwner, Message, NewAgent,
    NewChannelInboxItem, NewConversation, NewDepartment, NewHumanMessage, NewMessage, NewOrg, Org,
    Origin, Page, Role, Store,
};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, IntegrationId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";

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

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("poph-inbox-{label}-{}-{n}", std::process::id()));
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
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || clock.fetch_add(10, Ordering::SeqCst)));
        Self {
            dir,
            store: Arc::new(store),
            config,
            signer,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn org(&self, slug: &str, tenant: &str) -> Org {
        self.store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                Some(tenant.to_owned()),
            )
            .expect("creates the org")
    }

    fn token(&self, org: OrgId, label: &str) -> (String, String) {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        (
            format!("poph_{}_{secret}", created.id),
            created.id.to_string(),
        )
    }

    fn agent(&self, org: &Org, slug: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn conversation(&self, org: &Org, agent: AgentId, peer: &str) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    fn count(&self, sql: &str, parameter: &str) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.query_row(sql, [parameter], |row| row.get(0))
            .expect("counts")
    }

    fn message(&self, org: &Org, conversation: &Conversation, text: &str) -> Message {
        self.store
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation.id,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: Some("Customer".to_owned()),
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the message")
    }

    fn set_null_marker(&self, conversation: &Conversation, actor: &str, updated_at: i64) {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.execute(
            "INSERT INTO conversation_reads
                (conversation_id, actor_id, last_read_message_id, updated_at)
             VALUES (?1, ?2, NULL, ?3)
             ON CONFLICT (conversation_id, actor_id) DO UPDATE
                SET last_read_message_id = NULL, updated_at = excluded.updated_at",
            rusqlite::params![conversation.id.to_string(), actor, updated_at],
        )
        .expect("writes the legacy marker");
    }

    fn text(&self, sql: &str, parameter: &str) -> Option<String> {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.query_row(sql, [parameter], |row| row.get(0)).ok()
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

async fn request(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(payload) = body {
        call = call.json(&payload);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

async fn request_versioned(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    version: u64,
    body: Option<Value>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token)
        .header("If-Match", version.to_string());
    if let Some(payload) = body {
        call = call.json(&payload);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn action_path(org: OrgId, conversation: impl std::fmt::Display, action: &str) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}/{action}")
}

fn human_body(text: &str, client_message_id: &str) -> Value {
    json!({ "text": text, "client_message_id": client_message_id })
}

#[tokio::test]
async fn human_message_pauses_the_agent_and_repeats_without_duplicates() {
    let c = Scenario::new("happy");
    let org = c.org("a", TENANT_A);
    let (token, actor) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let response = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &token,
        Some(human_body("hello from Ana", "client-1")),
    )
    .await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::CREATED,
        "{}",
        response.text
    );
    let message_id = response.json["message"]["id"]
        .as_str()
        .expect("message id")
        .to_owned();
    assert_eq!(response.json["message"]["origin"], "human");
    assert_eq!(response.json["message"]["direction"], "out");
    assert_eq!(response.json["message"]["author_id"], actor);
    assert_eq!(response.json["message"]["author_name"], "ana");
    assert_eq!(
        response.json["message"]["turn_id"],
        response.json["outbox"]["turn_id"]
    );
    assert_eq!(response.json["outbox"]["state"], "pending");
    assert_eq!(response.json["conversation"]["status"], "transferred");
    assert_eq!(response.json["conversation"]["assignee_id"], actor);
    assert_eq!(response.json["transferred"], true);
    assert_eq!(response.json["repeated"], false);

    let stored = c
        .store
        .conversations()
        .get(org.id, target.id)
        .expect("reads the conversation");
    assert_eq!(stored.status, poph_store::ConversationStatus::Transferred);
    assert_eq!(stored.version, target.version + 1);

    let payload = c
        .text(
            "SELECT payload_json FROM outbox WHERE conversation_id = ?1",
            &target.id.to_string(),
        )
        .expect("outbox payload");
    let payload: Value = serde_json::from_str(&payload).expect("payload JSON");
    assert_eq!(payload["text"], "**[ana]**:\nhello from Ana");

    let audit = c
        .store
        .audit()
        .list(org.id, Page::with_limit(10))
        .expect("reads the audit");
    let registration = audit
        .iter()
        .find(|entry| entry.action == "human_takeover")
        .expect("the message is audited");
    assert_eq!(registration.actor_kind, "human");
    assert_eq!(registration.actor_id.as_deref(), Some(actor.as_str()));
    assert_eq!(registration.entity, "conversation");

    let events = c
        .store
        .org_events()
        .list_since(org.id, None, 10)
        .expect("reads the events");
    assert!(
        events
            .iter()
            .any(|event| event.kind == poph_store::EVENT_MESSAGE_CREATED),
        "the message publishes a feed event"
    );
    assert!(
        events
            .iter()
            .any(|event| event.kind == poph_store::EVENT_CONVERSATION_UPDATED),
        "the conversation change publishes a feed event"
    );

    let repeated = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &token,
        Some(human_body("hello from Ana", "client-1")),
    )
    .await;
    assert_eq!(
        repeated.status,
        reqwest::StatusCode::OK,
        "{}",
        repeated.text
    );
    assert_eq!(repeated.json["repeated"], true);
    assert_eq!(repeated.json["message"]["id"], message_id);
    assert_eq!(
        repeated.json["outbox"]["turn_id"],
        response.json["outbox"]["turn_id"]
    );

    let conversation_id = target.id.to_string();
    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation_id
        ),
        1
    );
    assert_eq!(
        c.count(
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation_id
        ),
        1
    );
    assert_eq!(
        c.count(
            "SELECT count(*) FROM audit_log WHERE action = 'human_takeover' AND entity_id = ?1",
            &conversation_id
        ),
        1
    );

    let conflict = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &token,
        Some(human_body("other text", "client-1")),
    )
    .await;
    assert_eq!(
        conflict.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        conflict.text
    );
    assert_eq!(conflict.json["code"], "idempotency_conflict");

    let _ = disable.send(());
}

fn integration_on(c: &Scenario, org: &Org, owner: IntegrationOwner) -> (IntegrationId, AgentId) {
    let created = c
        .store
        .create_org_integration(
            org.id,
            owner,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the integration");
    let id: IntegrationId = created.id.parse().expect("integration id");
    (id, created.agent_id)
}

fn conversation_on(
    c: &Scenario,
    org: &Org,
    agent_id: AgentId,
    integration_id: Option<IntegrationId>,
    peer: &str,
) -> Conversation {
    c.store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id,
                integration_id,
                channel: "whatsapp".to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

#[tokio::test]
async fn personal_line_send_carries_no_sender_name_header() {
    let c = Scenario::new("personal-header");
    let org = c.org("a", TENANT_A);
    let (personal_line, anchor) =
        integration_on(&c, &org, IntegrationOwner::Member("user:alice".to_owned()));
    let (company_line, _) = integration_on(&c, &org, IntegrationOwner::None);
    let personal = conversation_on(&c, &org, anchor, Some(personal_line), "5512");
    let company = conversation_on(&c, &org, anchor, Some(company_line), "5513");
    let manager = c.signer.token("alice", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, personal.id, "messages"),
        &manager,
        Some(json!({
            "text": "hello from Alice",
            "client_message_id": "client-personal-1",
            "author_name": "alice",
        })),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["message"]["author_name"], "alice");
    let payload = c
        .text(
            "SELECT payload_json FROM outbox WHERE conversation_id = ?1",
            &personal.id.to_string(),
        )
        .expect("outbox payload");
    let payload: Value = serde_json::from_str(&payload).expect("payload JSON");
    assert_eq!(payload["text"], "hello from Alice");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1",
            &personal.id.to_string(),
        )
        .as_deref(),
        Some("alice")
    );

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, company.id, "messages"),
        &manager,
        Some(json!({
            "text": "hello from the company desk",
            "client_message_id": "client-company-1",
            "author_name": "alice",
        })),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let payload = c
        .text(
            "SELECT payload_json FROM outbox WHERE conversation_id = ?1",
            &company.id.to_string(),
        )
        .expect("outbox payload");
    let payload: Value = serde_json::from_str(&payload).expect("payload JSON");
    assert_eq!(payload["text"], "**[alice]**:\nhello from the company desk");

    let _ = disable.send(());
}

#[tokio::test]
async fn takeover_handback_and_read_are_audited() {
    let c = Scenario::new("handoff");
    let org = c.org("a", TENANT_A);
    let (token, actor) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let taken = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "takeover"),
        &token,
        None,
    )
    .await;
    assert_eq!(taken.status, reqwest::StatusCode::OK, "{}", taken.text);
    assert_eq!(taken.json["status"], "transferred");
    assert_eq!(taken.json["assignee_id"], actor);
    assert_eq!(taken.json["version"], target.version + 1);
    assert!(taken.json["assigned_at"].is_i64());

    let handed = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "handback"),
        &token,
        None,
    )
    .await;
    assert_eq!(handed.status, reqwest::StatusCode::OK, "{}", handed.text);
    assert_eq!(handed.json["status"], "open");
    assert_eq!(handed.json["assignee_id"], Value::Null);
    assert_eq!(handed.json["assigned_at"], Value::Null);
    assert_eq!(handed.json["version"], target.version + 2);

    let audit = c
        .store
        .audit()
        .list(org.id, Page::with_limit(10))
        .expect("reads the audit");
    for action in ["takeover", "handback"] {
        let entry = audit
            .iter()
            .find(|entry| entry.action == action)
            .unwrap_or_else(|| panic!("the {action} is audited"));
        assert_eq!(entry.actor_kind, "human");
        assert_eq!(entry.actor_id.as_deref(), Some(actor.as_str()));
    }

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &token,
        Some(json!({ "last_read_message_id": poph_types::MessageId::generate().to_string() })),
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::NOT_FOUND, "{}", read.text);

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &token,
        None,
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    assert_eq!(read.json["actor_id"], actor);
    assert_eq!(read.json["last_read_message_id"], Value::Null);
    assert_eq!(
        c.count(
            "SELECT count(*) FROM conversation_reads WHERE conversation_id = ?1",
            &target.id.to_string()
        ),
        1
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn another_org_is_not_found_and_a_closed_conversation_is_refused() {
    let c = Scenario::new("refusals");
    let org = c.org("a", TENANT_A);
    let other = c.org("b", "tenant-b");
    let (token, token_actor) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let agent_b = c.agent(&other, "leo");
    let target = c.conversation(&org, agent.id, "5511");
    let foreign = c.conversation(&other, agent_b.id, "5522");
    let closed = c.conversation(&org, agent.id, "5533");
    c.store
        .conversations()
        .close_by_agent(org.id, closed.id, agent.id, "done".to_owned())
        .expect("closes the conversation");
    let (base, disable) = serve(c.state()).await;

    for (label, path, body) in [
        (
            "foreign message",
            action_path(org.id, foreign.id, "messages"),
            Some(human_body("hi", "client-1")),
        ),
        (
            "foreign takeover",
            action_path(org.id, foreign.id, "takeover"),
            None,
        ),
        (
            "foreign handback",
            action_path(org.id, foreign.id, "handback"),
            None,
        ),
        (
            "foreign read",
            action_path(org.id, foreign.id, "read"),
            None,
        ),
    ] {
        let response = request(&base, Method::POST, &path, &token, body).await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::NOT_FOUND,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "not_found", "{label}");
    }

    for (label, path, body) in [
        (
            "closed takeover",
            action_path(org.id, closed.id, "takeover"),
            None,
        ),
        (
            "closed handback",
            action_path(org.id, closed.id, "handback"),
            None,
        ),
    ] {
        let response = request(&base, Method::POST, &path, &token, body).await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::CONFLICT,
            "{label}: {}",
            response.text
        );
        assert_eq!(response.json["code"], "conversation_closed", "{label}");
    }

    let reopened = request(
        &base,
        Method::POST,
        &action_path(org.id, closed.id, "messages"),
        &token,
        Some(human_body("hi", "client-2")),
    )
    .await;
    assert_eq!(
        reopened.status,
        reqwest::StatusCode::CREATED,
        "{}",
        reopened.text
    );
    assert_eq!(reopened.json["reopened"], true);
    assert_eq!(reopened.json["conversation"]["status"], "transferred");
    assert_eq!(
        reopened.json["conversation"]["assignee_id"], token_actor,
        "an org token reopens and takes the conversation as its own actor id"
    );

    let empty_body = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &token,
        Some(json!({ "text": "   ", "client_message_id": "client-3" })),
    )
    .await;
    assert_eq!(
        empty_body.status,
        reqwest::StatusCode::BAD_REQUEST,
        "{}",
        empty_body.text
    );
    assert_eq!(empty_body.json["code"], "validation_error");

    let _ = disable.send(());
}

#[tokio::test]
async fn closed_conversation_reopens_to_sender_and_moves_the_counts() {
    let c = Scenario::new("reopen-counts");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let closed = c.conversation(&org, agent.id, "5511");
    c.store
        .conversations()
        .close_by_agent(org.id, closed.id, agent.id, "done".to_owned())
        .expect("closes the conversation");
    let alice = c.signer.token("alice", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let before = request(&base, Method::GET, &inbox_path(org.id), &alice, None).await;
    assert_eq!(before.status, reqwest::StatusCode::OK, "{}", before.text);
    assert_eq!(before.json["counts"]["mine"], 0);
    assert_eq!(before.json["counts"]["closed"], 1);

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, closed.id, "messages"),
        &alice,
        Some(human_body("I am back", "client-reopen")),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["reopened"], true);
    assert_eq!(sent.json["conversation"]["status"], "transferred");
    assert_eq!(sent.json["conversation"]["assignee_id"], "user:alice");

    let after = request(&base, Method::GET, &inbox_path(org.id), &alice, None).await;
    assert_eq!(after.json["counts"]["mine"], 1);
    assert_eq!(after.json["counts"]["closed"], 0);

    let repeated = request(
        &base,
        Method::POST,
        &action_path(org.id, closed.id, "messages"),
        &alice,
        Some(human_body("I am back", "client-reopen")),
    )
    .await;
    assert_eq!(
        repeated.status,
        reqwest::StatusCode::OK,
        "{}",
        repeated.text
    );
    assert_eq!(repeated.json["reopened"], false);
    assert_eq!(repeated.json["repeated"], true);

    let _ = disable.send(());
}

#[tokio::test]
async fn invisible_operator_cannot_reopen_a_closed_conversation() {
    let c = Scenario::new("reopen-invisible");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c
        .store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the support department");
    let sales = c
        .store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Sales".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the sales department");
    let operator_actor = "user:bob".to_owned();
    c.store
        .department_memberships()
        .replace(org.id, support.id, std::slice::from_ref(&operator_actor))
        .expect("adds the operator to support");
    let hidden: Conversation = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511".to_owned()),
                target_department: Some(sales.id),
            },
        )
        .expect("creates the hidden conversation");
    c.store
        .conversations()
        .close_by_agent(org.id, hidden.id, agent.id, "done".to_owned())
        .expect("closes the conversation");
    let operator = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, hidden.id, "messages"),
        &operator,
        Some(human_body("I am back", "client-hidden")),
    )
    .await;
    assert_eq!(
        sent.status,
        reqwest::StatusCode::NOT_FOUND,
        "an operator outside the department cannot see the conversation: {}",
        sent.text
    );
    assert_eq!(sent.json["code"], "not_found");
    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &hidden.id.to_string()
        ),
        0,
        "nothing was written"
    );
    let later = c
        .store
        .conversations()
        .get(org.id, hidden.id)
        .expect("reads the conversation");
    assert_eq!(later.status, poph_store::ConversationStatus::Closed);

    let _ = disable.send(());
}

#[tokio::test]
async fn viewer_marks_a_conversation_as_read_but_does_not_take_it_over() {
    let c = Scenario::new("viewer");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let viewer = c.signer.token("usr_viewer", TENANT_A, &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    assert_eq!(read.json["actor_id"], "user:usr_viewer");
    assert_eq!(
        c.text(
            "SELECT actor_id FROM conversation_reads WHERE conversation_id = ?1",
            &target.id.to_string()
        )
        .as_deref(),
        Some("user:usr_viewer")
    );

    let takeover = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "takeover"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(
        takeover.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        takeover.text
    );

    let message = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &viewer,
        Some(human_body("hi", "client-4")),
    )
    .await;
    assert_eq!(
        message.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        message.text
    );

    let _ = disable.send(());
}

fn inbox_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/conversations?sort=recent")
}

fn conversation_path(org: OrgId, conversation: impl std::fmt::Display) -> String {
    format!("/admin/v1/orgs/{org}/conversations/{conversation}")
}

fn inbox_item(json: &Value, conversation: impl std::fmt::Display) -> &Value {
    let id = conversation.to_string();
    json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"].as_str() == Some(id.as_str()))
        .expect("conversation in the list")
}

#[tokio::test]
async fn read_marker_moves_forward_per_actor_and_emits_only_on_change() {
    let c = Scenario::new("marker");
    let org = c.org("a", TENANT_A);
    let (operator, operator_actor) = c.token(org.id, "ana");
    let (bruno, bruno_actor) = c.token(org.id, "bruno");
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let first = c.message(&org, &target, "first");
    let second = c.message(&org, &target, "second");
    let third = c.message(&org, &target, "third");
    let (base, disable) = serve(c.state()).await;

    let operator_list = request(&base, Method::GET, &inbox_path(org.id), &operator, None).await;
    let item = inbox_item(&operator_list.json, target.id);
    assert_eq!(item["unread"], 3);
    assert_eq!(item["last_read_message_id"], Value::Null);
    assert_eq!(operator_list.json["counts"]["unread"], 1);

    let detail = request(
        &base,
        Method::GET,
        &conversation_path(org.id, target.id),
        &operator,
        None,
    )
    .await;
    assert_eq!(detail.json["unread"], 3);
    assert_eq!(detail.json["last_read_message_id"], Value::Null);

    let reads_sql = "SELECT count(*) FROM org_events WHERE org_id = ?1 AND kind = 'read.updated'";
    assert_eq!(c.count(reads_sql, &org.id.to_string()), 0);

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &operator,
        Some(json!({"last_read_message_id": first.id.to_string()})),
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    assert_eq!(read.json["last_read_message_id"], first.id.to_string());
    assert_eq!(read.json["actor_id"], operator_actor);
    assert_eq!(c.count(reads_sql, &org.id.to_string()), 1);

    let repeated = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &operator,
        Some(json!({"last_read_message_id": first.id.to_string()})),
    )
    .await;
    assert_eq!(
        repeated.status,
        reqwest::StatusCode::OK,
        "{}",
        repeated.text
    );
    assert_eq!(repeated.json["last_read_message_id"], first.id.to_string());
    assert_eq!(
        c.count(reads_sql, &org.id.to_string()),
        1,
        "an unchanged marker writes no event"
    );

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &operator,
        Some(json!({"last_read_message_id": second.id.to_string()})),
    )
    .await;
    assert_eq!(read.json["last_read_message_id"], second.id.to_string());
    assert_eq!(c.count(reads_sql, &org.id.to_string()), 2);

    let backwards = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &operator,
        Some(json!({"last_read_message_id": first.id.to_string()})),
    )
    .await;
    assert_eq!(
        backwards.status,
        reqwest::StatusCode::OK,
        "{}",
        backwards.text
    );
    assert_eq!(
        backwards.json["last_read_message_id"],
        second.id.to_string(),
        "the marker never moves backwards"
    );
    assert_eq!(
        c.count(reads_sql, &org.id.to_string()),
        2,
        "a backwards request writes no event"
    );

    let operator_list = request(&base, Method::GET, &inbox_path(org.id), &operator, None).await;
    assert_eq!(inbox_item(&operator_list.json, target.id)["unread"], 1);
    assert_eq!(operator_list.json["counts"]["unread"], 1);

    let bruno_list = request(&base, Method::GET, &inbox_path(org.id), &bruno, None).await;
    let bruno_item = inbox_item(&bruno_list.json, target.id);
    assert_eq!(bruno_item["unread"], 3, "the marker is per actor");
    assert_eq!(bruno_item["last_read_message_id"], Value::Null);

    let bruno_read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &bruno,
        None,
    )
    .await;
    assert_eq!(
        bruno_read.status,
        reqwest::StatusCode::OK,
        "{}",
        bruno_read.text
    );
    assert_eq!(
        bruno_read.json["last_read_message_id"],
        third.id.to_string()
    );
    assert_eq!(bruno_read.json["actor_id"], bruno_actor);

    let operator_list = request(&base, Method::GET, &inbox_path(org.id), &operator, None).await;
    assert_eq!(
        inbox_item(&operator_list.json, target.id)["unread"],
        1,
        "another actor reading does not clear the caller's marker"
    );
    assert_eq!(
        inbox_item(&operator_list.json, target.id)["last_read_message_id"],
        second.id.to_string()
    );

    let operator_read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &operator,
        None,
    )
    .await;
    assert_eq!(
        operator_read.json["last_read_message_id"],
        third.id.to_string()
    );
    let operator_list = request(&base, Method::GET, &inbox_path(org.id), &operator, None).await;
    assert_eq!(inbox_item(&operator_list.json, target.id)["unread"], 0);
    assert_eq!(operator_list.json["counts"]["unread"], 0);

    let other = c.org("b", "tenant-b");
    let other_agent = c.agent(&other, "caio");
    let foreign = c.conversation(&other, other_agent.id, "5522");
    let foreign_read = request(
        &base,
        Method::POST,
        &action_path(org.id, foreign.id, "read"),
        &operator,
        None,
    )
    .await;
    assert_eq!(
        foreign_read.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        foreign_read.text
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn a_legacy_null_marker_counts_as_read_until_its_updated_at() {
    let c = Scenario::new("legacy");
    let org = c.org("a", TENANT_A);
    let (operator, _) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    c.message(&org, &target, "first");
    let second = c.message(&org, &target, "second");
    let (base, disable) = serve(c.state()).await;

    let (legacy_token, legacy_actor) = c.token(org.id, "legacy");
    c.set_null_marker(&target, &legacy_actor, second.created_at);

    let list = request(&base, Method::GET, &inbox_path(org.id), &operator, None).await;
    assert_eq!(
        inbox_item(&list.json, target.id)["unread"],
        2,
        "a marker of another actor does not count"
    );

    let list = request(&base, Method::GET, &inbox_path(org.id), &legacy_token, None).await;
    let item = inbox_item(&list.json, target.id);
    assert_eq!(item["unread"], 0, "messages up to the marker time are read");
    assert_eq!(item["last_read_message_id"], Value::Null);

    let third = c.message(&org, &target, "third");
    let list = request(&base, Method::GET, &inbox_path(org.id), &legacy_token, None).await;
    assert_eq!(
        inbox_item(&list.json, target.id)["unread"],
        1,
        "a message received after the legacy marker time is unread again"
    );

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "read"),
        &legacy_token,
        None,
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    assert_eq!(read.json["last_read_message_id"], third.id.to_string());
    let list = request(&base, Method::GET, &inbox_path(org.id), &legacy_token, None).await;
    assert_eq!(inbox_item(&list.json, target.id)["unread"], 0);

    let _ = disable.send(());
}

#[tokio::test]
async fn human_message_uses_the_profile_name_without_a_name_claim() {
    let c = Scenario::new("profile-name");
    let org = c.org("a", TENANT_A);
    c.store
        .actor_profiles()
        .remember(org.id, "user:usr_local_owner", "Owner Local")
        .expect("seeds the profile");
    let owner = c.signer.token("usr_local_owner", TENANT_A, &["owner"]);
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;

    let response = request(
        &base,
        Method::POST,
        &action_path(org.id, target.id, "messages"),
        &owner,
        Some(human_body("hello from the owner", "client-1")),
    )
    .await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::CREATED,
        "{}",
        response.text
    );
    assert_eq!(
        response.json["message"]["author_id"],
        "user:usr_local_owner"
    );
    assert_eq!(response.json["message"]["author_name"], "Owner Local");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1",
            &target.id.to_string()
        ),
        Some("Owner Local".to_owned())
    );
    let payload = c
        .text(
            "SELECT payload_json FROM outbox WHERE conversation_id = ?1",
            &target.id.to_string(),
        )
        .expect("outbox payload");
    let payload: Value = serde_json::from_str(&payload).expect("payload JSON");
    assert_eq!(payload["text"], "**[Owner Local]**:\nhello from the owner");

    let _ = disable.send(());
}

#[tokio::test]
async fn historical_human_message_reads_with_the_profile_name() {
    let c = Scenario::new("historical-name");
    let org = c.org("a", TENANT_A);
    c.store
        .actor_profiles()
        .remember(org.id, "user:usr_local_owner", "Owner Local")
        .expect("seeds the profile");
    let (token, _actor) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let target = c.conversation(&org, agent.id, "5511");
    let outcome = c
        .store
        .messages()
        .register_response_human_message(
            org.id,
            target.id,
            NewHumanMessage {
                client_message_id: "client-old",
                raw_text: "old hello",
                sent_text: "**[usr_local_owner]**:\nold hello",
                author_id: "user:usr_local_owner",
                author_name: "usr_local_owner",
                attachment_ids: &[],
            },
            None,
        )
        .expect("seeds the historical message");
    assert!(matches!(outcome, HumanMessageOutcome::Stored(_)));
    let (base, disable) = serve(c.state()).await;

    let listed = request(
        &base,
        Method::GET,
        &action_path(org.id, target.id, "messages"),
        &token,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(listed.json["items"][0]["author_id"], "user:usr_local_owner");
    assert_eq!(listed.json["items"][0]["author_name"], "Owner Local");

    let shown = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/conversations/{}", org.id, target.id),
        &token,
        None,
    )
    .await;
    assert_eq!(shown.status, reqwest::StatusCode::OK, "{}", shown.text);
    assert_eq!(shown.json["last_message"]["author_name"], "Owner Local");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1",
            &target.id.to_string()
        ),
        Some("usr_local_owner".to_owned()),
        "the stored row is not rewritten on read"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn anchor_conversation_refuses_handback_and_works_with_a_human() {
    let c = Scenario::new("anchor-handback");
    let org = c.org("a", TENANT_A);
    let (token, actor) = c.token(org.id, "ana");
    let department = c
        .store
        .departments()
        .create(
            org.id,
            NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    let channel = c
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "department_id": department.id.to_string() }),
            None,
        )
        .expect("creates the channel without an assistant");
    let anchor = channel.agent_id;
    let integration: IntegrationId = channel.id.parse().expect("integration id");
    let received = c
        .store
        .inbox()
        .receive_from_channel(
            org.id,
            NewChannelInboxItem {
                integration_id: integration,
                channel: "whatsapp".to_owned(),
                external_id: "MSG-ANCHOR-1".to_owned(),
                peer: "5511".to_owned(),
                event_json: "{}".to_owned(),
                text: "hello".to_owned(),
                attachments: Vec::new(),
                customer_name: None,
            },
        )
        .expect("receives the customer message");
    let conversation = received.message.conversation_id;
    assert_eq!(
        c.store
            .conversations()
            .get(org.id, conversation)
            .expect("reads the conversation")
            .agent_id,
        anchor
    );
    let (base, disable) = serve(c.state()).await;

    let refused = request(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "handback"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        refused.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        refused.text
    );
    assert_eq!(refused.json["code"], "conversation_without_assistant");
    assert_eq!(
        c.count(
            "SELECT count(*) FROM audit_log WHERE action = 'handback' AND entity_id = ?1",
            &conversation.to_string()
        ),
        0
    );

    let taken = request(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "takeover"),
        &token,
        None,
    )
    .await;
    assert_eq!(taken.status, reqwest::StatusCode::OK, "{}", taken.text);
    assert_eq!(taken.json["status"], "transferred");
    assert_eq!(taken.json["assignee_id"], actor);
    let before = c
        .store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the conversation");

    let refused_after_takeover = request(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "handback"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        refused_after_takeover.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        refused_after_takeover.text
    );
    assert_eq!(
        refused_after_takeover.json["code"],
        "conversation_without_assistant"
    );
    assert_eq!(
        c.store
            .conversations()
            .get(org.id, conversation)
            .expect("reads the conversation"),
        before
    );

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "messages"),
        &token,
        Some(human_body("hello from Ana", "client-anchor-1")),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["conversation"]["status"], "transferred");
    assert_eq!(sent.json["conversation"]["assignee_id"], actor);

    let current = c
        .store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the conversation");
    let closed = request_versioned(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "close"),
        &token,
        current.version,
        None,
    )
    .await;
    assert_eq!(closed.status, reqwest::StatusCode::OK, "{}", closed.text);
    assert_eq!(closed.json["status"], "closed");

    let closed_row = c
        .store
        .conversations()
        .get(org.id, conversation)
        .expect("reads the closed conversation");
    let reopened = request_versioned(
        &base,
        Method::POST,
        &action_path(org.id, conversation, "reopen"),
        &token,
        closed_row.version,
        None,
    )
    .await;
    assert_eq!(
        reopened.status,
        reqwest::StatusCode::OK,
        "{}",
        reopened.text
    );
    assert_eq!(reopened.json["status"], "transferred");
    assert_eq!(reopened.json["assignee_id"], actor);

    let _ = disable.send(());
}

fn page_ids(response: &Response) -> Vec<String> {
    assert_eq!(
        response.status,
        reqwest::StatusCode::OK,
        "{}",
        response.text
    );
    response.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("conversation id").to_owned())
        .collect()
}

#[tokio::test]
async fn recent_sort_paginates_with_cursor_and_keeps_counts_stable() {
    let c = Scenario::new("recent-pages");
    let org = c.org("a", TENANT_A);
    let (token, _) = c.token(org.id, "ana");
    let agent = c.agent(&org, "bia");
    let mut seeded = Vec::new();
    for i in 0..60 {
        let conversation = c.conversation(&org, agent.id, &format!("60{i:04}"));
        let activity = 1_700_000_000_000 + (i / 3) * 1_000;
        c.store
            .conversations()
            .touch(org.id, conversation.id, activity)
            .expect("touches the conversation");
        seeded.push((activity, conversation.id.to_string()));
    }
    seeded.sort_by(|left, right| right.cmp(left));
    let expected: Vec<String> = seeded.into_iter().map(|(_, id)| id).collect();
    let (base, disable) = serve(c.state()).await;
    let list_url = format!("/admin/v1/orgs/{}/conversations?sort=recent", org.id);

    let first = request(
        &base,
        Method::GET,
        &format!("{list_url}&limit=40"),
        &token,
        None,
    )
    .await;
    let first_ids = page_ids(&first);
    assert_eq!(first_ids.len(), 40);
    let cursor = first.json["next_cursor"]
        .as_str()
        .expect("page one carries a next_cursor")
        .to_owned();
    assert_eq!(first.json["counts"]["all"], 60);

    let second = request(
        &base,
        Method::GET,
        &format!("{list_url}&limit=40&cursor={cursor}"),
        &token,
        None,
    )
    .await;
    let second_ids = page_ids(&second);
    assert_eq!(second_ids.len(), 20);
    assert!(second.json["next_cursor"].is_null());
    assert_eq!(second.json["counts"], first.json["counts"]);

    let mut combined = first_ids.clone();
    combined.extend(second_ids.iter().cloned());
    assert_eq!(combined, expected);

    let invalid = request(
        &base,
        Method::GET,
        &format!("{list_url}&cursor=not-a-cursor"),
        &token,
        None,
    )
    .await;
    assert_eq!(invalid.status, reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(invalid.json["code"], "invalid_request");

    let by_id = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/conversations?limit=40", org.id),
        &token,
        None,
    )
    .await;
    let by_id_first = page_ids(&by_id);
    let by_id_cursor = by_id.json["next_cursor"]
        .as_str()
        .expect("sort by id keeps its cursor")
        .to_owned();
    assert_eq!(by_id_cursor.len(), 36);
    assert_eq!(by_id_first.len(), 40);
    let by_id_second = request(
        &base,
        Method::GET,
        &format!(
            "/admin/v1/orgs/{}/conversations?limit=40&cursor={by_id_cursor}",
            org.id
        ),
        &token,
        None,
    )
    .await;
    let by_id_rest = page_ids(&by_id_second);
    assert_eq!(by_id_rest.len(), 20);
    assert!(by_id_second.json["next_cursor"].is_null());

    let _ = disable.send(());
}
