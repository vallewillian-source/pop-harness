use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, Uri};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use poph_server::ServerState;
use poph_server::push_service::{PushService, PushSettings};
use poph_store::{
    Agent, Conversation, IntegrationOwner, NewAgent, NewConversation, NewDepartment,
    NewInboxItemWithMessage, NewOrg, NewPushSubscription, Org, Store,
};
use poph_types::Sensitive;
use poph_types::{DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::aead;
use ring::agreement;
use ring::hkdf;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Value, json};

const VAPID_PRIVATE: &str = "IQ9Ur0ykXoHS9gzfYX0aBjy9lvdrjx_PFUXmie9YRcY";
const VAPID_PUBLIC: &str =
    "BMjQIp55pdbU8pfCBKyXcZjlmER_mXt5LqNrN1hrXbdBS5EnhIbMu3Au-RV53iIpztzNXkGI56BFB1udQ8Bq_H4";
const CUSTOMER_TEXT: &str = "the customer wrote a private detail";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "poph-push-{label}-{}-{}",
            std::process::id(),
            OrgId::generate()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("data")).expect("data folder");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("data");
        config.validate().expect("valid configuration");
        let store = Store::open(&config).expect("opens the database");
        Self {
            dir,
            store: Arc::new(store),
            config,
        }
    }

    fn state(&self) -> ServerState {
        ServerState::new(Arc::clone(&self.store), self.config.clone()).expect("server state")
    }

    fn push_state(&self) -> ServerState {
        let mut state = self.state();
        let service = PushService::new(PushSettings {
            private_key: Sensitive::new(VAPID_PRIVATE.to_owned()),
            public_key: VAPID_PUBLIC.to_owned(),
            subject: "mailto:push@example.test".to_owned(),
            ttl_seconds: 60,
        })
        .expect("push service");
        state.push = Some(Arc::new(service));
        state
    }

    fn org(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: String::new(),
            })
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

    fn department(&self, org: &Org, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org.id,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn conversation(&self, org: &Org, agent: &Agent, department: DepartmentId) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: None,
                    channel: "whatsapp".to_owned(),
                    external_peer: Some("5511999999999".to_owned()),
                    target_department: Some(department),
                },
            )
            .expect("creates the conversation")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn serve(state: ServerState) -> String {
    let app = poph_server::router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    address
}

#[derive(Clone)]
struct Capture {
    requests: Arc<Mutex<Vec<Captured>>>,
}

#[derive(Debug, Clone)]
struct Captured {
    path: String,
    authorization: Option<String>,
    encoding: Option<String>,
    ttl: Option<String>,
    body: Vec<u8>,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

async fn record(
    State(capture): State<Capture>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    capture.requests.lock().expect("capture").push(Captured {
        path: uri.path().to_owned(),
        authorization: headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        encoding: headers
            .get("content-encoding")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        ttl: headers
            .get("ttl")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned),
        body: body.to_vec(),
    });
    StatusCode::CREATED
}

async fn push_server() -> (String, Capture) {
    let capture = Capture::default();
    let app = Router::new()
        .route("/push/{id}", axum::routing::post(record))
        .with_state(capture.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("push port");
    let address = format!("http://{}", listener.local_addr().expect("push address"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (address, capture)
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

struct Subscriber {
    private: Option<agreement::EphemeralPrivateKey>,
    p256dh: String,
    auth: Vec<u8>,
}

impl Subscriber {
    fn new() -> Self {
        let random = SystemRandom::new();
        let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &random)
            .expect("subscriber key");
        let public = private.compute_public_key().expect("subscriber public key");
        let mut auth = vec![0u8; 16];
        random.fill(&mut auth).expect("auth secret");
        Self {
            private: Some(private),
            p256dh: URL_SAFE_NO_PAD.encode(public.as_ref()),
            auth,
        }
    }

    fn body(&self, endpoint: &str) -> Value {
        json!({
            "endpoint": endpoint,
            "keys": {
                "p256dh": self.p256dh,
                "auth": URL_SAFE_NO_PAD.encode(&self.auth),
            }
        })
    }

    fn decrypt(&mut self, captured: &Captured) -> Value {
        let body = &captured.body;
        assert!(body.len() > 86, "encrypted body too short");
        let salt = &body[..16];
        let key_id_length = usize::from(body[20]);
        assert_eq!(key_id_length, 65, "server ephemeral key length");
        let server_public = &body[21..21 + key_id_length];
        let ciphertext = &body[21 + key_id_length..];
        let private = self.private.take().expect("subscriber private key");
        let shared = agreement::agree_ephemeral(
            private,
            &agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, server_public),
            |material| material.to_vec(),
        )
        .expect("shared secret");
        let peer = URL_SAFE_NO_PAD.decode(&self.p256dh).expect("p256dh");
        let ikm = derive(
            &self.auth,
            &shared,
            &[&b"WebPush: info\0"[..], &peer, server_public],
            32,
        );
        let cek = derive(salt, &ikm, &[&b"Content-Encoding: aes128gcm\0"[..]], 16);
        let nonce = derive(salt, &ikm, &[&b"Content-Encoding: nonce\0"[..]], 12);
        let mut nonce_bytes = [0u8; 12];
        nonce_bytes.copy_from_slice(&nonce);
        let key = aead::LessSafeKey::new(
            aead::UnboundKey::new(&aead::AES_128_GCM, &cek).expect("AES key"),
        );
        let mut record = ciphertext.to_vec();
        let plaintext = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce_bytes),
                aead::Aad::empty(),
                &mut record,
            )
            .expect("decrypts");
        assert_eq!(plaintext.last(), Some(&2), "last-record delimiter");
        serde_json::from_slice(&plaintext[..plaintext.len() - 1]).expect("notification JSON")
    }
}

struct KeyLength(usize);

impl hkdf::KeyType for KeyLength {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(salt: &[u8], secret: &[u8], info: &[&[u8]], length: usize) -> Vec<u8> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    let okm = prk.expand(info, KeyLength(length)).expect("hkdf expand");
    let mut output = vec![0u8; length];
    okm.fill(&mut output).expect("hkdf fill");
    output
}

fn endpoint(base: &str, id: &str) -> String {
    format!("{base}/push/{id}")
}

#[tokio::test]
async fn key_and_subscription_lifecycle_follow_the_actor() {
    let c = Scenario::new("lifecycle");
    let org = c.org("lifecycle");
    let (token_a, _actor_a) = c.token(org.id, "ana");
    let (token_b, _actor_b) = c.token(org.id, "bia");
    let (push_base, capture) = push_server().await;
    let base = serve(c.push_state()).await;
    let subscriber = Subscriber::new();
    let endpoint_a = endpoint(&push_base, "a");

    let key = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/push/key", org.id),
        &token_a,
        None,
    )
    .await;
    assert_eq!(key.status, reqwest::StatusCode::OK, "{}", key.text);
    assert_eq!(key.json["enabled"], true);
    assert_eq!(key.json["public_key"], VAPID_PUBLIC);

    let created = request(
        &base,
        Method::POST,
        &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
        &token_a,
        Some(subscriber.body(&endpoint_a)),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.text
    );
    let id = created.json["id"]
        .as_str()
        .expect("subscription id")
        .to_owned();
    assert_eq!(created.json["endpoint"], endpoint_a);

    let repeated = request(
        &base,
        Method::POST,
        &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
        &token_a,
        Some(subscriber.body(&endpoint_a)),
    )
    .await;
    assert_eq!(repeated.status, reqwest::StatusCode::CREATED);
    assert_eq!(
        repeated.json["id"], id,
        "repeating the endpoint keeps the row"
    );

    let foreign = request(
        &base,
        Method::DELETE,
        &format!("/admin/v1/orgs/{}/push/subscriptions/{id}", org.id),
        &token_b,
        None,
    )
    .await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        foreign.text
    );

    let removed = request(
        &base,
        Method::DELETE,
        &format!("/admin/v1/orgs/{}/push/subscriptions/{id}", org.id),
        &token_a,
        None,
    )
    .await;
    assert_eq!(removed.status, reqwest::StatusCode::NO_CONTENT);
    assert!(capture.requests.lock().expect("capture").is_empty());
}

#[tokio::test]
async fn push_is_off_without_vapid_keys() {
    let c = Scenario::new("disabled");
    let org = c.org("disabled");
    let (token, _) = c.token(org.id, "ana");
    let base = serve(c.state()).await;
    let subscriber = Subscriber::new();

    let key = request(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/push/key", org.id),
        &token,
        None,
    )
    .await;
    assert_eq!(key.status, reqwest::StatusCode::OK);
    assert_eq!(key.json["enabled"], false);
    assert_eq!(key.json["public_key"], Value::Null);

    let created = request(
        &base,
        Method::POST,
        &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
        &token,
        Some(subscriber.body("https://push.example.test/1")),
    )
    .await;
    assert_eq!(created.status, reqwest::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(created.json["code"], "push_disabled");
}

#[tokio::test]
async fn message_and_assignment_reach_only_the_visible_subscribers() {
    let c = Scenario::new("delivery");
    let org = c.org("delivery");
    let (token_a, actor_a) = c.token(org.id, "ana");
    let (token_b, actor_b) = c.token(org.id, "bia");
    let department = c.department(&org, "Support");
    let agent = c.agent(&org, "support");
    let conversation = c.conversation(&org, &agent, department);
    c.store
        .conversations()
        .assign_audited(
            org.id,
            conversation.id,
            Some(actor_a.clone()),
            "user:admin".to_owned(),
        )
        .expect("assigns Ana");
    let (push_base, capture) = push_server().await;
    let state = c.push_state();
    let service = state.push.clone().expect("push service");
    let base = serve(state).await;

    let mut subscriber_a = Subscriber::new();
    let mut subscriber_b = Subscriber::new();
    let endpoint_a = endpoint(&push_base, "a");
    let endpoint_b = endpoint(&push_base, "b");
    for (token, subscriber, endpoint) in [
        (&token_a, &subscriber_a, &endpoint_a),
        (&token_b, &subscriber_b, &endpoint_b),
    ] {
        let response = request(
            &base,
            Method::POST,
            &format!("/admin/v1/orgs/{}/push/subscriptions", org.id),
            token,
            Some(subscriber.body(endpoint)),
        )
        .await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::CREATED,
            "{}",
            response.text
        );
    }

    let cursor = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("cursor");
    c.store
        .inbox()
        .receive_with_message(
            org.id,
            NewInboxItemWithMessage {
                integration_id: IntegrationId::generate(),
                external_id: "external-1".to_owned(),
                event_json: "{}".to_owned(),
                conversation_id: conversation.id,
                message_id: MessageId::generate(),
                text: CUSTOMER_TEXT.to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("inbound message");

    let report = service
        .process_pending(&c.store, cursor, 200)
        .await
        .expect("dispatch");
    assert_eq!(report.failed, 0, "delivery failures: {report:?}");
    assert_eq!(
        report.delivered, 1,
        "only the assignee sees the conversation"
    );

    let delivered = {
        let captured = capture.requests.lock().expect("capture");
        assert_eq!(captured.len(), 1, "one push for one visible subscriber");
        captured[0].clone()
    };
    assert_eq!(delivered.path, "/push/a");
    assert_eq!(delivered.encoding.as_deref(), Some("aes128gcm"));
    assert_eq!(delivered.ttl.as_deref(), Some("60"));
    let authorization = delivered.authorization.clone().expect("VAPID header");
    assert!(authorization.starts_with("vapid t="), "{}", authorization);
    assert!(authorization.contains(&format!("k={VAPID_PUBLIC}")));

    let notification = subscriber_a.decrypt(&delivered);
    assert_eq!(notification["kind"], "message.created");
    assert_eq!(notification["channel"], "whatsapp");
    assert_eq!(notification["department"], "Support");
    assert_eq!(notification["conversation_id"], conversation.id.to_string());
    assert_eq!(
        notification["url"],
        format!("/orgs/{}/inbox/{}", org.id, conversation.id)
    );
    let body = notification["body"].as_str().expect("body");
    assert!(body.contains("Support"), "{body}");
    assert!(body.contains("WhatsApp"), "{body}");
    let encoded = serde_json::to_string(&notification).expect("serializes");
    assert!(
        !encoded.contains(CUSTOMER_TEXT),
        "the message text leaked: {encoded}"
    );
    assert!(
        !encoded.contains("5511999999999"),
        "the client leaked: {encoded}"
    );

    let cursor = report.cursor;
    c.store
        .conversations()
        .assign_audited(
            org.id,
            conversation.id,
            Some(actor_b),
            "user:admin".to_owned(),
        )
        .expect("assigns Bia");
    let report = service
        .process_pending(&c.store, cursor, 200)
        .await
        .expect("dispatch assignment");
    assert_eq!(report.failed, 0);
    assert_eq!(report.delivered, 1, "the new assignee receives the push");

    let delivered = {
        let captured = capture.requests.lock().expect("capture");
        assert_eq!(captured.len(), 2);
        captured[1].clone()
    };
    let notification = subscriber_b.decrypt(&delivered);
    assert_eq!(notification["kind"], "assignment.changed");
    assert_eq!(notification["channel"], "whatsapp");
    assert_eq!(notification["department"], "Support");
    assert_eq!(
        notification["url"],
        format!("/orgs/{}/inbox/{}", org.id, conversation.id)
    );
}

#[tokio::test]
async fn member_line_push_targets_the_owner_and_assignee_without_department_prefix() {
    let c = Scenario::new("member-line");
    let org = c.org("member-line");
    let channel = c
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member-owned channel");
    let integration: IntegrationId = channel.id.parse().expect("integration id");
    let conversation = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: channel.agent_id,
                integration_id: Some(integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999999999".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            conversation.id,
            Some("user:bob".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns another operator");
    let (push_base, capture) = push_server().await;
    let state = c.push_state();
    let service = state.push.clone().expect("push service");
    let mut subscriber_alice = Subscriber::new();
    let mut subscriber_bob = Subscriber::new();
    let subscriber_carol = Subscriber::new();

    let endpoint_alice = endpoint(&push_base, "alice");
    let endpoint_bob = endpoint(&push_base, "bob");
    let endpoint_carol = endpoint(&push_base, "carol");
    for (actor, subscriber, subscriber_endpoint) in [
        ("user:alice", &subscriber_alice, &endpoint_alice),
        ("user:bob", &subscriber_bob, &endpoint_bob),
        ("user:carol", &subscriber_carol, &endpoint_carol),
    ] {
        c.store
            .push_subscriptions()
            .register(
                org.id,
                actor,
                NewPushSubscription {
                    endpoint: subscriber_endpoint.clone(),
                    p256dh: subscriber.p256dh.clone(),
                    auth: URL_SAFE_NO_PAD.encode(&subscriber.auth),
                },
            )
            .expect("registers the subscription");
    }
    let cursor = c
        .store
        .push_subscriptions()
        .latest_event_seq()
        .expect("cursor");
    c.store
        .inbox()
        .receive_with_message(
            org.id,
            NewInboxItemWithMessage {
                integration_id: integration,
                external_id: "external-member-1".to_owned(),
                event_json: "{}".to_owned(),
                conversation_id: conversation.id,
                message_id: MessageId::generate(),
                text: CUSTOMER_TEXT.to_owned(),
                attachments_json: "[]".to_owned(),
            },
        )
        .expect("inbound message");

    let report = service
        .process_pending(&c.store, cursor, 200)
        .await
        .expect("dispatch");
    assert_eq!(report.failed, 0, "delivery failures: {report:?}");
    assert_eq!(
        report.delivered, 2,
        "only the channel owner and the assignee receive the push"
    );
    let delivered = capture.requests.lock().expect("capture").clone();
    assert_eq!(delivered.len(), 2);
    let mut paths: Vec<String> = delivered.iter().map(|item| item.path.clone()).collect();
    paths.sort();
    assert_eq!(paths, ["/push/alice", "/push/bob"]);
    for item in &delivered {
        let subscriber = if item.path == "/push/alice" {
            &mut subscriber_alice
        } else {
            &mut subscriber_bob
        };
        let notification = subscriber.decrypt(item);
        assert_eq!(notification["kind"], "message.created");
        assert_eq!(notification["channel"], "whatsapp");
        assert_eq!(notification["department"], Value::Null);
        assert_eq!(notification["conversation_id"], conversation.id.to_string());
        assert_eq!(notification["body"], "WhatsApp");
        let body = notification["body"].as_str().expect("body");
        assert!(!body.contains("No department"), "{body}");
        let encoded = serde_json::to_string(&notification).expect("serializes");
        assert!(
            !encoded.contains(CUSTOMER_TEXT),
            "the message text leaked: {encoded}"
        );
    }
}
