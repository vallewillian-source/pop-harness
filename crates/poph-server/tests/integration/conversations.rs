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
    Agent, Conversation, Direction, IntegrationOwner, Message, NewAgent, NewConversation,
    NewDepartment, NewMessage, NewOrg, Org, Origin, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, ConversationId, DepartmentId, HarnessConfig, IntegrationId, OrgId};
use rand_core::OsRng;
use reqwest::Client;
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
    clock: Arc<AtomicI64>,
}

#[derive(Clone, Copy)]
enum MessageKind {
    Client,
    Agent,
    Human,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-conversations-{label}-{}-{n}",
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
        let store_clock = Arc::clone(&clock);
        let store = Store::open(&config)
            .expect("opens the database")
            .with_clock(Arc::new(move || {
                store_clock.fetch_add(10, Ordering::SeqCst)
            }));
        Self {
            dir,
            store: Arc::new(store),
            config,
            signer,
            clock,
        }
    }

    fn set_clock(&self, value: i64) {
        self.clock.store(value, Ordering::SeqCst);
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

    fn external(&self, tenant: &str, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, tenant, roles)
    }

    fn agent(&self, org: &Org, slug: &str, name: &str) -> Agent {
        self.store
            .agents()
            .create(
                org.id,
                NewAgent {
                    name: name.to_owned(),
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

    fn message(
        &self,
        org: &Org,
        conversation: &Conversation,
        text: &str,
        kind: MessageKind,
        author_name: Option<&str>,
    ) -> Message {
        let (direction, role, origin) = match kind {
            MessageKind::Client => (Direction::Inbound, Role::User, Origin::Agent),
            MessageKind::Agent => (Direction::Outbound, Role::Assistant, Origin::Agent),
            MessageKind::Human => (Direction::Outbound, Role::Assistant, Origin::Human),
        };
        self.store
            .messages()
            .write(
                org.id,
                NewMessage {
                    conversation_id: conversation.id,
                    direction,
                    role,
                    origin,
                    author_name: author_name.map(str::to_owned),
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the message")
    }

    fn members(&self, org: &Org, department: DepartmentId, actors: &[&str]) {
        let actors: Vec<String> = actors.iter().map(|actor| (*actor).to_owned()).collect();
        self.store
            .department_memberships()
            .replace(org.id, department, &actors)
            .expect("replaces the members");
    }

    fn touch(&self, org: &Org, conversation: &Conversation, when: i64) {
        self.store
            .conversations()
            .touch(org.id, conversation.id, when)
            .expect("touches the conversation");
    }

    fn transfer(&self, org: &Org, conversation: &Conversation) {
        self.store
            .conversations()
            .transfer(org.id, conversation.id, None, None, "{}".to_owned())
            .expect("transfers the conversation");
    }

    fn close(&self, org: &Org, conversation: &Conversation, agent: &Agent) {
        self.store
            .conversations()
            .close_by_agent(org.id, conversation.id, agent.id, "done".to_owned())
            .expect("closes the conversation");
    }

    fn assign(&self, org: &Org, conversation: &Conversation, actor: &str) {
        self.store
            .conversations()
            .assign_audited(
                org.id,
                conversation.id,
                Some(actor.to_owned()),
                "user:manager1".to_owned(),
            )
            .expect("assigns the conversation");
    }

    fn integration(&self, org: &Org, agent: &Agent, kind: &str, status: &str) -> String {
        self.store
            .create_integration(org.id, agent.id, kind.to_owned(), status.to_owned())
            .expect("creates the integration")
            .id
            .to_string()
    }

    fn connect(&self, org: &Org, integration: &str, state: &str) {
        self.store
            .set_integration_connection_state(
                org.id,
                integration.parse().expect("integration id"),
                state,
            )
            .expect("sets the connection state");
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

async fn request(base: &str, path: &str, token: &str) -> Response {
    send(base, reqwest::Method::GET, path, token, None, None).await
}

async fn send(
    base: &str,
    method: reqwest::Method,
    path: &str,
    token: &str,
    body: Option<Value>,
    if_match: Option<&str>,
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
    if let Some(version) = if_match {
        call = call.header("If-Match", version);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn list_path(org: OrgId, query: &str) -> String {
    if query.is_empty() {
        format!("/admin/v1/orgs/{org}/conversations")
    } else {
        format!("/admin/v1/orgs/{org}/conversations?{query}")
    }
}

fn item_of<'a>(response: &'a Response, id: &str) -> &'a Value {
    response.json["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("the conversation {id} is in the page: {}", response.text))
}

fn counts_of(response: &Response) -> &Value {
    &response.json["counts"]
}

fn count(counts: &Value, field: &str) -> u64 {
    counts[field]
        .as_u64()
        .unwrap_or_else(|| panic!("counts.{field} is a number: {counts}"))
}

fn flag(counts: &Value, field: &str) -> bool {
    counts[field]
        .as_bool()
        .unwrap_or_else(|| panic!("counts.{field} is a boolean: {counts}"))
}

fn department_count(response: &Response, department: DepartmentId) -> &Value {
    let id = department.to_string();
    response.json["departments"]
        .as_array()
        .unwrap_or_else(|| panic!("departments: {}", response.text))
        .iter()
        .find(|counts| counts["department_id"].as_str() == Some(id.as_str()))
        .unwrap_or_else(|| panic!("the department {id} has counts: {}", response.text))
}

#[tokio::test]
async fn list_returns_the_preview_of_the_newest_message() {
    let c = Scenario::new("preview");
    let org = c.org("a", TENANT_A);
    let token = c.token(org.id, "console");
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let conversation = c.conversation(&org, agent.id, "5511", "whatsapp", None);
    c.message(
        &org,
        &conversation,
        "the older message",
        MessageKind::Client,
        None,
    );
    let long = format!(
        "**Hello** [there](https://example.test) with `code` {}",
        "x".repeat(220)
    );
    let newest = c.message(&org, &conversation, &long, MessageKind::Agent, None);
    let empty = c.conversation(&org, agent.id, "5522", "whatsapp", None);
    let human_conversation = c.conversation(&org, agent.id, "5533", "whatsapp", None);
    c.message(
        &org,
        &human_conversation,
        "a human answer",
        MessageKind::Human,
        Some("Ana"),
    );
    let client_conversation = c.conversation(&org, agent.id, "5544", "whatsapp", None);
    c.message(
        &org,
        &client_conversation,
        "a client question",
        MessageKind::Client,
        None,
    );
    let (base, disable) = serve(c.state()).await;

    let response = request(&base, &list_path(org.id, ""), &token).await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::OK,
        "{}",
        response.text
    );

    let newest_item = item_of(&response, &conversation.id.to_string());
    let preview = &newest_item["last_message"];
    let expected: String = format!("Hello there with code {}", "x".repeat(220))
        .chars()
        .take(160)
        .collect();
    assert_eq!(preview["text"], expected.as_str());
    assert_eq!(preview["at"], newest.created_at);
    assert_eq!(preview["origin"], "agent");
    assert_eq!(preview["author_name"], "Bia Attendant");

    assert_eq!(
        item_of(&response, &empty.id.to_string())["last_message"],
        Value::Null
    );

    let human_item = item_of(&response, &human_conversation.id.to_string());
    assert_eq!(human_item["last_message"]["origin"], "human");
    assert_eq!(human_item["last_message"]["author_name"], "Ana");

    let client_item = item_of(&response, &client_conversation.id.to_string());
    assert_eq!(client_item["last_message"]["origin"], "client");
    assert_eq!(client_item["last_message"]["author_name"], Value::Null);

    let _ = disable.send(());
}

#[tokio::test]
async fn counts_follow_the_presets_and_the_active_filters() {
    let c = Scenario::new("counts");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let manager = "user:manager1";
    let alice = "user:alice";

    let ai_support = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    let ai_sales = c.conversation(&org, agent.id, "5522", "email", Some(sales.id));
    let queue_support = c.conversation(&org, agent.id, "5533", "whatsapp", Some(support.id));
    let queue_sales = c.conversation(&org, agent.id, "5544", "email", Some(sales.id));
    let mine_support = c.conversation(&org, agent.id, "5555", "whatsapp", Some(support.id));
    let other_support = c.conversation(&org, agent.id, "5566", "whatsapp", Some(support.id));
    let closed_support = c.conversation(&org, agent.id, "5577", "whatsapp", Some(support.id));

    c.store
        .conversations()
        .transfer(org.id, queue_support.id, None, None, "{}".to_owned())
        .expect("transfers the support queue");
    c.store
        .conversations()
        .transfer(org.id, queue_sales.id, None, None, "{}".to_owned())
        .expect("transfers the sales queue");
    c.store
        .conversations()
        .transfer(org.id, mine_support.id, None, None, "{}".to_owned())
        .expect("transfers the assigned one");
    c.store
        .conversations()
        .transfer(org.id, other_support.id, None, None, "{}".to_owned())
        .expect("transfers the other one");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            mine_support.id,
            Some(manager.to_owned()),
            manager.to_owned(),
        )
        .expect("assigns to the manager");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            other_support.id,
            Some(alice.to_owned()),
            manager.to_owned(),
        )
        .expect("assigns to Alice");
    c.store
        .conversations()
        .close_by_agent(org.id, closed_support.id, agent.id, "done".to_owned())
        .expect("closes the conversation");

    c.message(
        &org,
        &ai_support,
        "unread for the manager",
        MessageKind::Client,
        None,
    );
    let read_message = c.message(&org, &ai_sales, "already read", MessageKind::Client, None);
    c.store
        .conversations()
        .mark_read(
            org.id,
            ai_sales.id,
            manager.to_owned(),
            Some(read_message.id),
        )
        .expect("marks the conversation as read");
    c.message(
        &org,
        &queue_support,
        "waiting in support",
        MessageKind::Client,
        None,
    );
    c.message(
        &org,
        &queue_sales,
        "waiting in sales",
        MessageKind::Client,
        None,
    );

    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    for (label, query) in [
        ("all", ""),
        ("queue preset", "queue=true"),
        ("mine preset", "assignee=me"),
        ("ai preset", "status=open&unassigned=true"),
    ] {
        let response = request(&base, &list_path(org.id, query), &token).await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::OK,
            "{label}: {}",
            response.text
        );
        let counts = counts_of(&response);
        assert_eq!(count(counts, "all"), 7, "{label}");
        assert_eq!(count(counts, "queue"), 2, "{label}");
        assert_eq!(count(counts, "mine"), 1, "{label}");
        assert_eq!(count(counts, "ai"), 2, "{label}");
        assert_eq!(count(counts, "unread"), 3, "{label}");
    }

    let by_department = request(
        &base,
        &list_path(org.id, &format!("department={}", sales.id)),
        &token,
    )
    .await;
    let counts = counts_of(&by_department);
    assert_eq!(count(counts, "all"), 2);
    assert_eq!(count(counts, "queue"), 1);
    assert_eq!(count(counts, "mine"), 0);
    assert_eq!(count(counts, "ai"), 1);
    assert_eq!(count(counts, "unread"), 1);

    let by_channel = request(&base, &list_path(org.id, "channel=email"), &token).await;
    let counts = counts_of(&by_channel);
    assert_eq!(count(counts, "all"), 2);
    assert_eq!(count(counts, "queue"), 1);
    assert_eq!(count(counts, "mine"), 0);
    assert_eq!(count(counts, "ai"), 1);
    assert_eq!(count(counts, "unread"), 1);

    let by_search = request(&base, &list_path(org.id, "q=5533"), &token).await;
    let counts = counts_of(&by_search);
    assert_eq!(count(counts, "all"), 1);
    assert_eq!(count(counts, "queue"), 1);
    assert_eq!(count(counts, "mine"), 0);
    assert_eq!(count(counts, "ai"), 0);
    assert_eq!(count(counts, "unread"), 1);

    let by_assignee = request(
        &base,
        &list_path(org.id, &format!("assignee={alice}")),
        &token,
    )
    .await;
    let counts = counts_of(&by_assignee);
    assert_eq!(count(counts, "all"), 1);
    assert_eq!(count(counts, "mine"), 0);

    let _ = disable.send(());
}

#[tokio::test]
async fn department_counts_hide_departments_outside_the_operator_scope() {
    let c = Scenario::new("departments");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");
    let finance = c.department(&org, "Finance");
    let legal = c.department(&org, "Legal");
    let operator = "user:operator1";
    c.members(&org, support.id, &[operator]);

    let support_open = c.conversation(&org, agent.id, "5511", "whatsapp", Some(support.id));
    let support_queue = c.conversation(&org, agent.id, "5522", "whatsapp", Some(support.id));
    let support_closed = c.conversation(&org, agent.id, "5533", "whatsapp", Some(support.id));
    c.conversation(&org, agent.id, "5544", "whatsapp", Some(sales.id));
    let sales_assigned = c.conversation(&org, agent.id, "5555", "whatsapp", Some(sales.id));
    let finance_open = c.conversation(&org, agent.id, "5566", "whatsapp", Some(finance.id));

    c.store
        .conversations()
        .transfer(org.id, support_queue.id, None, None, "{}".to_owned())
        .expect("transfers the support conversation");
    c.store
        .conversations()
        .close_by_agent(org.id, support_closed.id, agent.id, "done".to_owned())
        .expect("closes the conversation");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            sales_assigned.id,
            Some(operator.to_owned()),
            operator.to_owned(),
        )
        .expect("assigns the sales conversation to the operator");

    c.message(
        &org,
        &support_open,
        "unread in support",
        MessageKind::Client,
        None,
    );
    c.message(
        &org,
        &support_queue,
        "unread in the queue",
        MessageKind::Client,
        None,
    );
    c.message(
        &org,
        &finance_open,
        "unread in finance",
        MessageKind::Client,
        None,
    );

    let operator_token = c.signer.token("operator1", TENANT_A, &["operator"]);
    let manager_token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let operator_response = request(
        &base,
        &format!("/admin/v1/orgs/{}/conversations/department-counts", org.id),
        &operator_token,
    )
    .await;
    assert_eq!(
        operator_response.status,
        reqwest::StatusCode::OK,
        "{}",
        operator_response.text
    );
    let departments = operator_response.json["departments"]
        .as_array()
        .expect("departments");
    let ids: Vec<&str> = departments
        .iter()
        .map(|department| department["department_id"].as_str().expect("id"))
        .collect();
    assert!(ids.contains(&support.id.to_string().as_str()));
    assert!(ids.contains(&sales.id.to_string().as_str()));
    assert!(
        !ids.contains(&finance.id.to_string().as_str()),
        "finance is outside the operator scope: {ids:?}"
    );
    assert!(
        !ids.contains(&legal.id.to_string().as_str()),
        "legal is outside the operator scope: {ids:?}"
    );
    let support_count = departments
        .iter()
        .find(|department| department["department_id"] == support.id.to_string())
        .expect("support count");
    assert_eq!(support_count["open"], 2);
    assert_eq!(support_count["unread"], 2);
    assert_eq!(count(support_count, "waiting"), 1);
    assert!(flag(support_count, "activity"));
    let sales_count = departments
        .iter()
        .find(|department| department["department_id"] == sales.id.to_string())
        .expect("sales count");
    assert_eq!(sales_count["open"], 1);
    assert_eq!(sales_count["unread"], 0);
    assert_eq!(count(sales_count, "waiting"), 0);
    assert!(flag(sales_count, "activity"));

    let manager_response = request(
        &base,
        &format!("/admin/v1/orgs/{}/conversations/department-counts", org.id),
        &manager_token,
    )
    .await;
    assert_eq!(
        manager_response.status,
        reqwest::StatusCode::OK,
        "{}",
        manager_response.text
    );
    let departments = manager_response.json["departments"]
        .as_array()
        .expect("departments");
    let ids: Vec<&str> = departments
        .iter()
        .map(|department| department["department_id"].as_str().expect("id"))
        .collect();
    assert!(ids.contains(&support.id.to_string().as_str()));
    assert!(ids.contains(&sales.id.to_string().as_str()));
    assert!(ids.contains(&finance.id.to_string().as_str()));
    let sales_count = departments
        .iter()
        .find(|department| department["department_id"] == sales.id.to_string())
        .expect("sales count");
    assert_eq!(sales_count["open"], 2);
    assert_eq!(count(sales_count, "waiting"), 0);
    assert!(flag(sales_count, "activity"));
    let support_count = department_count(&manager_response, support.id);
    assert_eq!(count(support_count, "waiting"), 1);
    let legal_count = department_count(&manager_response, legal.id);
    assert_eq!(count(legal_count, "open"), 0);
    assert_eq!(count(legal_count, "unread"), 0);
    assert_eq!(count(legal_count, "waiting"), 0);
    assert!(!flag(legal_count, "activity"));

    let _ = disable.send(());
}

#[tokio::test]
async fn department_counts_mark_activity_only_inside_the_last_day() {
    let c = Scenario::new("activity");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let recent = c.department(&org, "Recent");
    let expired = c.department(&org, "Expired");
    let closed = c.department(&org, "Closed");
    let idle = c.department(&org, "Idle");
    let recent_conversation = c.conversation(&org, agent.id, "5511", "whatsapp", Some(recent.id));
    let expired_conversation = c.conversation(&org, agent.id, "5522", "whatsapp", Some(expired.id));
    let closed_conversation = c.conversation(&org, agent.id, "5533", "whatsapp", Some(closed.id));
    c.store
        .conversations()
        .close_by_agent(org.id, closed_conversation.id, agent.id, "done".to_owned())
        .expect("closes the conversation");

    let token = c.token(org.id, "console");
    let (base, disable) = serve(c.state()).await;
    let path = format!("/admin/v1/orgs/{}/conversations/department-counts", org.id);

    c.set_clock(recent_conversation.updated_at + 60_000);
    let response = request(&base, &path, &token).await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::OK,
        "{}",
        response.text
    );
    assert!(flag(department_count(&response, recent.id), "activity"));
    assert!(flag(department_count(&response, expired.id), "activity"));
    assert!(flag(department_count(&response, closed.id), "activity"));
    assert!(!flag(department_count(&response, idle.id), "activity"));
    assert_eq!(count(department_count(&response, expired.id), "waiting"), 0);
    assert_eq!(count(department_count(&response, closed.id), "waiting"), 0);
    assert_eq!(count(department_count(&response, idle.id), "waiting"), 0);

    c.set_clock(expired_conversation.updated_at + 86_400_000);
    let boundary = request(&base, &path, &token).await;
    assert_eq!(
        boundary.status,
        reqwest::StatusCode::OK,
        "{}",
        boundary.text
    );
    assert!(flag(department_count(&boundary, expired.id), "activity"));

    c.set_clock(expired_conversation.updated_at + 86_400_000 + 1);
    let beyond = request(&base, &path, &token).await;
    assert_eq!(beyond.status, reqwest::StatusCode::OK, "{}", beyond.text);
    assert!(!flag(department_count(&beyond, expired.id), "activity"));
    assert_eq!(count(department_count(&beyond, expired.id), "waiting"), 0);

    let _ = disable.send(());
}

#[tokio::test]
async fn department_counts_do_not_wait_on_a_read_open_conversation() {
    let c = Scenario::new("deptread");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let service = c.department(&org, "Service");
    let queue_department = c.department(&org, "Queue");
    let manager = "user:manager1";

    let open_conversation = c.conversation(&org, agent.id, "5511", "whatsapp", Some(service.id));
    c.message(&org, &open_conversation, "hello", MessageKind::Client, None);
    let last = c.message(&org, &open_conversation, "answer", MessageKind::Agent, None);

    let queued = c.conversation(
        &org,
        agent.id,
        "5522",
        "whatsapp",
        Some(queue_department.id),
    );
    c.transfer(&org, &queued);
    c.message(&org, &queued, "waiting", MessageKind::Client, None);

    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the file");
    conn.execute(
        "INSERT INTO conversation_reads
            (conversation_id, actor_id, last_read_message_id, updated_at)
         VALUES (?1, ?2, NULL, ?3)
         ON CONFLICT (conversation_id, actor_id) DO UPDATE
            SET last_read_message_id = NULL, updated_at = excluded.updated_at",
        rusqlite::params![
            open_conversation.id.to_string(),
            manager,
            last.created_at + 60_000
        ],
    )
    .expect("writes the legacy marker");
    drop(conn);

    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;
    let path = format!("/admin/v1/orgs/{}/conversations/department-counts", org.id);

    let legacy = request(&base, &path, &token).await;
    assert_eq!(legacy.status, reqwest::StatusCode::OK, "{}", legacy.text);
    let service_legacy = department_count(&legacy, service.id);
    assert_eq!(count(service_legacy, "open"), 1);
    assert_eq!(count(service_legacy, "unread"), 0);
    assert_eq!(count(service_legacy, "waiting"), 0);
    let queue_legacy = department_count(&legacy, queue_department.id);
    assert_eq!(count(queue_legacy, "waiting"), 1);
    assert_eq!(count(queue_legacy, "unread"), 1);

    c.set_clock(last.created_at + 120_000);
    let again = c.message(&org, &open_conversation, "again", MessageKind::Client, None);

    let unread = request(&base, &path, &token).await;
    assert_eq!(unread.status, reqwest::StatusCode::OK, "{}", unread.text);
    let service_unread = department_count(&unread, service.id);
    assert_eq!(count(service_unread, "unread"), 1);
    assert_eq!(count(service_unread, "waiting"), 0);

    c.store
        .conversations()
        .mark_read(
            org.id,
            open_conversation.id,
            manager.to_owned(),
            Some(again.id),
        )
        .expect("marks the open conversation as read");

    let read = request(&base, &path, &token).await;
    assert_eq!(read.status, reqwest::StatusCode::OK, "{}", read.text);
    let service_read = department_count(&read, service.id);
    assert_eq!(count(service_read, "open"), 1);
    assert_eq!(count(service_read, "unread"), 0);
    assert_eq!(count(service_read, "waiting"), 0);
    let queue_read = department_count(&read, queue_department.id);
    assert_eq!(count(queue_read, "waiting"), 1);

    let _ = disable.send(());
}

fn operation_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/operation")
}

#[tokio::test]
async fn operation_snapshot_reports_queue_ai_team_and_channels() {
    let c = Scenario::new("operation");
    let org = c.org("a", TENANT_A);
    let bia = c.agent(&org, "bia", "Bia Attendant");
    let caio = c.agent(&org, "caio", "Caio Attendant");
    let support = c.department(&org, "Support");
    let sales = c.department(&org, "Sales");

    let oldest = c.conversation(&org, bia.id, "5511", "whatsapp", Some(support.id));
    let second = c.conversation(&org, bia.id, "5522", "whatsapp", Some(support.id));
    let third = c.conversation(&org, bia.id, "5533", "whatsapp", Some(sales.id));
    for (conversation, when) in [(&oldest, 1_000), (&second, 2_000), (&third, 3_000)] {
        c.touch(&org, conversation, when);
        c.transfer(&org, conversation);
    }

    c.conversation(&org, bia.id, "5544", "whatsapp", None);
    c.conversation(&org, bia.id, "5555", "whatsapp", None);
    c.conversation(&org, caio.id, "5566", "whatsapp", None);

    let mine = c.conversation(&org, bia.id, "5577", "whatsapp", Some(support.id));
    let colleague = c.conversation(&org, bia.id, "5588", "whatsapp", Some(support.id));
    c.transfer(&org, &mine);
    c.transfer(&org, &colleague);
    c.assign(&org, &mine, "user:manager1");
    c.assign(&org, &colleague, "user:alice");

    let closed = c.conversation(&org, bia.id, "5599", "whatsapp", Some(support.id));
    c.transfer(&org, &closed);
    c.assign(&org, &closed, "user:manager1");
    c.close(&org, &closed, &bia);

    let whatsapp = c.integration(&org, &bia, "whatsapp", "active");
    c.integration(&org, &bia, "site", "active");
    c.integration(&org, &bia, "email", "archived");
    c.connect(&org, &whatsapp, "connected");

    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;
    let response = request(&base, &operation_path(org.id), &token).await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::OK,
        "{}",
        response.text
    );

    let queue = &response.json["queue"];
    assert_eq!(queue["count"], 3);
    assert_eq!(queue["oldest_waiting_at"], 1_000);
    assert_eq!(queue["department_id"], support.id.to_string());
    assert_eq!(queue["department_name"], "Support");

    let ai = &response.json["ai"];
    assert_eq!(ai["count"], 3);
    let by_agent = ai["by_agent"].as_array().expect("by_agent");
    assert_eq!(by_agent.len(), 2);
    assert_eq!(by_agent[0]["name"], "Bia Attendant");
    assert_eq!(by_agent[0]["count"], 2);
    assert_eq!(by_agent[1]["name"], "Caio Attendant");
    assert_eq!(by_agent[1]["count"], 1);

    let team = &response.json["team"];
    assert_eq!(team["count"], 2);
    assert_eq!(
        team["mine"], 1,
        "a closed conversation assigned to the caller stays out of team.mine"
    );

    let inbox = request(&base, &list_path(org.id, ""), &token).await;
    assert_eq!(inbox.status, reqwest::StatusCode::OK, "{}", inbox.text);
    assert_eq!(
        count(counts_of(&inbox), "mine"),
        1,
        "the inbox counter excludes the closed conversation assigned to the caller"
    );

    let channels = &response.json["channels"];
    assert_eq!(channels["total"], 2);
    assert_eq!(channels["connected"], 2);
    assert_eq!(channels["online"], true);
    let items = channels["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["channel"], "site");
    assert_eq!(items[1]["channel"], "whatsapp");
    assert_eq!(items[1]["connected"], true);
    assert_eq!(items[1]["online"], true);

    assert!(
        response.json["generated_at"].as_i64().unwrap_or(0) > 0,
        "generated_at is a timestamp: {}",
        response.text
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn operation_snapshot_with_an_empty_queue_nulls_the_derived_fields() {
    let c = Scenario::new("operation-empty");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    c.conversation(&org, agent.id, "5511", "whatsapp", None);
    let token = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let response = request(&base, &operation_path(org.id), &token).await;
    assert_eq!(
        response.status,
        reqwest::StatusCode::OK,
        "{}",
        response.text
    );
    assert_eq!(response.json["queue"]["count"], 0);
    assert_eq!(response.json["queue"]["oldest_waiting_at"], Value::Null);
    assert_eq!(response.json["queue"]["department_id"], Value::Null);
    assert_eq!(response.json["queue"]["department_name"], Value::Null);
    assert_eq!(response.json["ai"]["count"], 1);
    assert_eq!(response.json["ai"]["by_agent"][0]["name"], "Bia Attendant");
    assert_eq!(response.json["team"]["count"], 0);
    assert_eq!(response.json["channels"]["total"], 0);
    assert_eq!(response.json["channels"]["connected"], 0);
    assert_eq!(response.json["channels"]["online"], false);
    assert!(
        response.json["channels"]["items"]
            .as_array()
            .expect("items")
            .is_empty()
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn operation_snapshot_is_isolated_per_org_and_answers_404_for_an_unknown_org() {
    let c = Scenario::new("operation-isolation");
    let a = c.org("a", TENANT_A);
    let b = c.org("b", "tenant-b");
    let b_agent = c.agent(&b, "bia", "Bia Attendant");
    let b_department = c.department(&b, "Support");
    let waiting = c.conversation(&b, b_agent.id, "5511", "whatsapp", Some(b_department.id));
    c.transfer(&b, &waiting);

    let token = c.token(a.id, "console");
    let secret = "global-secret-operation";
    let hash = hash_argon2(secret);
    let created = c
        .store
        .tokens()
        .create(None, "global", &hash)
        .expect("creates the global token");
    let global = format!("poph_{}_{secret}", created.id);
    let (base, disable) = serve(c.state()).await;

    let foreign = request(&base, &operation_path(b.id), &token).await;
    assert_eq!(
        foreign.status,
        reqwest::StatusCode::FORBIDDEN,
        "an org token only reads its own org: {}",
        foreign.text
    );
    assert!(
        !foreign.text.contains("5511"),
        "the other org data does not leak: {}",
        foreign.text
    );

    let unknown = OrgId::generate();
    let missing = request(&base, &operation_path(unknown), &global).await;
    assert_eq!(
        missing.status,
        reqwest::StatusCode::NOT_FOUND,
        "an unknown org is 404: {}",
        missing.text
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn conversation_list_and_detail_hide_the_no_assistant_anchor() {
    let c = Scenario::new("anchor-mapping");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "attendant", "Attendant");
    let anchor_integration = c
        .store
        .create_org_integration(
            org.id,
            IntegrationOwner::None,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates the anchor integration");
    let anchor_conversation = c.conversation(
        &org,
        anchor_integration.agent_id,
        "anchor-peer",
        "whatsapp",
        None,
    );
    let assistant_conversation = c.conversation(&org, agent.id, "assistant-peer", "cli", None);
    c.message(
        &org,
        &assistant_conversation,
        "hello",
        MessageKind::Agent,
        None,
    );
    let token = c.token(org.id, "mapping");
    let (base, disable) = serve(c.state()).await;

    let list = request(&base, &list_path(org.id, ""), &token).await;
    assert_eq!(list.status, reqwest::StatusCode::OK, "{}", list.text);
    let anchor_item = item_of(&list, &anchor_conversation.id.to_string());
    assert!(anchor_item["agent_id"].is_null(), "{anchor_item}");
    assert!(anchor_item["agent_name"].is_null(), "{anchor_item}");
    assert!(anchor_item["agent_avatar_version"].is_null());
    assert!(anchor_item["agent_avatar_border_color"].is_null());
    let assistant_item = item_of(&list, &assistant_conversation.id.to_string());
    assert_eq!(assistant_item["agent_id"], agent.id.to_string());
    assert_eq!(assistant_item["agent_name"], "Attendant");

    let detail = request(
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}",
            org.id, anchor_conversation.id
        ),
        &token,
    )
    .await;
    assert_eq!(detail.status, reqwest::StatusCode::OK, "{}", detail.text);
    assert!(detail.json["agent_id"].is_null(), "{}", detail.text);
    assert!(detail.json["agent_name"].is_null(), "{}", detail.text);
    assert!(detail.json["agent_avatar_version"].is_null());
    assert!(detail.json["agent_avatar_border_color"].is_null());

    let assistant_detail = request(
        &base,
        &format!(
            "/admin/v1/orgs/{}/conversations/{}",
            org.id, assistant_conversation.id
        ),
        &token,
    )
    .await;
    assert_eq!(
        assistant_detail.status,
        reqwest::StatusCode::OK,
        "{}",
        assistant_detail.text
    );
    assert_eq!(assistant_detail.json["agent_id"], agent.id.to_string());
    assert_eq!(assistant_detail.json["agent_name"], "Attendant");

    let _ = disable.send(());
}

#[tokio::test]
async fn member_line_conversations_are_private_to_the_owner_and_assignee() {
    let c = Scenario::new("member-privacy");
    let org = c.org("a", TENANT_A);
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
    let make = |peer: &str| {
        c.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: channel.agent_id,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    };
    let owned = make("5511000000001");
    let reassigned = make("5511000000002");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            owned.id,
            Some("user:alice".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the owner");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            reassigned.id,
            Some("user:bob".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("reassigns another operator");
    let support = c.department(&org, "Support");
    c.store
        .department_memberships()
        .replace(org.id, support.id, &["user:dave".to_owned()])
        .expect("adds the department member");
    let alice = c.external(TENANT_A, "alice", &["operator"]);
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let dave = c.external(TENANT_A, "dave", &["operator"]);
    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let org_token = c.token(org.id, "org");
    let (base, disable) = serve(c.state()).await;
    let show = |id: &Conversation| format!("/admin/v1/orgs/{}/conversations/{}", org.id, id.id);

    for token in [&carol, &dave] {
        for conversation in [&owned, &reassigned] {
            let response = request(&base, &show(conversation), token).await;
            assert_eq!(
                response.status,
                reqwest::StatusCode::NOT_FOUND,
                "another operator reads no member-line conversation: {}",
                response.text
            );
        }
    }

    let bob_reassigned = request(&base, &show(&reassigned), &bob).await;
    assert_eq!(
        bob_reassigned.status,
        reqwest::StatusCode::OK,
        "{}",
        bob_reassigned.text
    );
    assert_eq!(bob_reassigned.json["channel_owner_actor_id"], "user:alice");
    let bob_owned = request(&base, &show(&owned), &bob).await;
    assert_eq!(bob_owned.status, reqwest::StatusCode::NOT_FOUND);

    for conversation in [&owned, &reassigned] {
        let response = request(&base, &show(conversation), &alice).await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::OK,
            "the channel owner reads every conversation of the channel: {}",
            response.text
        );
        assert_eq!(response.json["channel_owner_actor_id"], "user:alice");
    }

    for token in [&manager, &org_token] {
        for conversation in [&owned, &reassigned] {
            let response = request(&base, &show(conversation), token).await;
            assert_eq!(
                response.status,
                reqwest::StatusCode::OK,
                "a manager and an org token read every member-line conversation: {}",
                response.text
            );
        }
    }

    let carol_list = request(&base, &list_path(org.id, ""), &carol).await;
    assert_eq!(carol_list.status, reqwest::StatusCode::OK);
    assert!(
        carol_list.json["items"]
            .as_array()
            .expect("items")
            .is_empty()
    );
    assert_eq!(count(counts_of(&carol_list), "all"), 0);
    assert_eq!(count(counts_of(&carol_list), "mine"), 0);

    let dave_list = request(&base, &list_path(org.id, ""), &dave).await;
    assert_eq!(dave_list.status, reqwest::StatusCode::OK);
    assert!(
        dave_list.json["items"]
            .as_array()
            .expect("items")
            .is_empty()
    );
    assert_eq!(count(counts_of(&dave_list), "all"), 0);
    assert_eq!(count(counts_of(&dave_list), "mine"), 0);

    let bob_list = request(&base, &list_path(org.id, ""), &bob).await;
    assert_eq!(bob_list.status, reqwest::StatusCode::OK);
    assert_eq!(bob_list.json["items"].as_array().expect("items").len(), 1);
    item_of(&bob_list, &reassigned.id.to_string());
    assert_eq!(count(counts_of(&bob_list), "all"), 1);
    assert_eq!(count(counts_of(&bob_list), "mine"), 1);

    let alice_list = request(&base, &list_path(org.id, ""), &alice).await;
    assert_eq!(alice_list.status, reqwest::StatusCode::OK);
    assert_eq!(alice_list.json["items"].as_array().expect("items").len(), 2);
    assert_eq!(
        item_of(&alice_list, &reassigned.id.to_string())["channel_owner_actor_id"],
        "user:alice"
    );
    assert_eq!(count(counts_of(&alice_list), "all"), 2);
    assert_eq!(count(counts_of(&alice_list), "mine"), 1);

    for token in [&manager, &org_token] {
        let list = request(&base, &list_path(org.id, ""), token).await;
        assert_eq!(list.status, reqwest::StatusCode::OK);
        assert_eq!(list.json["items"].as_array().expect("items").len(), 2);
        assert_eq!(count(counts_of(&list), "all"), 2);
        assert_eq!(count(counts_of(&list), "mine"), 0);
    }

    let _ = disable.send(());
}

#[tokio::test]
async fn conversation_json_reports_the_member_channel_owner() {
    let c = Scenario::new("member-owner-field");
    let org = c.org("a", TENANT_A);
    let agent = c.agent(&org, "bia", "Bia Attendant");
    let assistant_integration = c.integration(&org, &agent, "whatsapp", "active");
    let assistant_integration: IntegrationId =
        assistant_integration.parse().expect("integration id");
    let assistant_conversation = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: Some(assistant_integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000010".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the assistant conversation");
    let member_channel = c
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
    let member_integration: IntegrationId = member_channel.id.parse().expect("integration id");
    let member_conversation = c
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: member_channel.agent_id,
                integration_id: Some(member_integration),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511000000011".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the member conversation");
    let token = c.token(org.id, "org");
    let (base, disable) = serve(c.state()).await;

    for (conversation, expected) in [
        (&assistant_conversation, Value::Null),
        (&member_conversation, json!("user:alice")),
    ] {
        let detail = request(
            &base,
            &format!(
                "/admin/v1/orgs/{}/conversations/{}",
                org.id, conversation.id
            ),
            &token,
        )
        .await;
        assert_eq!(detail.status, reqwest::StatusCode::OK, "{}", detail.text);
        assert_eq!(detail.json["channel_owner_actor_id"], expected);
    }

    let list = request(&base, &list_path(org.id, ""), &token).await;
    assert_eq!(list.status, reqwest::StatusCode::OK, "{}", list.text);
    assert_eq!(
        item_of(&list, &assistant_conversation.id.to_string())["channel_owner_actor_id"],
        Value::Null
    );
    assert_eq!(
        item_of(&list, &member_conversation.id.to_string())["channel_owner_actor_id"],
        "user:alice"
    );

    let _ = disable.send(());
}

fn audit_count(
    path: &std::path::Path,
    org: OrgId,
    action: &str,
    conversation: ConversationId,
) -> i64 {
    let conn = rusqlite::Connection::open(path).expect("opens database");
    conn.query_row(
        "SELECT COUNT(*) FROM audit_log
          WHERE org_id = ?1 AND action = ?2 AND entity_id = ?3",
        rusqlite::params![org.to_string(), action, conversation.to_string()],
        |row| row.get(0),
    )
    .expect("counts audit rows")
}

fn message_count(path: &std::path::Path, conversation: ConversationId) -> i64 {
    let conn = rusqlite::Connection::open(path).expect("opens database");
    conn.query_row(
        "SELECT COUNT(*) FROM messages WHERE conversation_id = ?1",
        rusqlite::params![conversation.to_string()],
        |row| row.get(0),
    )
    .expect("counts messages")
}

#[tokio::test]
async fn member_line_mutations_are_hidden_from_other_operators() {
    let c = Scenario::new("member-mutations");
    let org = c.org("a", TENANT_A);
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
    let make = |peer: &str| {
        c.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: channel.agent_id,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    };
    let transferred = make("5511000000101");
    let closed = make("5511000000102");
    let support = c.department(&org, "Support");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            transferred.id,
            Some("user:alice".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the owner");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            closed.id,
            Some("user:bob".to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns bob");
    c.message(
        &org,
        &transferred,
        "private customer detail",
        MessageKind::Client,
        None,
    );
    c.message(
        &org,
        &closed,
        "another private detail",
        MessageKind::Client,
        None,
    );
    let alice = c.external(TENANT_A, "alice", &["operator"]);
    let bob = c.external(TENANT_A, "bob", &["operator"]);
    let carol = c.external(TENANT_A, "carol", &["operator"]);
    let manager = c.external(TENANT_A, "manager", &["manager"]);
    let org_token = c.token(org.id, "org");
    let (base, disable) = serve(c.state()).await;
    let action = |conversation: &Conversation, suffix: &str| {
        format!(
            "/admin/v1/orgs/{}/conversations/{}/{suffix}",
            org.id, conversation.id
        )
    };

    let transfer_audits = audit_count(c.store.harness_path(), org.id, "transfer", transferred.id);
    let transfer_messages = message_count(c.store.harness_path(), transferred.id);
    let before_transfer = c
        .store
        .conversations()
        .get(org.id, transferred.id)
        .expect("reads the conversation");
    let blocked_transfer = send(
        &base,
        reqwest::Method::POST,
        &action(&transferred, "transfer"),
        &carol,
        Some(json!({ "reason": "test" })),
        None,
    )
    .await;
    assert_eq!(
        blocked_transfer.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        blocked_transfer.text
    );
    assert_eq!(blocked_transfer.json["code"], "not_found");
    assert!(!blocked_transfer.text.contains("private customer detail"));
    let after_transfer = c
        .store
        .conversations()
        .get(org.id, transferred.id)
        .expect("reads the conversation");
    assert_eq!(after_transfer, before_transfer);
    assert_eq!(
        c.store
            .conversations()
            .assignments(org.id, std::slice::from_ref(&transferred.id))
            .expect("reads assignments")
            .get(&transferred.id)
            .and_then(|assignment| assignment.assignee_id.clone())
            .as_deref(),
        Some("user:alice")
    );
    assert_eq!(
        audit_count(c.store.harness_path(), org.id, "transfer", transferred.id),
        transfer_audits
    );
    assert_eq!(
        message_count(c.store.harness_path(), transferred.id),
        transfer_messages
    );

    let before_close = c
        .store
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    let close_audits = audit_count(c.store.harness_path(), org.id, "close", closed.id);
    let blocked_close = send(
        &base,
        reqwest::Method::POST,
        &action(&closed, "close"),
        &carol,
        None,
        Some(&before_close.version.to_string()),
    )
    .await;
    assert_eq!(
        blocked_close.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        blocked_close.text
    );
    assert_eq!(
        c.store
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation"),
        before_close
    );
    assert_eq!(
        audit_count(c.store.harness_path(), org.id, "close", closed.id),
        close_audits
    );

    for (suffix, body) in [
        ("assign", Some(json!({ "actor_id": "user:carol" }))),
        ("read", Some(json!({}))),
        ("takeover", None),
        ("handback", None),
    ] {
        let response = send(
            &base,
            reqwest::Method::POST,
            &action(&transferred, suffix),
            &carol,
            body,
            None,
        )
        .await;
        assert_eq!(
            response.status,
            reqwest::StatusCode::NOT_FOUND,
            "{suffix}: {}",
            response.text
        );
        assert_eq!(
            c.store
                .conversations()
                .get(org.id, transferred.id)
                .expect("reads the conversation"),
            before_transfer
        );
    }

    let owner_transfer = send(
        &base,
        reqwest::Method::POST,
        &action(&transferred, "transfer"),
        &alice,
        Some(json!({ "reason": "hand to support", "department_id": support.id.to_string() })),
        None,
    )
    .await;
    assert_eq!(
        owner_transfer.status,
        reqwest::StatusCode::OK,
        "{}",
        owner_transfer.text
    );
    assert_eq!(owner_transfer.json["status"], "transferred");
    assert_eq!(
        owner_transfer.json["target_department_id"],
        support.id.to_string()
    );
    assert_eq!(owner_transfer.json["channel_owner_actor_id"], "user:alice");

    let assignee_close = send(
        &base,
        reqwest::Method::POST,
        &action(&closed, "close"),
        &bob,
        None,
        Some(&before_close.version.to_string()),
    )
    .await;
    assert_eq!(
        assignee_close.status,
        reqwest::StatusCode::OK,
        "{}",
        assignee_close.text
    );
    let closed_after = c
        .store
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation");
    let reopen_audits = audit_count(c.store.harness_path(), org.id, "reopen", closed.id);
    let blocked_reopen = send(
        &base,
        reqwest::Method::POST,
        &action(&closed, "reopen"),
        &carol,
        None,
        Some(&closed_after.version.to_string()),
    )
    .await;
    assert_eq!(
        blocked_reopen.status,
        reqwest::StatusCode::NOT_FOUND,
        "{}",
        blocked_reopen.text
    );
    assert_eq!(
        c.store
            .conversations()
            .get(org.id, closed.id)
            .expect("reads the conversation"),
        closed_after
    );
    assert_eq!(
        audit_count(c.store.harness_path(), org.id, "reopen", closed.id),
        reopen_audits
    );
    let owner_reopen = send(
        &base,
        reqwest::Method::POST,
        &action(&closed, "reopen"),
        &alice,
        None,
        Some(&closed_after.version.to_string()),
    )
    .await;
    assert_eq!(
        owner_reopen.status,
        reqwest::StatusCode::OK,
        "{}",
        owner_reopen.text
    );
    assert_eq!(owner_reopen.json["status"], "transferred");
    assert_eq!(owner_reopen.json["assignee_id"], "user:alice");
    let owner_close_version = c
        .store
        .conversations()
        .get(org.id, closed.id)
        .expect("reads the conversation")
        .version;
    let owner_close = send(
        &base,
        reqwest::Method::POST,
        &action(&closed, "close"),
        &alice,
        None,
        Some(&owner_close_version.to_string()),
    )
    .await;
    assert_eq!(
        owner_close.status,
        reqwest::StatusCode::OK,
        "{}",
        owner_close.text
    );

    let assignee_conversation = make("5511000000105");
    let assignee_assign = send(
        &base,
        reqwest::Method::POST,
        &action(&assignee_conversation, "assign"),
        &manager,
        Some(json!({ "actor_id": "user:bob" })),
        None,
    )
    .await;
    assert_eq!(
        assignee_assign.status,
        reqwest::StatusCode::OK,
        "{}",
        assignee_assign.text
    );
    let assignee_transfer = send(
        &base,
        reqwest::Method::POST,
        &action(&assignee_conversation, "transfer"),
        &bob,
        Some(json!({ "reason": "reassigned to support" })),
        None,
    )
    .await;
    assert_eq!(
        assignee_transfer.status,
        reqwest::StatusCode::OK,
        "{}",
        assignee_transfer.text
    );
    assert_eq!(assignee_transfer.json["status"], "transferred");

    let manager_conversation = make("5511000000103");
    let manager_close = send(
        &base,
        reqwest::Method::POST,
        &action(&manager_conversation, "close"),
        &manager,
        None,
        Some(&manager_conversation.version.to_string()),
    )
    .await;
    assert_eq!(
        manager_close.status,
        reqwest::StatusCode::OK,
        "{}",
        manager_close.text
    );
    let token_conversation = make("5511000000104");
    let token_transfer = send(
        &base,
        reqwest::Method::POST,
        &action(&token_conversation, "transfer"),
        &org_token,
        Some(json!({ "reason": "admin transfer" })),
        None,
    )
    .await;
    assert_eq!(
        token_transfer.status,
        reqwest::StatusCode::OK,
        "{}",
        token_transfer.text
    );

    let _ = disable.send(());
}
