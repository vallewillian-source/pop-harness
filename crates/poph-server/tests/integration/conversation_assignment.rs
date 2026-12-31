use std::collections::{BTreeMap, BTreeSet};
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
    Agent, Conversation, ConversationStatus, Direction, IntegrationAgentChange, IntegrationOwner,
    NewAgent, NewConversation, NewDepartment, NewMessage, NewOrg, Org, Origin, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, DepartmentId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";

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
        let dir = std::env::temp_dir().join(format!(
            "poph-assignment-{label}-{}-{n}",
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

    fn token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("secret-{label}");
        let hash = hash_argon2(&secret);
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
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

    fn department(&self, org: &Org, name: &str) -> poph_store::Department {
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
    }

    fn conversation(
        &self,
        org: &Org,
        agent: AgentId,
        peer: &str,
        channel: &str,
        department: Option<DepartmentId>,
    ) -> Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: channel.to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn message(&self, org: &Org, conversation: &Conversation, text: &str) -> poph_types::MessageId {
        self.store
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation.id,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the message")
            .id
    }

    fn events(&self, conversation: &Conversation) -> Vec<(String, String)> {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        let mut statement = conn
            .prepare(
                "SELECT kind, payload FROM org_events
                  WHERE org_id = ?1 AND conversation_id = ?2
                  ORDER BY seq",
            )
            .expect("prepares the query");
        let rows = statement
            .query_map(
                rusqlite::params![conversation.org_id.to_string(), conversation.id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("queries the events");
        rows.map(|row| row.expect("event")).collect()
    }

    fn audit_count(&self, conversation: &Conversation, action: &str) -> i64 {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens the file");
        conn.query_row(
            "SELECT COUNT(*) FROM audit_log
              WHERE entity = 'conversation' AND entity_id = ?1 AND action = ?2",
            rusqlite::params![conversation.id.to_string(), action],
            |row| row.get(0),
        )
        .expect("counts the audit")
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
    Response {
        status,
        json: serde_json::from_str(&text).unwrap_or(Value::Null),
    }
}

fn org_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}")
}

fn assign_path(org: OrgId, conversation: impl std::fmt::Display) -> String {
    format!("{}/conversations/{conversation}/assign", org_path(org))
}

fn transfer_path(org: OrgId, conversation: impl std::fmt::Display) -> String {
    format!("{}/conversations/{conversation}/transfer", org_path(org))
}

fn detail_path(org: OrgId, conversation: impl std::fmt::Display) -> String {
    format!("{}/conversations/{conversation}", org_path(org))
}

fn list_path(org: OrgId, query: &str) -> String {
    format!("{}/conversations?{query}", org_path(org))
}

fn ids(response: &Response) -> BTreeSet<String> {
    response.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

fn actor(subject: &str) -> String {
    format!("user:{subject}")
}

#[tokio::test]
async fn manager_assigns_and_releases_with_assignment_event() {
    let c = Scenario::new("manager");
    let org = c.org("a", TENANT_A);
    let other = c.org("b", TENANT_B);
    let agent = c.agent(&org, "bia");
    let agent_other = c.agent(&other, "caio");
    let department = c.department(&org, "Support");
    let target = c.conversation(&org, agent.id, "5511", "whatsapp", Some(department.id));
    let foreign = c.conversation(&other, agent_other.id, "5522", "whatsapp", None);
    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let assigned = request(
        &base,
        Method::POST,
        &assign_path(org.id, target.id),
        &token,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(
        assigned.status,
        reqwest::StatusCode::OK,
        "{}",
        assigned.json
    );
    assert_eq!(assigned.json["assignee_id"], actor("alice"));
    assert!(assigned.json["assigned_at"].is_i64());

    let events = c.events(&target);
    let changed: Vec<_> = events
        .iter()
        .filter(|(kind, _)| kind == "assignment.changed")
        .collect();
    assert_eq!(changed.len(), 1, "one assignment.changed: {events:?}");
    let payload: Value = serde_json::from_str(&changed[0].1).expect("payload");
    assert_eq!(payload["assignee_id"], actor("alice"));
    assert_eq!(payload["actor_id"], actor("manager1"));
    assert_eq!(c.audit_count(&target, "assign"), 1);

    let released = request(
        &base,
        Method::POST,
        &assign_path(org.id, target.id),
        &token,
        Some(json!({ "actor_id": null })),
    )
    .await;
    assert_eq!(released.status, reqwest::StatusCode::OK);
    assert_eq!(released.json["assignee_id"], Value::Null);
    assert_eq!(released.json["assigned_at"], Value::Null);
    let events = c.events(&target);
    assert_eq!(
        events
            .iter()
            .filter(|(kind, _)| kind == "assignment.changed")
            .count(),
        2
    );
    assert_eq!(c.audit_count(&target, "assign"), 2);

    let org_token = c.token(org.id, "console");
    let by_token = request(
        &base,
        Method::POST,
        &assign_path(org.id, target.id),
        &org_token,
        Some(json!({ "actor_id": actor("bia") })),
    )
    .await;
    assert_eq!(
        by_token.status,
        reqwest::StatusCode::OK,
        "{}",
        by_token.json
    );
    assert_eq!(by_token.json["assignee_id"], actor("bia"));

    let crossed = request(
        &base,
        Method::POST,
        &assign_path(org.id, foreign.id),
        &token,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(
        crossed.status,
        reqwest::StatusCode::NOT_FOUND,
        "a conversation of another org is not found"
    );

    let closed = c
        .store
        .conversations()
        .close_audited(org.id, target.id, 4, actor("manager1"))
        .expect("closes");
    let refused = request(
        &base,
        Method::POST,
        &assign_path(org.id, closed.id),
        &token,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(refused.status, reqwest::StatusCode::CONFLICT);
    assert_eq!(refused.json["code"], "conversation_closed");

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn operator_self_assigns_only_inside_own_department() {
    let c = Scenario::new("operator");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let operator = actor("operator1");
    c.store
        .department_memberships()
        .replace(org.id, support.id, std::slice::from_ref(&operator))
        .expect("adds the member");
    let in_support = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    let in_sales = c.conversation(&org, agent.id, "5522", "whatsapp", Some(sales.id));
    let token = c.signer.token("operator1", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let assigned = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_support.id),
        &token,
        Some(json!({ "actor_id": operator })),
    )
    .await;
    assert_eq!(
        assigned.status,
        reqwest::StatusCode::OK,
        "{}",
        assigned.json
    );
    assert_eq!(assigned.json["assignee_id"], operator);

    let elsewhere = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_sales.id),
        &token,
        Some(json!({ "actor_id": operator })),
    )
    .await;
    assert_eq!(
        elsewhere.status,
        reqwest::StatusCode::NOT_FOUND,
        "a conversation outside the operator departments is invisible"
    );

    let another = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_support.id),
        &token,
        Some(json!({ "actor_id": actor("bia") })),
    )
    .await;
    assert_eq!(another.status, reqwest::StatusCode::FORBIDDEN);
    assert_eq!(another.json["code"], "forbidden");

    let assigned_to_me = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_sales.id),
        &manager,
        Some(json!({ "actor_id": operator })),
    )
    .await;
    assert_eq!(assigned_to_me.status, reqwest::StatusCode::OK);
    let released = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_sales.id),
        &token,
        Some(json!({ "actor_id": null })),
    )
    .await;
    assert_eq!(released.status, reqwest::StatusCode::OK);
    assert_eq!(released.json["assignee_id"], Value::Null);

    let assigned_to_another = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_support.id),
        &manager,
        Some(json!({ "actor_id": actor("bia") })),
    )
    .await;
    assert_eq!(assigned_to_another.status, reqwest::StatusCode::OK);
    let stolen = request(
        &base,
        Method::POST,
        &assign_path(org.id, in_support.id),
        &token,
        Some(json!({ "actor_id": null })),
    )
    .await;
    assert_eq!(stolen.status, reqwest::StatusCode::FORBIDDEN);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn operator_list_and_detail_follow_department_visibility() {
    let c = Scenario::new("visibility");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let operator = actor("operator1");
    c.store
        .department_memberships()
        .replace(org.id, support.id, std::slice::from_ref(&operator))
        .expect("adds the member");
    let mine = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    let hidden = c.conversation(&org, agent.id, "5522", "whatsapp", Some(sales.id));
    let assigned = c.conversation(&org, agent.id, "5533", "whatsapp", Some(sales.id));
    let no_department = c.conversation(&org, agent.id, "5544", "whatsapp", None);
    c.store
        .conversations()
        .assign_audited(
            org.id,
            assigned.id,
            Some(operator.clone()),
            actor("manager1"),
        )
        .expect("assigns to the operator");
    let token = c.signer.token("operator1", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    let listed = request(&base, Method::GET, &list_path(org.id, ""), &token, None).await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.json);
    assert_eq!(
        ids(&listed),
        BTreeSet::from([
            mine.id.to_string(),
            assigned.id.to_string(),
            no_department.id.to_string(),
        ])
    );

    let detail = request(
        &base,
        Method::GET,
        &format!("{}/conversations/{}", org_path(org.id), mine.id),
        &token,
        None,
    )
    .await;
    assert_eq!(detail.status, reqwest::StatusCode::OK);

    let without_department = request(
        &base,
        Method::GET,
        &format!("{}/conversations/{}", org_path(org.id), no_department.id),
        &token,
        None,
    )
    .await;
    assert_eq!(
        without_department.status,
        reqwest::StatusCode::OK,
        "a conversation without a department stays in the shared inbox"
    );

    let outside = request(
        &base,
        Method::GET,
        &format!("{}/conversations/{}", org_path(org.id), hidden.id),
        &token,
        None,
    )
    .await;
    assert_eq!(
        outside.status,
        reqwest::StatusCode::NOT_FOUND,
        "operator sees no conversation of a department they do not belong to"
    );

    let assigned_detail = request(
        &base,
        Method::GET,
        &format!("{}/conversations/{}", org_path(org.id), assigned.id),
        &token,
        None,
    )
    .await;
    assert_eq!(assigned_detail.status, reqwest::StatusCode::OK);

    let scoped = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("department={}", sales.id)),
        &token,
        None,
    )
    .await;
    assert_eq!(ids(&scoped), BTreeSet::from([assigned.id.to_string()]));

    let all = request(&base, Method::GET, &list_path(org.id, ""), &manager, None).await;
    assert_eq!(all.json["items"].as_array().expect("items").len(), 4);

    let reads = request(&base, Method::GET, &list_path(org.id, ""), &viewer, None).await;
    assert_eq!(reads.status, reqwest::StatusCode::OK);
    assert_eq!(reads.json["items"].as_array().expect("items").len(), 4);

    let denied = request(
        &base,
        Method::POST,
        &assign_path(org.id, mine.id),
        &viewer,
        Some(json!({ "actor_id": null })),
    )
    .await;
    assert_eq!(denied.status, reqwest::StatusCode::FORBIDDEN);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn listing_filters_assignee_state_department_channel_search_unread_and_queue() {
    let c = Scenario::new("filters");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let manager = actor("manager1");
    let alice = actor("alice");

    let open_support = c.conversation(&org, agent.id, "551100", "whatsapp", Some(support.id));
    let open_site = c.conversation(&org, agent.id, "551200", "email", Some(sales.id));
    let transferred_free = c.conversation(&org, agent.id, "551300", "whatsapp", Some(support.id));
    let assigned_alice = c.conversation(&org, agent.id, "559900", "whatsapp", Some(support.id));
    let queue = c.conversation(&org, agent.id, "551500", "whatsapp", Some(support.id));
    let assigned_manager = c.conversation(&org, agent.id, "551600", "whatsapp", Some(support.id));

    c.store
        .conversations()
        .transfer(org.id, transferred_free.id, None, None, "{}".to_owned())
        .expect("transfers");
    c.store
        .conversations()
        .transfer(org.id, queue.id, None, None, "{}".to_owned())
        .expect("transfers");
    c.store
        .conversations()
        .transfer(org.id, assigned_manager.id, None, None, "{}".to_owned())
        .expect("transfers");
    for (conversation, assignee) in [
        (&assigned_alice, Some(alice.clone())),
        (&assigned_manager, Some(manager.clone())),
    ] {
        c.store
            .conversations()
            .assign_audited(org.id, conversation.id, assignee, manager.clone())
            .expect("assigns");
    }

    let read = c.message(&org, &open_support, "unread for nobody");
    c.store
        .conversations()
        .mark_read(org.id, open_support.id, manager.clone(), Some(read))
        .expect("marks read");
    c.message(&org, &open_site, "waiting for the manager");

    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let by_assignee = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("assignee={alice}")),
        &token,
        None,
    )
    .await;
    assert_eq!(
        by_assignee.status,
        reqwest::StatusCode::OK,
        "{}",
        by_assignee.json
    );
    assert_eq!(
        ids(&by_assignee),
        BTreeSet::from([assigned_alice.id.to_string()])
    );

    let by_me = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&by_me),
        BTreeSet::from([assigned_manager.id.to_string()])
    );

    let unassigned = request(
        &base,
        Method::GET,
        &list_path(org.id, "unassigned=true"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&unassigned),
        BTreeSet::from([
            open_support.id.to_string(),
            open_site.id.to_string(),
            transferred_free.id.to_string(),
            queue.id.to_string(),
        ])
    );

    let by_department = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("department={}", sales.id)),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&by_department),
        BTreeSet::from([open_site.id.to_string()])
    );

    let by_channel = request(
        &base,
        Method::GET,
        &list_path(org.id, "channel=email"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids(&by_channel), BTreeSet::from([open_site.id.to_string()]));

    let by_status = request(
        &base,
        Method::GET,
        &list_path(org.id, "status=transferred"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&by_status),
        BTreeSet::from([
            transferred_free.id.to_string(),
            queue.id.to_string(),
            assigned_manager.id.to_string(),
        ])
    );

    let by_search = request(
        &base,
        Method::GET,
        &list_path(org.id, "q=5513"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&by_search),
        BTreeSet::from([transferred_free.id.to_string()])
    );

    let unread = request(
        &base,
        Method::GET,
        &list_path(org.id, "unread=true"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids(&unread), BTreeSet::from([open_site.id.to_string()]));

    let in_queue = request(
        &base,
        Method::GET,
        &list_path(org.id, "queue=true"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&in_queue),
        BTreeSet::from([transferred_free.id.to_string(), queue.id.to_string()])
    );

    let first = request(
        &base,
        Method::GET,
        &list_path(org.id, "limit=2"),
        &token,
        None,
    )
    .await;
    assert_eq!(first.status, reqwest::StatusCode::OK);
    let cursor = first.json["next_cursor"]
        .as_str()
        .expect("next page")
        .to_owned();
    let second = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("limit=2&cursor={cursor}")),
        &token,
        None,
    )
    .await;
    let first_ids = ids(&first);
    let second_ids = ids(&second);
    assert!(!second_ids.is_empty());
    assert!(first_ids.is_disjoint(&second_ids));

    let contradiction = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("assignee={alice}&unassigned=true")),
        &token,
        None,
    )
    .await;
    assert_eq!(contradiction.status, reqwest::StatusCode::BAD_REQUEST);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn closed_assigned_conversation_leaves_assignee_listing_and_mine_count() {
    let c = Scenario::new("closed-mine");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let manager = actor("manager1");
    let alice = actor("alice");

    let open_assigned = c.conversation(&org, agent.id, "557701", "whatsapp", None);
    let transferred_assigned = c.conversation(&org, agent.id, "557702", "whatsapp", None);
    let closed_assigned = c.conversation(&org, agent.id, "557703", "whatsapp", None);

    c.store
        .conversations()
        .assign_audited(
            org.id,
            open_assigned.id,
            Some(alice.clone()),
            manager.clone(),
        )
        .expect("assigns the open conversation");
    c.store
        .conversations()
        .transfer(org.id, transferred_assigned.id, None, None, "{}".to_owned())
        .expect("transfers");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            transferred_assigned.id,
            Some(alice.clone()),
            manager.clone(),
        )
        .expect("assigns the transferred conversation");
    let assigned = c
        .store
        .conversations()
        .assign_audited(
            org.id,
            closed_assigned.id,
            Some(alice.clone()),
            manager.clone(),
        )
        .expect("assigns the conversation that will close");
    c.message(&org, &closed_assigned, "history before closing");
    let closed = c
        .store
        .conversations()
        .change_status(
            org.id,
            closed_assigned.id,
            assigned.version,
            ConversationStatus::Closed,
            None,
        )
        .expect("closes the assigned conversation");
    assert_eq!(closed.status, ConversationStatus::Closed);

    let token = c.signer.token("alice", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;
    let live = BTreeSet::from([
        open_assigned.id.to_string(),
        transferred_assigned.id.to_string(),
    ]);

    let by_me = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me"),
        &token,
        None,
    )
    .await;
    assert_eq!(by_me.status, reqwest::StatusCode::OK, "{}", by_me.json);
    assert_eq!(
        ids(&by_me),
        live,
        "assignee=me excludes the closed conversation"
    );
    assert_eq!(
        by_me.json["counts"]["mine"], 2,
        "counts.mine excludes closed"
    );

    let by_alice = request(
        &base,
        Method::GET,
        &list_path(org.id, &format!("assignee={alice}")),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&by_alice),
        live,
        "an explicit assignee excludes closed too"
    );
    assert_eq!(by_alice.json["counts"]["mine"], 2);

    let mine_open = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me&status=open"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&mine_open),
        BTreeSet::from([open_assigned.id.to_string()])
    );

    let mine_transferred = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me&status=transferred"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&mine_transferred),
        BTreeSet::from([transferred_assigned.id.to_string()])
    );

    let mine_closed = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me&status=closed"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        mine_closed.status,
        reqwest::StatusCode::OK,
        "{}",
        mine_closed.json
    );
    assert!(
        ids(&mine_closed).is_empty(),
        "assignee always excludes closed, even with an explicit status=closed"
    );
    assert_eq!(mine_closed.json["counts"]["mine"], 2);

    let mine_search = request(
        &base,
        Method::GET,
        &list_path(org.id, "assignee=me&q=557703"),
        &token,
        None,
    )
    .await;
    assert!(
        ids(&mine_search).is_empty(),
        "search inside mine does not bring the closed conversation back"
    );

    let history = request(
        &base,
        Method::GET,
        &list_path(org.id, "status=closed"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids(&history),
        BTreeSet::from([closed_assigned.id.to_string()]),
        "the closed conversation stays in the history without an assignee filter"
    );
    assert_eq!(history.json["counts"]["mine"], 2);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn members_list_and_put_replace_the_department_composition() {
    let c = Scenario::new("members");
    let org = c.org("a", TENANT_A);
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let operator = c.signer.token("operator1", TENANT_A, &["operator"]);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    let changed = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &manager,
        Some(json!({ "actor_ids": [actor("bia"), actor("alice"), actor("alice")] })),
    )
    .await;
    assert_eq!(changed.status, reqwest::StatusCode::OK, "{}", changed.json);
    assert_eq!(changed.json["department_id"], support.id.to_string());
    assert_eq!(
        changed.json["actor_ids"],
        json!([actor("alice"), actor("bia")]),
        "ids are trimmed, sorted and deduplicated"
    );

    let listed = request(
        &base,
        Method::GET,
        &format!("{}/members", org_path(org.id)),
        &manager,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK, "{}", listed.json);
    let items = listed.json["items"].as_array().expect("items");
    assert_eq!(items.len(), 2, "one item per department: {items:?}");
    let support_item = items
        .iter()
        .find(|item| item["department_id"] == support.id.to_string())
        .expect("support listed");
    assert_eq!(
        support_item["actor_ids"],
        json!([actor("alice"), actor("bia")])
    );
    let sales_item = items
        .iter()
        .find(|item| item["department_id"] == sales.id.to_string())
        .expect("sales listed");
    assert_eq!(sales_item["actor_ids"], json!([]));

    let replaced = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &manager,
        Some(json!({ "actor_ids": [actor("alice")] })),
    )
    .await;
    assert_eq!(replaced.json["actor_ids"], json!([actor("alice")]));

    let again = request(
        &base,
        Method::GET,
        &format!("{}/members", org_path(org.id)),
        &manager,
        None,
    )
    .await;
    let support_item = again.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["department_id"] == support.id.to_string())
        .expect("support listed");
    assert_eq!(support_item["actor_ids"], json!([actor("alice")]));

    let operator_denied = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &operator,
        Some(json!({ "actor_ids": [actor("operator1")] })),
    )
    .await;
    assert_eq!(operator_denied.status, reqwest::StatusCode::FORBIDDEN);

    let viewer_denied = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &viewer,
        Some(json!({ "actor_ids": [actor("viewer1")] })),
    )
    .await;
    assert_eq!(viewer_denied.status, reqwest::StatusCode::FORBIDDEN);

    let missing = request(
        &base,
        Method::PUT,
        &format!(
            "{}/departments/{}/members",
            org_path(org.id),
            DepartmentId::generate()
        ),
        &manager,
        Some(json!({ "actor_ids": [actor("alice")] })),
    )
    .await;
    assert_eq!(missing.status, reqwest::StatusCode::NOT_FOUND);

    let invalid = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &manager,
        Some(json!({ "actor_ids": ["  "] })),
    )
    .await;
    assert_eq!(invalid.status, reqwest::StatusCode::BAD_REQUEST);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn agent_transfer_clears_the_assignee_and_publishes_the_change() {
    let c = Scenario::new("transfer");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let target = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let assigned = request(
        &base,
        Method::POST,
        &assign_path(org.id, target.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(assigned.status, reqwest::StatusCode::OK);

    c.store
        .conversations()
        .transfer(
            org.id,
            target.id,
            Some(support.id),
            None,
            "{\"reason\":\"agent handoff\"}".to_owned(),
        )
        .expect("transfers back to the queue");

    let assignments = c
        .store
        .conversations()
        .assignments(org.id, std::slice::from_ref(&target.id))
        .expect("reads the assignment");
    let assignment = assignments.get(&target.id).expect("assignment row");
    assert_eq!(assignment.assignee_id, None, "the queue has no assignee");
    assert_eq!(assignment.assigned_at, None);

    let changed: Vec<_> = c
        .events(&target)
        .into_iter()
        .filter(|(kind, _)| kind == "assignment.changed")
        .collect();
    assert_eq!(changed.len(), 2, "assign and clear: {changed:?}");
    let payload: Value = serde_json::from_str(&changed[1].1).expect("payload");
    assert_eq!(payload["assignee_id"], Value::Null);

    drop(disable);
}

#[tokio::test]
async fn operator_transfers_company_conversation_from_another_department() {
    let c = Scenario::new("operator-transfer");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let billing = c.department(&org, "Billing");
    let ana = actor("ana");
    let bruno = actor("bruno");
    c.store
        .department_memberships()
        .replace(org.id, support.id, std::slice::from_ref(&ana))
        .expect("adds Ana to Support");
    c.store
        .department_memberships()
        .replace(org.id, sales.id, std::slice::from_ref(&bruno))
        .expect("adds Bruno to Sales");
    let target = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    c.message(&org, &target, "the history stays");
    let ana_token = c.signer.token("ana", TENANT_A, &["operator"]);
    let bruno_token = c.signer.token("bruno", TENANT_A, &["operator"]);
    let manager_token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let hidden = request(
        &base,
        Method::GET,
        &detail_path(org.id, target.id),
        &bruno_token,
        None,
    )
    .await;
    assert_eq!(hidden.status, reqwest::StatusCode::NOT_FOUND);
    let listed = request(
        &base,
        Method::GET,
        &list_path(org.id, ""),
        &bruno_token,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::OK);
    assert!(ids(&listed).is_empty());

    let pulled = request(
        &base,
        Method::POST,
        &transfer_path(org.id, target.id),
        &bruno_token,
        Some(json!({
            "department_id": sales.id.to_string(),
            "reason": "pull from another department",
            "expected_version": target.version,
        })),
    )
    .await;
    assert_eq!(pulled.status, reqwest::StatusCode::OK, "{}", pulled.json);
    assert_eq!(pulled.json["status"], "transferred");
    assert_eq!(pulled.json["target_department_id"], sales.id.to_string());
    assert_eq!(pulled.json["assignee_id"], Value::Null);
    assert_eq!(pulled.json["version"], target.version + 1);
    assert_eq!(
        c.store
            .messages()
            .count_rows(org.id, target.id)
            .expect("counts the messages"),
        1
    );

    let visible_to_bruno = request(
        &base,
        Method::GET,
        &detail_path(org.id, target.id),
        &bruno_token,
        None,
    )
    .await;
    assert_eq!(visible_to_bruno.status, reqwest::StatusCode::OK);
    let hidden_from_ana = request(
        &base,
        Method::GET,
        &detail_path(org.id, target.id),
        &ana_token,
        None,
    )
    .await;
    assert_eq!(hidden_from_ana.status, reqwest::StatusCode::NOT_FOUND);
    let manager_sees = request(
        &base,
        Method::GET,
        &detail_path(org.id, target.id),
        &manager_token,
        None,
    )
    .await;
    assert_eq!(manager_sees.status, reqwest::StatusCode::OK);

    let moved_anywhere = request(
        &base,
        Method::POST,
        &transfer_path(org.id, target.id),
        &bruno_token,
        Some(json!({
            "department_id": billing.id.to_string(),
            "reason": "any department",
            "expected_version": target.version + 1,
        })),
    )
    .await;
    assert_eq!(
        moved_anywhere.status,
        reqwest::StatusCode::OK,
        "{}",
        moved_anywhere.json
    );
    assert_eq!(
        moved_anywhere.json["target_department_id"],
        billing.id.to_string()
    );
    assert_eq!(moved_anywhere.json["version"], target.version + 2);

    drop(disable);
}

#[tokio::test]
async fn line_owner_change_keeps_the_personal_conversation_with_the_previous_owner() {
    let c = Scenario::new("line-owner-personal");
    let org = c.org("a", TENANT_A);
    let channel = c
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::Member("user:ana".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the member line");
    let integration: poph_types::IntegrationId = channel.id.parse().expect("integration id");
    let personal = c.conversation(&org, channel.agent_id, "5511", "whatsapp", None);
    let connection = rusqlite::Connection::open(c.store.harness_path()).expect("opens the db");
    connection
        .execute(
            "UPDATE conversations
                SET integration_id = ?2, personal_owner_id = 'user:ana',
                    status = 'transferred', assignee_id = 'user:ana', assigned_at = ?3
              WHERE id = ?1",
            rusqlite::params![
                personal.id.to_string(),
                integration.to_string(),
                1_700_000_000_i64
            ],
        )
        .expect("turns the conversation personal");
    drop(connection);
    let before = c
        .store
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    let ana_token = c.signer.token("ana", TENANT_A, &["operator"]);
    let bruno_token = c.signer.token("bruno", TENANT_A, &["operator"]);
    let manager_token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let org_token = c.token(org.id, "admin");
    let (base, disable) = serve(c.state()).await;

    let visible_before = request(
        &base,
        Method::GET,
        &detail_path(org.id, personal.id),
        &ana_token,
        None,
    )
    .await;
    assert_eq!(visible_before.status, reqwest::StatusCode::OK);
    assert_eq!(visible_before.json["personal"], true);

    c.store
        .change_integration_agent(
            org.id,
            integration,
            IntegrationAgentChange {
                target: None,
                owner_target: Some(IntegrationOwner::Member("user:bruno".to_owned())),
                department: None,
                expected_version: channel.version,
                require_disconnected: false,
                status: None,
                configuration: None,
                secrets: None,
                actor_kind: "admin_token",
                actor_id: "token-1",
            },
        )
        .expect("changes the line owner");

    let after = c
        .store
        .conversations()
        .get(org.id, personal.id)
        .expect("reads the personal conversation");
    assert_eq!(after, before);
    assert_eq!(after.personal_owner_id.as_deref(), Some("user:ana"));
    let assignment = c
        .store
        .conversations()
        .assignments(org.id, std::slice::from_ref(&personal.id))
        .expect("reads the assignment")
        .remove(&personal.id)
        .expect("assignment");
    assert_eq!(assignment.assignee_id.as_deref(), Some("user:ana"));

    let ana_sees = request(
        &base,
        Method::GET,
        &detail_path(org.id, personal.id),
        &ana_token,
        None,
    )
    .await;
    assert_eq!(ana_sees.status, reqwest::StatusCode::OK);
    for (label, token) in [
        ("bruno", &bruno_token),
        ("manager", &manager_token),
        ("org token", &org_token),
    ] {
        let hidden = request(
            &base,
            Method::GET,
            &detail_path(org.id, personal.id),
            token,
            None,
        )
        .await;
        assert_eq!(
            hidden.status,
            reqwest::StatusCode::NOT_FOUND,
            "{label} does not receive the previous owner's personal conversation"
        );
    }

    drop(disable);
}
