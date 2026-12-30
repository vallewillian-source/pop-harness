use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{NewAgent, NewConversation, NewInternalConversation, NewOrg, Org, Page, Store};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{ConversationId, MessageId, OrgId};
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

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
        self.token_with_claim_name(subject, None, tenant, roles)
    }

    fn token_with_name(&self, subject: &str, name: &str, tenant: &str, roles: &[&str]) -> String {
        self.token_with_claim_name(subject, Some(name), tenant, roles)
    }

    fn token_with_claim_name(
        &self,
        subject: &str,
        name: Option<&str>,
        tenant: &str,
        roles: &[&str],
    ) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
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
        if let Some(name) = name {
            claims["name"] = json!(name);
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
            std::env::temp_dir().join(format!("poph-internal-{label}-{}-{n}", std::process::id()));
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

    fn count(&self, sql: &str, parameter: &str) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.query_row(sql, [parameter], |row| row.get(0))
            .expect("counts")
    }

    fn text(&self, sql: &str, parameter: &str) -> Option<String> {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.query_row(sql, [parameter], |row| row.get(0)).ok()
    }

    fn set_null_marker(&self, conversation: &str, actor: &str, updated_at: i64) {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.execute(
            "INSERT INTO conversation_reads
                (conversation_id, actor_id, last_read_message_id, updated_at)
             VALUES (?1, ?2, NULL, ?3)
             ON CONFLICT (conversation_id, actor_id) DO UPDATE
                SET last_read_message_id = NULL, updated_at = excluded.updated_at",
            rusqlite::params![conversation, actor, updated_at],
        )
        .expect("writes the legacy marker");
    }

    fn audited(&self, org: OrgId, action: &str, entity_id: &str) -> bool {
        self.store
            .audit()
            .list(org, poph_store::Page::with_limit(100))
            .expect("reads the audit")
            .iter()
            .any(|entry| {
                entry.action == action
                    && entry.entity == "internal_conversation"
                    && entry.entity_id.as_deref() == Some(entity_id)
                    && entry.actor_kind == "human"
            })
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

fn conversations_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/internal-conversations")
}

fn action_path(org: OrgId, conversation: &str, action: &str) -> String {
    format!("/admin/v1/orgs/{org}/internal-conversations/{conversation}/{action}")
}

fn participant_path(org: OrgId, conversation: &str, actor: &str) -> String {
    let actor = actor.replace(':', "%3A");
    format!("/admin/v1/orgs/{org}/internal-conversations/{conversation}/participants/{actor}")
}

fn participant_ids(json: &Value) -> Vec<String> {
    json["participants"]
        .as_array()
        .expect("participants")
        .iter()
        .map(|participant| {
            participant["actor_id"]
                .as_str()
                .expect("actor id")
                .to_owned()
        })
        .collect()
}

fn item_of<'a>(json: &'a Value, conversation: &str) -> &'a Value {
    json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == conversation)
        .expect("conversation in the list")
}

fn latest_event_seq(c: &Scenario, org: OrgId) -> u64 {
    c.store
        .org_events()
        .list_since(org, None, poph_store::LIMIT_EVENTS as u32)
        .expect("reads the events")
        .last()
        .map(|event| event.seq)
        .expect("the org has at least one event")
}

#[tokio::test]
async fn create_and_list_only_the_conversations_of_the_actor() {
    let c = Scenario::new("create");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let carol = c.signer.token("carol", TENANT_A, &["manager"]);
    let dave = c.signer.token("dave", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let direct = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": " Shift handover ", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        direct.status,
        reqwest::StatusCode::CREATED,
        "{}",
        direct.text
    );
    assert_eq!(direct.json["channel"], "internal");
    assert_eq!(direct.json["type"], "direct");
    assert_eq!(direct.json["title"], "Shift handover");
    assert_eq!(direct.json["created_by"], "user:alice");
    assert_eq!(direct.json["last_message_at"], Value::Null);
    let participants = direct.json["participants"]
        .as_array()
        .expect("participants");
    assert_eq!(participants.len(), 2);
    assert_eq!(participants[0]["actor_id"], "user:alice");
    assert_eq!(participants[0]["role"], "creator");
    assert_eq!(participants[1]["actor_id"], "user:bob");
    assert_eq!(participants[1]["role"], "member");
    let conversation = direct.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    assert_eq!(
        c.text(
            "SELECT channel FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("internal".to_owned())
    );
    assert_eq!(
        c.text(
            "SELECT status FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("closed".to_owned())
    );
    assert!(
        c.text(
            "SELECT agent_id FROM conversations WHERE id = ?1",
            &conversation
        )
        .is_some_and(|agent| !agent.is_empty()),
        "the row keeps the agent anchor required by the schema"
    );
    for (label, sql) in [
        (
            "outbox",
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
        ),
        (
            "cases",
            "SELECT count(*) FROM cases WHERE conversation_id = ?1",
        ),
        (
            "messages",
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
        ),
    ] {
        assert_eq!(c.count(sql, &conversation), 0, "{label}");
    }
    assert!(
        c.audited(org.id, "create", &conversation),
        "the creation is audited"
    );

    let group = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:carol", "user:alice"]})),
    )
    .await;
    assert_eq!(group.status, reqwest::StatusCode::CREATED, "{}", group.text);
    assert_eq!(group.json["type"], "group");
    assert_eq!(group.json["title"], Value::Null);
    assert_eq!(group.json["created_by"], "user:alice");
    assert_eq!(participant_ids(&group.json).len(), 3);

    for (label, token, expected) in [
        ("alice", &alice, 2usize),
        ("bob", &bob, 2),
        ("carol", &carol, 1),
        ("dave", &dave, 0),
    ] {
        let listed = request(&base, Method::GET, &conversations_path(org.id), token, None).await;
        assert_eq!(
            listed.status,
            reqwest::StatusCode::OK,
            "{label}: {}",
            listed.text
        );
        assert_eq!(
            listed.json["items"].as_array().expect("items").len(),
            expected,
            "{label}"
        );
    }

    let foreign_org = c.org("b", TENANT_B);
    let foreign = request(
        &base,
        Method::GET,
        &conversations_path(foreign_org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        foreign.text
    );

    let empty = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "   ", "participant_ids": ["  "]})),
    )
    .await;
    assert_eq!(empty.status, reqwest::StatusCode::CREATED, "{}", empty.text);
    assert_eq!(empty.json["title"], Value::Null);
    assert_eq!(participant_ids(&empty.json), vec!["user:alice".to_owned()]);

    let _ = disable.send(());
}

#[tokio::test]
async fn message_creates_no_outbox_and_publishes_the_event() {
    let c = Scenario::new("message");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let carol = c.signer.token("carol", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "  hello from Ana  "})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["channel"], "internal");
    assert_eq!(sent.json["author_id"], "user:alice");
    assert_eq!(sent.json["author_name"], "alice");
    assert_eq!(sent.json["text"], "hello from Ana");
    let message = sent.json["id"].as_str().expect("message id").to_owned();

    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        1
    );
    assert_eq!(
        c.count(
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation
        ),
        0
    );
    assert_eq!(
        c.text(
            "SELECT status FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("closed".to_owned()),
        "the internal message does not change the status"
    );
    assert_eq!(
        c.count(
            "SELECT count(*) FROM conversations WHERE id = ?1 AND last_message_at IS NOT NULL",
            &conversation
        ),
        1,
        "the conversation records the last message"
    );
    assert!(
        c.audited(org.id, "message", &conversation),
        "the message is audited"
    );

    let events = c
        .store
        .org_events()
        .list_since(org.id, None, 10)
        .expect("reads the events");
    let event = events
        .iter()
        .find(|event| event.kind == poph_store::EVENT_MESSAGE_CREATED)
        .expect("the message publishes the event");
    assert_eq!(
        event.conversation_id.map(|id| id.to_string()),
        Some(conversation.clone())
    );
    let payload: Value = serde_json::from_str(&event.payload).expect("event payload");
    assert_eq!(payload["message_id"], message);
    assert_eq!(payload["author_id"], "user:alice");
    assert_eq!(payload["channel"], "internal");
    let notified = payload["participants"]
        .as_array()
        .expect("participants in the event");
    assert!(notified.iter().any(|actor| actor == "user:alice"));
    assert!(notified.iter().any(|actor| actor == "user:bob"));

    let listed = request(
        &base,
        Method::GET,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let items = listed.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], message);
    assert_eq!(items[0]["text"], "hello from Ana");
    assert_eq!(listed.json["next_cursor"], Value::Null);

    let outsider = request(
        &base,
        Method::GET,
        &action_path(org.id, &conversation, "messages"),
        &carol,
        None,
    )
    .await;
    assert_eq!(
        outsider.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        outsider.text
    );

    let outsider_write = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &carol,
        Some(json!({"text": "not allowed"})),
    )
    .await;
    assert_eq!(
        outsider_write.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        outsider_write.text
    );

    let empty = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "   "})),
    )
    .await;
    assert_eq!(
        empty.status,
        reqwest::StatusCode::BAD_REQUEST,
        "{}",
        empty.text
    );
    assert_eq!(empty.json["code"], "validation_error");

    let customer_route = request(
        &base,
        Method::POST,
        &format!(
            "/admin/v1/orgs/{}/conversations/{conversation}/messages",
            org.id
        ),
        &alice,
        Some(json!({"text": "customer", "client_message_id": "client-1"})),
    )
    .await;
    assert_eq!(
        customer_route.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        customer_route.text
    );
    assert_eq!(customer_route.json["code"], "conversation_closed");
    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        1,
        "the customer route does not store a message"
    );
    assert_eq!(
        c.count(
            "SELECT count(*) FROM outbox WHERE conversation_id = ?1",
            &conversation
        ),
        0
    );
    assert_eq!(
        c.text(
            "SELECT status FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("closed".to_owned())
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn read_marks_the_message_and_a_viewer_reads_without_writing() {
    let c = Scenario::new("read");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let dave = c.signer.token("dave", TENANT_A, &["operator"]);
    let viewer = c.signer.token("reader", TENANT_A, &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:reader"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    assert_eq!(created.json["type"], "group");
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "please read"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let message = sent.json["id"].as_str().expect("message id").to_owned();

    let marked = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &bob,
        Some(json!({"last_read_message_id": message})),
    )
    .await;
    assert_eq!(marked.status, reqwest::StatusCode::OK, "{}", marked.text);
    assert_eq!(marked.json["actor_id"], "user:bob");
    assert_eq!(marked.json["last_read_message_id"], message);
    assert_eq!(
        c.text(
            "SELECT actor_id FROM conversation_reads WHERE conversation_id = ?1",
            &conversation
        ),
        Some("user:bob".to_owned())
    );

    let unknown = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &alice,
        Some(json!({"last_read_message_id": MessageId::generate().to_string()})),
    )
    .await;
    assert_eq!(
        unknown.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        unknown.text
    );

    let outsider = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &dave,
        None,
    )
    .await;
    assert_eq!(
        outsider.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        outsider.text
    );

    let viewer_read = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &viewer,
        None,
    )
    .await;
    assert_eq!(
        viewer_read.status,
        reqwest::StatusCode::OK,
        "{}",
        viewer_read.text
    );
    assert_eq!(viewer_read.json["actor_id"], "user:reader");

    let viewer_list = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &viewer,
        None,
    )
    .await;
    assert_eq!(viewer_list.status, reqwest::StatusCode::OK);
    assert_eq!(
        viewer_list.json["items"].as_array().expect("items").len(),
        1
    );

    let viewer_write = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &viewer,
        Some(json!({"text": "not allowed"})),
    )
    .await;
    assert_eq!(
        viewer_write.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        viewer_write.text
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn participants_add_leave_and_remove_follow_the_rules() {
    let c = Scenario::new("participants");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let carol = c.signer.token("carol", TENANT_A, &["manager"]);
    let dave = c.signer.token("dave", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Team", "participant_ids": ["user:bob", "user:carol"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let group = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let added = request(
        &base,
        Method::POST,
        &action_path(org.id, &group, "participants"),
        &bob,
        Some(json!({"actor_ids": ["user:dave", "user:dave"]})),
    )
    .await;
    assert_eq!(added.status, reqwest::StatusCode::OK, "{}", added.text);
    assert_eq!(participant_ids(&added.json).len(), 4);
    assert!(
        c.audited(org.id, "add_participant", &group),
        "adding a participant is audited"
    );

    let denied = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:dave"),
        &bob,
        None,
    )
    .await;
    assert_eq!(
        denied.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        denied.text
    );

    let stranger = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:bob"),
        &dave,
        None,
    )
    .await;
    assert_eq!(
        stranger.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        stranger.text
    );

    let left = request(
        &base,
        Method::POST,
        &action_path(org.id, &group, "leave"),
        &dave,
        None,
    )
    .await;
    assert_eq!(left.status, reqwest::StatusCode::OK, "{}", left.text);
    assert_eq!(left.json["left"], true);
    assert!(c.audited(org.id, "leave", &group), "leaving is audited");
    let dave_list = request(&base, Method::GET, &conversations_path(org.id), &dave, None).await;
    assert_eq!(dave_list.json["items"].as_array().expect("items").len(), 0);
    let dave_write = request(
        &base,
        Method::POST,
        &action_path(org.id, &group, "messages"),
        &dave,
        Some(json!({"text": "still here"})),
    )
    .await;
    assert_eq!(
        dave_write.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        dave_write.text
    );
    let dave_again = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:bob"),
        &dave,
        None,
    )
    .await;
    assert_eq!(
        dave_again.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        dave_again.text
    );

    let readded = request(
        &base,
        Method::POST,
        &action_path(org.id, &group, "participants"),
        &bob,
        Some(json!({"actor_ids": ["user:dave"]})),
    )
    .await;
    assert_eq!(readded.status, reqwest::StatusCode::OK, "{}", readded.text);
    assert_eq!(participant_ids(&readded.json).len(), 4);

    let removed_by_manager = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:dave"),
        &carol,
        None,
    )
    .await;
    assert_eq!(
        removed_by_manager.status,
        reqwest::StatusCode::OK,
        "{}",
        removed_by_manager.text
    );
    assert_eq!(participant_ids(&removed_by_manager.json).len(), 3);
    assert!(
        c.audited(org.id, "remove_participant", &group),
        "removing a participant is audited"
    );

    let missing = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:nobody"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        missing.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        missing.text
    );

    let removed_by_creator = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &group, "user:carol"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        removed_by_creator.status,
        reqwest::StatusCode::OK,
        "{}",
        removed_by_creator.text
    );
    assert_eq!(
        participant_ids(&removed_by_creator.json),
        vec!["user:alice", "user:bob"]
    );
    let carla_list = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &carol,
        None,
    )
    .await;
    assert_eq!(carla_list.json["items"].as_array().expect("items").len(), 0);

    let direct = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        direct.status,
        reqwest::StatusCode::CREATED,
        "{}",
        direct.text
    );
    assert_eq!(direct.json["type"], "direct");
    let direct_id = direct.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let refused = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &direct_id, "user:bob"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        refused.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        refused.text
    );
    assert_eq!(refused.json["code"], "direct_conversation");
    let refused_inverse = request(
        &base,
        Method::DELETE,
        &participant_path(org.id, &direct_id, "user:alice"),
        &bob,
        None,
    )
    .await;
    assert_eq!(
        refused_inverse.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        refused_inverse.text
    );
    let direct_leave = request(
        &base,
        Method::POST,
        &action_path(org.id, &direct_id, "leave"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        direct_leave.status,
        reqwest::StatusCode::OK,
        "{}",
        direct_leave.text
    );
    let alice_list = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert!(
        !alice_list.json["items"]
            .as_array()
            .expect("items")
            .iter()
            .any(|item| item["id"] == direct_id),
        "the actor no longer lists the conversation they left"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn an_internal_conversation_is_readable_only_inside_its_own_org() {
    let c = Scenario::new("org");
    let org = c.org("a", TENANT_A);
    let other = c.org("b", TENANT_B);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation: ConversationId = created.json["id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    let org_text = org.id.to_string();
    assert_eq!(
        created.json["org_id"],
        Value::String(org_text),
        "the conversation belongs to the org of the route"
    );

    let foreign = request(
        &base,
        Method::GET,
        &action_path(other.id, &conversation.to_string(), "messages"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::FORBIDDEN,
        "{}",
        foreign.text
    );

    let missing = request(
        &base,
        Method::GET,
        &action_path(org.id, &ConversationId::generate().to_string(), "messages"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        missing.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        missing.text
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn reserved_agent_and_internal_conversations_stay_out_of_the_normal_listings() {
    let c = Scenario::new("listings");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let agent = c
        .store
        .agents()
        .create(
            org.id,
            NewAgent {
                name: "Sales".to_owned(),
                slug: "sales".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");
    let customer = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the customer conversation");

    let internal = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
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
        .expect("internal conversation id")
        .to_owned();

    let agents = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/agents", org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(agents.status, reqwest::StatusCode::OK, "{}", agents.text);
    let items = agents.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{}", agents.text);
    assert_eq!(items[0]["slug"], "sales");
    assert!(
        !items
            .iter()
            .any(|item| item["slug"] == poph_store::SLUG_RESERVED_AGENT),
        "the reserved agent is not listed: {}",
        agents.text
    );

    let reserved = c
        .text(
            "SELECT id FROM agents WHERE slug = ?1",
            poph_store::SLUG_RESERVED_AGENT,
        )
        .expect("the reserved agent exists");
    assert!(!reserved.is_empty());
    let stored = c
        .store
        .agents()
        .list(org.id, Page::with_limit(50))
        .expect("lists the agents");
    assert_eq!(stored.len(), 1);
    assert!(
        stored.iter().all(|agent| agent.id.to_string() != reserved),
        "the store listing skips the reserved agent"
    );
    assert_eq!(
        c.store
            .agents()
            .list_active(org.id)
            .expect("lists the active agents")
            .len(),
        1
    );

    for (label, query, expected) in [
        ("all", "", 1usize),
        ("open", "?status=open", 1),
        ("closed", "?status=closed", 0),
        ("transferred", "?status=transferred", 0),
        ("recent", "?sort=recent", 1),
    ] {
        let listed = request(
            &base,
            Method::GET,
            &format!("/admin/v1/orgs/{}/conversations{query}", org.id),
            &alice,
            None,
        )
        .await;
        assert_eq!(
            listed.status,
            reqwest::StatusCode::OK,
            "{label}: {}",
            listed.text
        );
        let items = listed.json["items"].as_array().expect("items");
        assert_eq!(items.len(), expected, "{label}: {}", listed.text);
        assert!(
            !items.iter().any(|item| item["id"] == internal_id),
            "{label}: the internal conversation stays out of the inbox list"
        );
        if expected == 1 {
            assert_eq!(items[0]["id"], customer.id.to_string(), "{label}");
        }
    }

    let stored = c
        .store
        .conversations()
        .list(org.id, None, Page::with_limit(50))
        .expect("lists the conversations");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, customer.id);
    let closed = c
        .store
        .conversations()
        .list(
            org.id,
            Some(poph_store::ConversationStatus::Closed),
            Page::with_limit(50),
        )
        .expect("lists the closed conversations");
    assert!(closed.is_empty());

    let internal_list = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(internal_list.status, reqwest::StatusCode::OK);
    assert_eq!(
        internal_list.json["items"].as_array().expect("items").len(),
        1,
        "the internal route still lists the conversation"
    );

    let counts = c
        .store
        .agents()
        .count_active_by_org(&[org.id])
        .expect("counts the active agents");
    assert_eq!(counts.get(&org.id).copied(), Some(1));
    let providers = poph_store::agents_by_provider_at(c.store.harness_path())
        .expect("groups the agents by provider");
    assert!(
        !providers.iter().any(|(provider, _)| provider == "internal"),
        "the reserved agent does not appear in the provider aggregation: {providers:?}"
    );

    let empty = c.org("b", TENANT_B);
    c.store
        .internal_chat()
        .create(
            empty.id,
            NewInternalConversation {
                title: None,
                created_by: "user:carol",
                participant_ids: &[],
            },
        )
        .expect("creates an internal conversation in the empty org");
    c.store
        .orgs()
        .delete(empty.id)
        .expect("the reserved agent does not block deleting the org");

    let _ = disable.send(());
}

#[tokio::test]
async fn list_carries_the_last_message_preview_and_null_without_messages() {
    let c = Scenario::new("last-message");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let empty = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:carol"]})),
    )
    .await;
    assert_eq!(empty.status, reqwest::StatusCode::CREATED, "{}", empty.text);
    let empty_conversation = empty.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let filler = "x".repeat(200);
    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": format!("**Release** notes: [board](https://example.test) {filler}")})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);

    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(listed.json["items"].as_array().expect("items").len(), 2);

    let with_messages = item_of(&listed.json, &conversation);
    let last_message = &with_messages["last_message"];
    assert_eq!(last_message["id"], sent.json["id"]);
    assert_eq!(last_message["author_id"], "user:alice");
    assert_eq!(last_message["author_name"], "alice");
    assert_eq!(last_message["created_at"], sent.json["created_at"]);
    let expected = format!("Release notes: board {}", "x".repeat(139));
    assert_eq!(last_message["text"], expected);
    assert_eq!(
        last_message["text"].as_str().expect("text").chars().count(),
        160
    );

    let without_messages = item_of(&listed.json, &empty_conversation);
    assert_eq!(without_messages["last_message"], Value::Null);
    assert_eq!(without_messages["last_message_at"], Value::Null);

    let _ = disable.send(());
}

#[tokio::test]
async fn list_unread_counts_other_actors_after_the_read_marker() {
    let c = Scenario::new("unread");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let first = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "first"})),
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::CREATED, "{}", first.text);

    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    let item = item_of(&listed.json, &conversation);
    assert_eq!(
        item["unread"], 1,
        "no read row means every message is unread"
    );
    assert_eq!(item["last_message"]["text"], "first");

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["unread"],
        0,
        "the actor does not count the own message"
    );

    tokio::time::sleep(Duration::from_millis(5)).await;
    let second = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        Some(json!({"text": "second"})),
    )
    .await;
    assert_eq!(
        second.status,
        reqwest::StatusCode::CREATED,
        "{}",
        second.text
    );

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    let item = item_of(&listed.json, &conversation);
    assert_eq!(item["unread"], 1);
    assert_eq!(item["last_message"]["text"], "second");

    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    assert_eq!(
        item_of(&listed.json, &conversation)["unread"],
        1,
        "the first message is still unread and the own message never counts"
    );

    let marked = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &bob,
        Some(json!({"last_read_message_id": first.json["id"]})),
    )
    .await;
    assert_eq!(marked.status, reqwest::StatusCode::OK, "{}", marked.text);
    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    let item = item_of(&listed.json, &conversation);
    assert_eq!(item["unread"], 0);
    assert_eq!(item["last_message"]["text"], "second");

    let marked = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &alice,
        Some(json!({"last_read_message_id": second.json["id"]})),
    )
    .await;
    assert_eq!(marked.status, reqwest::StatusCode::OK, "{}", marked.text);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(item_of(&listed.json, &conversation)["unread"], 0);

    tokio::time::sleep(Duration::from_millis(5)).await;
    let third = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        Some(json!({"text": "third"})),
    )
    .await;
    assert_eq!(third.status, reqwest::StatusCode::CREATED, "{}", third.text);

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(item_of(&listed.json, &conversation)["unread"], 1);
    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    let item = item_of(&listed.json, &conversation);
    assert_eq!(
        item["unread"], 0,
        "the own messages after the marker never count"
    );
    assert_eq!(item["last_message"]["text"], "third");

    let whole = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &bob,
        None,
    )
    .await;
    assert_eq!(whole.status, reqwest::StatusCode::OK, "{}", whole.text);
    assert_eq!(whole.json["last_read_message_id"], third.json["id"]);
    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    assert_eq!(item_of(&listed.json, &conversation)["unread"], 0);
    assert_eq!(
        c.text(
            "SELECT last_read_message_id FROM conversation_reads
              WHERE conversation_id = ?1 AND actor_id = 'user:bob'",
            &conversation
        ),
        Some(third.json["id"].as_str().expect("third id").to_owned()),
        "an empty body stores the newest message id"
    );

    let whole = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &alice,
        None,
    )
    .await;
    assert_eq!(whole.status, reqwest::StatusCode::OK, "{}", whole.text);
    assert_eq!(whole.json["last_read_message_id"], third.json["id"]);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(item_of(&listed.json, &conversation)["unread"], 0);
    assert_eq!(
        c.text(
            "SELECT last_read_message_id FROM conversation_reads
              WHERE conversation_id = ?1 AND actor_id = 'user:alice'",
            &conversation
        ),
        Some(third.json["id"].as_str().expect("third id").to_owned()),
        "an empty body stores the newest message id"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn a_legacy_null_marker_counts_as_read_until_its_updated_at() {
    let c = Scenario::new("legacy");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let first = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "first"})),
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::CREATED, "{}", first.text);

    tokio::time::sleep(Duration::from_millis(5)).await;
    let second = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        Some(json!({"text": "second"})),
    )
    .await;
    assert_eq!(
        second.status,
        reqwest::StatusCode::CREATED,
        "{}",
        second.text
    );

    c.set_null_marker(
        &conversation,
        "user:alice",
        second.json["created_at"].as_i64().expect("created at"),
    );

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["unread"],
        0,
        "messages up to the marker time are read"
    );

    tokio::time::sleep(Duration::from_millis(5)).await;
    let third = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        Some(json!({"text": "third"})),
    )
    .await;
    assert_eq!(third.status, reqwest::StatusCode::CREATED, "{}", third.text);

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["unread"],
        1,
        "a message received after the legacy marker time is unread again"
    );

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &alice,
        None,
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    assert_eq!(read.json["last_read_message_id"], third.json["id"]);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(item_of(&listed.json, &conversation)["unread"], 0);

    let _ = disable.send(());
}

#[tokio::test]
async fn list_event_seq_is_the_latest_org_event() {
    let c = Scenario::new("event-seq");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let other = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:carol"]})),
    )
    .await;
    assert_eq!(other.status, reqwest::StatusCode::CREATED, "{}", other.text);
    let other_conversation = other.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let after_create = latest_event_seq(&c, org.id);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(
        item_of(&listed.json, &conversation)["event_seq"],
        after_create
    );
    assert_eq!(
        item_of(&listed.json, &other_conversation)["event_seq"],
        after_create
    );

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "baseline"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let after_message = latest_event_seq(&c, org.id);
    assert!(after_message > after_create);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["event_seq"],
        after_message
    );

    let marked = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &alice,
        Some(json!({"last_read_message_id": sent.json["id"]})),
    )
    .await;
    assert_eq!(marked.status, reqwest::StatusCode::OK, "{}", marked.text);
    let after_read = latest_event_seq(&c, org.id);
    assert!(after_read > after_message);
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["event_seq"],
        after_read
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn participants_carry_the_display_names_of_known_actors() {
    let c = Scenario::new("display-names");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    c.store
        .actor_profiles()
        .remember(org.id, "user:bob", "Bia Lima")
        .expect("remembers the profile");
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let participants = created.json["participants"]
        .as_array()
        .expect("participants");
    assert_eq!(participants[0]["actor_id"], "user:alice");
    assert_eq!(participants[0]["display_name"], Value::Null);
    assert_eq!(participants[1]["actor_id"], "user:bob");
    assert_eq!(participants[1]["display_name"], "Bia Lima");

    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let items = listed.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    let participants = items[0]["participants"].as_array().expect("participants");
    assert_eq!(participants[0]["display_name"], Value::Null);
    assert_eq!(participants[1]["display_name"], "Bia Lima");

    let _ = disable.send(());
}

#[tokio::test]
async fn a_named_token_is_remembered_once_and_names_its_messages() {
    let c = Scenario::new("claim-name");
    let org = c.org("a", TENANT_A);
    let alice = c
        .signer
        .token_with_name("alice", "Ana Souza", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    assert_eq!(created.json["participants"][0]["display_name"], "Ana Souza");
    assert_eq!(
        c.text(
            "SELECT display_name FROM actor_profiles WHERE org_id = ?1 AND actor_id = 'user:alice'",
            &org.id.to_string()
        ),
        Some("Ana Souza".to_owned())
    );
    let first_updated_at = c
        .text(
            "SELECT CAST(updated_at AS TEXT) FROM actor_profiles WHERE org_id = ?1 AND actor_id = 'user:alice'",
            &org.id.to_string(),
        )
        .expect("the profile exists");

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(
        c.text(
            "SELECT CAST(updated_at AS TEXT) FROM actor_profiles WHERE org_id = ?1 AND actor_id = 'user:alice'",
            &org.id.to_string()
        )
        .expect("the profile exists"),
        first_updated_at,
        "an unchanged name does not write the profile again"
    );

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "hello"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["author_id"], "user:alice");
    assert_eq!(sent.json["author_name"], "Ana Souza");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        Some("Ana Souza".to_owned())
    );
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        item_of(&listed.json, &conversation)["last_message"]["author_name"],
        "Ana Souza"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn participants_fall_back_to_the_newest_message_author_name() {
    let c = Scenario::new("fallback-name");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation: ConversationId = created.json["id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    c.store
        .internal_chat()
        .post(org.id, conversation, "user:bob", "Old Bob", "old", None)
        .expect("posts the old message");
    c.store
        .internal_chat()
        .post(org.id, conversation, "user:bob", "Bob Stone", "new", None)
        .expect("posts the named message");
    c.store
        .internal_chat()
        .post(org.id, conversation, "user:bob", "bob", "raw subject", None)
        .expect("posts the raw subject");
    c.store
        .internal_chat()
        .post(
            org.id,
            conversation,
            "user:bob",
            "user:bob",
            "raw actor id",
            None,
        )
        .expect("posts the raw actor id");

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let participants = item_of(&listed.json, &conversation.to_string())["participants"]
        .as_array()
        .expect("participants");
    assert_eq!(participants[1]["display_name"], "Bob Stone");

    c.store
        .actor_profiles()
        .remember(org.id, "user:bob", "Bia Lima")
        .expect("remembers the profile");
    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &alice,
        None,
    )
    .await;
    let participants = item_of(&listed.json, &conversation.to_string())["participants"]
        .as_array()
        .expect("participants");
    assert_eq!(
        participants[1]["display_name"], "Bia Lima",
        "the profile wins over the message fallback"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn members_carry_display_names_and_remember_the_caller() {
    let c = Scenario::new("members-names");
    let org = c.org("a", TENANT_A);
    let alice = c
        .signer
        .token_with_name("alice", "Ana Souza", TENANT_A, &["manager"]);
    let support = c
        .store
        .departments()
        .create(
            org.id,
            poph_store::NewDepartment {
                name: "Support".to_owned(),
                description: String::new(),
            },
        )
        .expect("creates the department");
    let members = vec![
        "user:alice".to_owned(),
        "user:bob".to_owned(),
        "user:carol".to_owned(),
    ];
    c.store
        .department_memberships()
        .replace(org.id, support.id, &members)
        .expect("replaces the department composition");
    c.store
        .actor_profiles()
        .remember(org.id, "user:bob", "Bia Lima")
        .expect("remembers the profile");
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:carol"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation: ConversationId = created.json["id"]
        .as_str()
        .expect("conversation id")
        .parse()
        .expect("conversation id");
    c.store
        .internal_chat()
        .post(
            org.id,
            conversation,
            "user:carol",
            "Carol Dias",
            "hello",
            None,
        )
        .expect("posts the message");

    let listed = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/members", org.id),
        &alice,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let item = listed.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["department_id"] == support.id.to_string())
        .expect("support listed");
    assert_eq!(
        item["actor_ids"],
        json!(["user:alice", "user:bob", "user:carol"])
    );
    assert_eq!(
        item["actors"],
        json!([
            {"actor_id": "user:alice", "display_name": "Ana Souza"},
            {"actor_id": "user:bob", "display_name": "Bia Lima"},
            {"actor_id": "user:carol", "display_name": "Carol Dias"},
        ])
    );
    assert_eq!(
        c.text(
            "SELECT display_name FROM actor_profiles WHERE org_id = ?1 AND actor_id = 'user:alice'",
            &org.id.to_string()
        ),
        Some("Ana Souza".to_owned()),
        "the members handler remembers the caller"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn a_token_without_a_name_claim_uses_the_profile_name() {
    let c = Scenario::new("profile-name");
    let org = c.org("a", TENANT_A);
    c.store
        .actor_profiles()
        .remember(org.id, "user:usr_local_owner", "Owner Local")
        .expect("seeds the profile");
    let owner = c.signer.token("usr_local_owner", TENANT_A, &["owner"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &owner,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &owner,
        Some(json!({"text": "hello"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(sent.json["author_id"], "user:usr_local_owner");
    assert_eq!(sent.json["author_name"], "Owner Local");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        Some("Owner Local".to_owned())
    );

    let listed = request(
        &base,
        Method::GET,
        &action_path(org.id, &conversation, "messages"),
        &owner,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(listed.json["items"][0]["author_name"], "Owner Local");

    let listed = request(
        &base,
        Method::GET,
        &conversations_path(org.id),
        &owner,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    assert_eq!(
        item_of(&listed.json, &conversation)["last_message"]["author_name"],
        "Owner Local"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn a_historical_subject_name_reads_with_the_profile_name() {
    let c = Scenario::new("historical-name");
    let org = c.org("a", TENANT_A);
    c.store
        .actor_profiles()
        .remember(org.id, "user:usr_local_owner", "Owner Local")
        .expect("seeds the profile");
    let owner = c.signer.token("usr_local_owner", TENANT_A, &["owner"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &owner,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation_text = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let conversation: ConversationId = conversation_text.parse().expect("conversation id");
    c.store
        .internal_chat()
        .post(
            org.id,
            conversation,
            "user:usr_local_owner",
            "usr_local_owner",
            "old hello",
            None,
        )
        .expect("posts the historical message");
    c.store
        .internal_chat()
        .post(org.id, conversation, "user:bob", "bob", "bob hello", None)
        .expect("posts the message without a profile");

    let listed = request(
        &base,
        Method::GET,
        &action_path(org.id, &conversation_text, "messages"),
        &owner,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let items = listed.json["items"].as_array().expect("items");
    let owner_message = items
        .iter()
        .find(|item| item["author_id"] == "user:usr_local_owner")
        .expect("owner message");
    assert_eq!(owner_message["author_name"], "Owner Local");
    let bob_message = items
        .iter()
        .find(|item| item["author_id"] == "user:bob")
        .expect("bob message");
    assert_eq!(bob_message["author_name"], "bob");
    assert_eq!(
        c.text(
            "SELECT author_name FROM messages WHERE conversation_id = ?1 AND author_id = 'user:usr_local_owner'",
            &conversation_text
        ),
        Some("usr_local_owner".to_owned()),
        "the stored row is not rewritten on read"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn normal_routes_refuse_an_internal_conversation() {
    let c = Scenario::new("refusals");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    assert_eq!(
        c.text(
            "SELECT status FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("closed".to_owned()),
        "an internal conversation starts closed"
    );
    let version: i64 = {
        let conn =
            rusqlite::Connection::open(c.store.harness_path()).expect("opens the file to check");
        conn.query_row(
            "SELECT version FROM conversations WHERE id = ?1",
            [&conversation],
            |row| row.get(0),
        )
        .expect("reads the version")
    };

    let regular = format!(
        "/admin/v1/orgs/{org}/conversations/{conversation}",
        org = org.id
    );

    let message = request(
        &base,
        Method::POST,
        &format!("{regular}/messages"),
        &alice,
        Some(json!({"text": "hello", "client_message_id": "client-internal"})),
    )
    .await;
    assert_eq!(
        message.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        message.text
    );
    assert_eq!(message.json["code"], "conversation_closed");

    let boundary = "internal-refusal-boundary";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"client_message_id\"\r\n\r\nclient-file\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--{boundary}--\r\n"
    );
    let file = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
        .post(format!("{base}{regular}/files"))
        .bearer_auth(&alice)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(file.status(), reqwest::StatusCode::CONFLICT);
    let file_body: Value =
        serde_json::from_str(&file.text().await.expect("file body")).expect("file body is JSON");
    assert_eq!(file_body["code"], "files_not_supported");

    let reopen = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
        .post(format!("{base}{regular}/reopen"))
        .bearer_auth(&alice)
        .header("If-Match", version.to_string())
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(reopen.status(), reqwest::StatusCode::CONFLICT);
    let reopen_body: Value = serde_json::from_str(&reopen.text().await.expect("reopen body"))
        .expect("reopen body is JSON");
    assert_eq!(reopen_body["code"], "conversation_closed");

    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        0,
        "the refused routes wrote nothing"
    );
    assert_eq!(
        c.text(
            "SELECT status FROM conversations WHERE id = ?1",
            &conversation
        ),
        Some("closed".to_owned()),
        "the internal conversation stays closed"
    );

    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "through the internal route"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    assert_eq!(
        c.count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation
        ),
        1,
        "the internal route still carries its own messages"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn internal_read_updated_carries_the_internal_channel_for_the_inbox() {
    let c = Scenario::new("internal-read-channel");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let sent = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "cover my break"})),
    )
    .await;
    assert_eq!(sent.status, reqwest::StatusCode::CREATED, "{}", sent.text);
    let message = sent.json["id"].as_str().expect("message id").to_owned();
    let after = latest_event_seq(&c, org.id);

    let read = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "read"),
        &bob,
        Some(json!({"last_read_message_id": message})),
    )
    .await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);

    let events = c
        .store
        .org_events()
        .list_visible_since(org.id, Some("user:bob"), Some(after), 100)
        .expect("reads the visible events");
    let event = events
        .iter()
        .find(|event| event.kind == poph_store::EVENT_READ_UPDATED)
        .expect("the participant receives the read event");
    assert_eq!(
        event.conversation_id.map(|id| id.to_string()),
        Some(conversation.clone())
    );
    let payload: Value = serde_json::from_str(&event.payload).expect("event payload");
    assert_eq!(payload["conversation_id"], conversation);
    assert_eq!(payload["actor_id"], "user:bob");
    assert_eq!(payload["last_read_message_id"], message);
    assert_eq!(
        payload["channel"], "internal",
        "the internal inbox accepts the event by its channel"
    );
    let _ = disable.send(());
}

#[tokio::test]
async fn internal_messages_and_files_carry_reply_fields_and_contract_errors() {
    let c = Scenario::new("internal-replies");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let conversation = created.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();
    let other = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Other", "participant_ids": []})),
    )
    .await;
    let other_id = other.json["id"].as_str().expect("other id").to_owned();

    let first = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "first"})),
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::CREATED, "{}", first.text);
    assert_eq!(first.json["can_reply"], true);
    assert_eq!(first.json["reply"], Value::Null);
    let first_id = first.json["id"].as_str().expect("first id").to_owned();

    let reply = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &bob,
        Some(json!({"text": "replying", "reply_to_message_id": first_id})),
    )
    .await;
    assert_eq!(reply.status, reqwest::StatusCode::CREATED, "{}", reply.text);
    assert_eq!(reply.json["can_reply"], true);
    assert_eq!(reply.json["reply"]["state"], "linked");
    assert_eq!(reply.json["reply"]["message_id"], first_id);
    assert_eq!(reply.json["reply"]["author"]["kind"], "member");
    assert_eq!(reply.json["reply"]["author"]["id"], "user:alice");
    assert_eq!(reply.json["reply"]["delivery"], Value::Null);

    let boundary = "internal-reply-boundary";
    let png = fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../poph-files/tests/fixtures/avatar-clean.png"),
    )
    .expect("png fixture");
    let mut file_body = Vec::new();
    file_body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"client_message_id\"\r\n\r\nfile-target\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes(),
    );
    file_body.extend_from_slice(&png);
    file_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let file_target = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
        .post(format!(
            "{base}/admin/v1/orgs/{}/internal-conversations/{conversation}/files",
            org.id
        ))
        .bearer_auth(&alice)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(file_body)
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(file_target.status(), reqwest::StatusCode::CREATED);
    let file_target_body: Value =
        serde_json::from_str(&file_target.text().await.expect("body")).expect("json");
    assert_eq!(file_target_body["can_reply"], true);
    let file_target_id = file_target_body["id"]
        .as_str()
        .expect("file target id")
        .to_owned();

    let mut file_reply_body = Vec::new();
    file_reply_body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"client_message_id\"\r\n\r\nfile-reply\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"reply_to_message_id\"\r\n\r\n{file_target_id}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"reply.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes(),
    );
    file_reply_body.extend_from_slice(&png);
    file_reply_body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let file_reply = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
        .post(format!(
            "{base}/admin/v1/orgs/{}/internal-conversations/{conversation}/files",
            org.id
        ))
        .bearer_auth(&bob)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(file_reply_body)
        .send()
        .await
        .expect("HTTP request");
    assert_eq!(file_reply.status(), reqwest::StatusCode::CREATED);
    let file_reply_json: Value =
        serde_json::from_str(&file_reply.text().await.expect("body")).expect("json");
    assert_eq!(file_reply_json["can_reply"], true);
    assert_eq!(file_reply_json["reply"]["state"], "linked");
    assert_eq!(file_reply_json["reply"]["message_id"], file_target_id);
    assert_eq!(file_reply_json["reply"]["author"]["id"], "user:alice");

    let other_message = request(
        &base,
        Method::POST,
        &action_path(org.id, &other_id, "messages"),
        &alice,
        Some(json!({"text": "other"})),
    )
    .await;
    let other_message_id = other_message.json["id"]
        .as_str()
        .expect("other message id")
        .to_owned();
    let not_found = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "x", "reply_to_message_id": other_message_id})),
    )
    .await;
    assert_eq!(
        not_found.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        not_found.text
    );
    assert_eq!(not_found.json["code"], "reply_target_not_found");

    let system_id = c
        .store
        .messages()
        .write(
            org.id,
            poph_store::NewMessage {
                conversation_id: conversation.parse().expect("conversation uuid"),
                direction: poph_store::Direction::Outbound,
                role: poph_store::Role::System,
                origin: poph_store::Origin::Agent,
                author_name: None,
                text: "event".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("system message")
        .id;
    let not_supported = request(
        &base,
        Method::POST,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        Some(json!({"text": "x", "reply_to_message_id": system_id.to_string()})),
    )
    .await;
    assert_eq!(
        not_supported.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        not_supported.text
    );
    assert_eq!(not_supported.json["code"], "reply_not_supported");

    let listed = request(
        &base,
        Method::GET,
        &action_path(org.id, &conversation, "messages"),
        &alice,
        None,
    )
    .await;
    let items = listed.json["items"].as_array().expect("items");
    let system_item = items
        .iter()
        .find(|item| item["id"] == system_id.to_string())
        .expect("system item");
    assert_eq!(system_item["can_reply"], false);
    let reply_item = items
        .iter()
        .find(|item| item["id"] == reply.json["id"])
        .expect("reply item");
    assert_eq!(reply_item["can_reply"], true);
    assert_eq!(reply_item["reply"]["state"], "linked");
    let _ = disable.send(());
}

#[tokio::test]
async fn direct_creation_reuses_the_existing_conversation_in_both_directions() {
    let c = Scenario::new("reuse-direct");
    let org = c.org("a", TENANT_A);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let carol = c.signer.token("carol", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let first = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"title": "Shift", "participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::CREATED, "{}", first.text);
    assert_eq!(first.json["type"], "direct");
    let direct = first.json["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let opposite = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &bob,
        Some(json!({"title": "Other", "participant_ids": ["user:alice"]})),
    )
    .await;
    assert_eq!(
        opposite.status,
        reqwest::StatusCode::CREATED,
        "{}",
        opposite.text
    );
    assert_eq!(opposite.json["id"], direct);
    assert_eq!(opposite.json["title"], "Shift");
    assert_eq!(opposite.json["created_by"], "user:alice");
    assert_eq!(opposite.json["type"], "direct");

    let again = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:alice", "user:bob"]})),
    )
    .await;
    assert_eq!(again.status, reqwest::StatusCode::CREATED, "{}", again.text);
    assert_eq!(again.json["id"], direct);

    let path = conversations_path(org.id);
    let (left, right) = tokio::join!(
        request(
            &base,
            Method::POST,
            &path,
            &alice,
            Some(json!({"participant_ids": ["user:carol"]})),
        ),
        request(
            &base,
            Method::POST,
            &path,
            &carol,
            Some(json!({"participant_ids": ["user:alice"]})),
        ),
    );
    assert_eq!(left.status, reqwest::StatusCode::CREATED, "{}", left.text);
    assert_eq!(right.status, reqwest::StatusCode::CREATED, "{}", right.text);
    assert_eq!(left.json["id"], right.json["id"]);
    assert_ne!(left.json["id"].as_str(), Some(direct.as_str()));

    let group_first = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &alice,
        Some(json!({"participant_ids": ["user:bob", "user:carol"]})),
    )
    .await;
    assert_eq!(
        group_first.status,
        reqwest::StatusCode::CREATED,
        "{}",
        group_first.text
    );
    assert_eq!(group_first.json["type"], "group");
    let group_second = request(
        &base,
        Method::POST,
        &conversations_path(org.id),
        &bob,
        Some(json!({"participant_ids": ["user:alice", "user:carol"]})),
    )
    .await;
    assert_eq!(
        group_second.status,
        reqwest::StatusCode::CREATED,
        "{}",
        group_second.text
    );
    assert_eq!(group_second.json["type"], "group");
    assert_ne!(group_second.json["id"], group_first.json["id"]);

    assert_eq!(
        c.count(
            "SELECT count(*) FROM conversations WHERE org_id = ?1 AND channel = 'internal'",
            &org.id.to_string()
        ),
        4
    );

    let foreign_org = c.org("b", TENANT_B);
    let foreign_alice = c.signer.token("alice", TENANT_B, &["operator"]);
    let foreign = request(
        &base,
        Method::POST,
        &conversations_path(foreign_org.id),
        &foreign_alice,
        Some(json!({"participant_ids": ["user:bob"]})),
    )
    .await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::CREATED,
        "{}",
        foreign.text
    );
    assert_ne!(foreign.json["id"].as_str(), Some(direct.as_str()));

    let listed = request(&base, Method::GET, &conversations_path(org.id), &bob, None).await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.text);
    let direct_count = listed.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["type"] == "direct")
        .count();
    assert_eq!(direct_count, 1);

    let _ = disable.send(());
}
