use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    Agent, Conversation, ConversationStatus, Direction, IntegrationOwner, NewAgent,
    NewConversation, NewDepartment, NewMessage, NewOrg, Org, Origin, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{AgentId, ConversationId, HarnessConfig, IntegrationId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method};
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
            "poph-conversas-element-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("dados")).expect("data folder");
        let signer = Signer::new("key-1");
        let jwks = dir.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        let mut config = HarnessConfig::default();
        config.data.directory = dir.join("dados");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = ExternalAuthConfig {
            issuer: ISSUER.to_owned(),
            audience: AUDIENCE.to_owned(),
            jwks_file: Some(jwks),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("manager".to_owned(), AuthLevel::Write),
                ("admin".to_owned(), AuthLevel::Admin),
                ("owner".to_owned(), AuthLevel::Admin),
            ]),
            ..ExternalAuthConfig::default()
        };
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

    fn org_with_tenant(&self, slug: &str) -> Org {
        self.store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: format!("Org {slug}"),
                    slug: slug.to_owned(),
                    config_json: String::new(),
                },
                Some(TENANT.to_owned()),
            )
            .expect("creates the org")
    }

    fn external(&self, subject: &str, roles: &[&str]) -> String {
        self.signer.token(subject, TENANT, roles)
    }

    fn token(&self, org: OrgId, label: &str) -> String {
        let secret = format!("segredo-{label}");
        let salt = SaltString::generate(&mut OsRng);
        let hash = Argon2::default()
            .hash_password(secret.as_bytes(), &salt)
            .expect("hash argon2")
            .to_string();
        let created = self
            .store
            .tokens()
            .create(Some(org), label, &hash)
            .expect("creates the token");
        format!("poph_{}_{secret}", created.id)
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

async fn request(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    if_match: Option<&str>,
) -> Response {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut call = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(etag) = if_match {
        call = call.header("If-Match", etag);
    }
    let response = call.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    Response { status, json, text }
}

fn conversation_for_client(c: &Scenario, org: &Org, agent: AgentId, peer: &str) -> Conversation {
    c.store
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

fn items_of(response: &Response) -> Vec<Value> {
    assert_eq!(response.status, StatusCode::OK, "{}", response.text);
    response.json["items"]
        .as_array()
        .cloned()
        .expect("list items")
}

fn ids_of(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|v| v["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn list_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/conversations")
}

#[tokio::test]
async fn client_and_status_filters_stay_inside_org() {
    let c = Scenario::new("filtros");
    let a = c.org("a");
    let b = c.org("b");
    let token_a = c.token(a.id, "a");
    let agent_a = c.agent(&a, "bia", "Bia");
    let agent_b = c.agent(&b, "leo", "Leo");
    let c1 = conversation_for_client(&c, &a, agent_a.id, "5511");
    let c2 = conversation_for_client(&c, &a, agent_a.id, "5511");
    let c3 = conversation_for_client(&c, &a, agent_a.id, "5522");
    let d1 = conversation_for_client(&c, &b, agent_b.id, "5511");
    c.store
        .conversations()
        .transfer(a.id, c2.id, None, None, "{}".to_owned())
        .expect("transfere c2");
    c.store
        .conversations()
        .change_status(a.id, c3.id, 1, ConversationStatus::Closed, None)
        .expect("fecha c3");
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(a.id);

    let by_client = request(
        &base,
        Method::GET,
        &format!("{list_url}?external_peer=5511"),
        &token_a,
        None,
    )
    .await;
    let items = items_of(&by_client);
    assert_eq!(
        ids_of(&items),
        vec![c1.id.to_string(), c2.id.to_string()],
        "only the two conversations of the customer, in org A"
    );
    assert!(
        !ids_of(&items).contains(&d1.id.to_string()),
        "the conversation of the same customer in org B does not appear"
    );

    let transferred = request(
        &base,
        Method::GET,
        &format!("{list_url}?status=transferred"),
        &token_a,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&transferred)), vec![c2.id.to_string()]);

    let both = request(
        &base,
        Method::GET,
        &format!("{list_url}?external_peer=5511&status=open"),
        &token_a,
        None,
    )
    .await;
    assert_eq!(
        ids_of(&items_of(&both)),
        vec![c1.id.to_string()],
        "customer and status together"
    );

    let closed = request(
        &base,
        Method::GET,
        &format!("{list_url}?status=closed"),
        &token_a,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&closed)), vec![c3.id.to_string()]);

    let none_found = request(
        &base,
        Method::GET,
        &format!("{list_url}?external_peer=9999"),
        &token_a,
        None,
    )
    .await;
    assert!(items_of(&none_found).is_empty());

    let _ = disable.send(());
}

#[tokio::test]
async fn sort_recent_orders_by_activity_and_paginates_with_cursor() {
    let c = Scenario::new("recente");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let agent = c.agent(&org, "bia", "Bia");
    let c1 = conversation_for_client(&c, &org, agent.id, "5511");
    let c2 = conversation_for_client(&c, &org, agent.id, "5522");
    let c3 = conversation_for_client(&c, &org, agent.id, "5533");
    c.store
        .conversations()
        .touch(org.id, c1.id, 9_000_000)
        .expect("toca c1");
    c.store
        .conversations()
        .touch(org.id, c3.id, 9_000_000)
        .expect("toca c3");
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);

    let ordered = request(
        &base,
        Method::GET,
        &format!("{list_url}?sort=recent"),
        &token,
        None,
    )
    .await;
    assert_eq!(ordered.status, StatusCode::OK, "{}", ordered.text);
    assert_eq!(
        ids_of(&items_of(&ordered)),
        vec![c3.id.to_string(), c1.id.to_string(), c2.id.to_string()]
    );
    assert!(
        ordered.json["next_cursor"].is_null(),
        "sort=recent does not use a cursor: next_cursor comes null"
    );

    let two = request(
        &base,
        Method::GET,
        &format!("{list_url}?sort=recent&limit=2"),
        &token,
        None,
    )
    .await;
    assert_eq!(
        ids_of(&items_of(&two)),
        vec![c3.id.to_string(), c1.id.to_string()]
    );
    let cursor = two.json["next_cursor"]
        .as_str()
        .expect("limit=2 with three rows leaves one page behind")
        .to_owned();
    let rest = request(
        &base,
        Method::GET,
        &format!("{list_url}?sort=recent&limit=2&cursor={cursor}"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&rest)), vec![c2.id.to_string()]);
    assert!(rest.json["next_cursor"].is_null());

    let empty_cursor = request(
        &base,
        Method::GET,
        &format!("{list_url}?sort=recent&cursor="),
        &token,
        None,
    )
    .await;
    assert_eq!(empty_cursor.status, StatusCode::OK, "{}", empty_cursor.text);

    let by_client = request(
        &base,
        Method::GET,
        &format!("{list_url}?sort=recent&external_peer=5522"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&by_client)), vec![c2.id.to_string()]);

    let _ = disable.send(());
}

#[tokio::test]
async fn sort_recent_rejects_invalid_cursor_and_out_of_range_limit_with_400() {
    let c = Scenario::new("recente-400");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let agent = c.agent(&org, "bia", "Bia");
    let conversation = conversation_for_client(&c, &org, agent.id, "5511");
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);

    for raw in [conversation.id.to_string(), "not-a-valid-cursor".to_owned()] {
        let with_cursor = request(
            &base,
            Method::GET,
            &format!("{list_url}?sort=recent&cursor={raw}"),
            &token,
            None,
        )
        .await;
        assert_eq!(
            with_cursor.status,
            StatusCode::BAD_REQUEST,
            "an invalid cursor with sort=recent is refused, not ignored: {}",
            with_cursor.text
        );
    }

    for limit in ["0", "201"] {
        let outside = request(
            &base,
            Method::GET,
            &format!("{list_url}?sort=recent&limit={limit}"),
            &token,
            None,
        )
        .await;
        assert_eq!(
            outside.status,
            StatusCode::BAD_REQUEST,
            "limit={limit} with sort=recent: {}",
            outside.text
        );
    }

    let _ = disable.send(());
}

#[tokio::test]
async fn invalid_filter_value_returns_400_without_echoing_value() {
    let c = Scenario::new("invalidos");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);
    const ODD_VALUE: &str = "xyzzy-valor-estranho";

    for query in [
        format!("{list_url}?status={ODD_VALUE}"),
        format!("{list_url}?external_peer=%20%20"),
        format!("{list_url}?external_peer="),
        format!("{list_url}?sort={ODD_VALUE}"),
        format!("{list_url}?sort=recent&limit=0"),
    ] {
        let response = request(&base, Method::GET, &query, &token, None).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{query}: {}",
            response.text
        );
        assert!(
            !response.text.contains(ODD_VALUE),
            "the received value does not come back in the error message: {}",
            response.text
        );
    }

    let _ = disable.send(());
}

#[tokio::test]
async fn without_sort_list_follows_id_with_cursor_and_adjusted_limit() {
    let c = Scenario::new("without-sort");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let agent = c.agent(&org, "bia", "Bia");
    let ids: Vec<String> = (0..5)
        .map(|n| {
            conversation_for_client(&c, &org, agent.id, &format!("55{n}"))
                .id
                .to_string()
        })
        .collect();
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);

    let first = request(
        &base,
        Method::GET,
        &format!("{list_url}?limit=2"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&first)), ids[..2]);
    let cursor = first.json["next_cursor"]
        .as_str()
        .expect("a full page brings next_cursor")
        .to_owned();
    assert_eq!(cursor, ids[1], "the cursor is the last id of the page");

    let second = request(
        &base,
        Method::GET,
        &format!("{list_url}?limit=2&cursor={cursor}"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&second)), ids[2..4]);

    let last = request(
        &base,
        Method::GET,
        &format!("{list_url}?limit=2&cursor={}", ids[3]),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&last)), ids[4..5]);
    assert!(last.json["next_cursor"].is_null());

    let large = request(
        &base,
        Method::GET,
        &format!("{list_url}?limit=500"),
        &token,
        None,
    )
    .await;
    assert_eq!(items_of(&large).len(), 5);

    let by_client = request(
        &base,
        Method::GET,
        &format!("{list_url}?external_peer=550&limit=1"),
        &token,
        None,
    )
    .await;
    assert_eq!(ids_of(&items_of(&by_client)), ids[..1]);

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
    channel: &str,
    peer: &str,
) -> Conversation {
    c.store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id,
                integration_id,
                channel: channel.to_owned(),
                external_peer: Some(peer.to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation")
}

fn assign_to(c: &Scenario, org: OrgId, conversation: ConversationId, actor: &str) {
    c.store
        .conversations()
        .assign_audited(
            org,
            conversation,
            Some(actor.to_owned()),
            "user:manager".to_owned(),
        )
        .expect("assigns the conversation");
}

fn set_personal_owner(c: &Scenario, conversation: ConversationId, owner: &str) {
    let conn = rusqlite::Connection::open(c.store.harness_path()).expect("opens the database");
    conn.execute_batch("PRAGMA busy_timeout = 5000;")
        .expect("sets the busy timeout");
    conn.execute(
        "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
        rusqlite::params![owner, conversation.to_string()],
    )
    .expect("sets the personal owner");
}

fn write_message(
    c: &Scenario,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
    direction: Direction,
    role: Role,
    origin: Origin,
) {
    c.store
        .messages()
        .write(
            org,
            NewMessage {
                conversation_id: conversation,
                direction,
                role,
                origin,
                author_name: None,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
            },
        )
        .expect("writes the message");
}

fn listed_ids(response: &Response) -> BTreeSet<String> {
    items_of(response)
        .iter()
        .map(|item| item["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn id_set(ids: &[ConversationId]) -> BTreeSet<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn count_of(response: &Response, field: &str) -> u64 {
    response.json["counts"][field]
        .as_u64()
        .unwrap_or_else(|| panic!("counts.{field} in {}", response.text))
}

#[tokio::test]
async fn line_filter_splits_list_and_counts_by_actor() {
    let c = Scenario::new("line");
    let org = c.org_with_tenant("a");
    let agent = c.agent(&org, "seller", "Seller");
    let (company_ai_line, _) = integration_on(&c, &org, IntegrationOwner::Agent(agent.id));
    let (company_none_line, anchor) = integration_on(&c, &org, IntegrationOwner::None);
    let (personal_a_line, _) =
        integration_on(&c, &org, IntegrationOwner::Member("user:alice".to_owned()));
    let (personal_b_line, _) =
        integration_on(&c, &org, IntegrationOwner::Member("user:bob".to_owned()));

    let company_ai = conversation_on(
        &c,
        &org,
        agent.id,
        Some(company_ai_line),
        "whatsapp",
        "5501",
    );
    let company_none = conversation_on(
        &c,
        &org,
        anchor,
        Some(company_none_line),
        "whatsapp",
        "5502",
    );
    let company_without_line = conversation_on(&c, &org, agent.id, None, "whatsapp", "5503");
    let personal_a = conversation_on(&c, &org, anchor, Some(personal_a_line), "whatsapp", "5504");
    let personal_a2 = conversation_on(&c, &org, anchor, Some(personal_a_line), "whatsapp", "5505");
    let personal_b = conversation_on(&c, &org, anchor, Some(personal_b_line), "whatsapp", "5506");
    let personal_b_carol =
        conversation_on(&c, &org, anchor, Some(personal_b_line), "whatsapp", "5507");
    let personal_b_queue =
        conversation_on(&c, &org, anchor, Some(personal_b_line), "whatsapp", "5508");
    let _internal = conversation_on(&c, &org, agent.id, None, "internal", "5509");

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
    c.store
        .department_memberships()
        .replace(
            org.id,
            department.id,
            &["user:alice".to_owned(), "user:carol".to_owned()],
        )
        .expect("adds the operators to the department");

    assign_to(&c, org.id, company_ai.id, "user:manager");
    assign_to(&c, org.id, personal_a.id, "user:bob");
    assign_to(&c, org.id, personal_a2.id, "user:manager");
    assign_to(&c, org.id, personal_b.id, "user:alice");
    assign_to(&c, org.id, personal_b_carol.id, "user:carol");

    c.store
        .conversations()
        .transfer(
            org.id,
            company_none.id,
            Some(department.id),
            None,
            "{}".to_owned(),
        )
        .expect("transfers the company conversation to the queue");
    c.store
        .conversations()
        .transfer(
            org.id,
            personal_b_queue.id,
            Some(department.id),
            None,
            "{}".to_owned(),
        )
        .expect("transfers the personal conversation to the queue");
    set_personal_owner(&c, personal_a.id, "user:alice");
    set_personal_owner(&c, personal_a2.id, "user:alice");
    set_personal_owner(&c, personal_b.id, "user:alice");
    set_personal_owner(&c, personal_b_carol.id, "user:carol");

    write_message(
        &c,
        org.id,
        company_ai.id,
        "hello from the customer",
        Direction::Inbound,
        Role::User,
        Origin::Agent,
    );
    write_message(
        &c,
        org.id,
        company_ai.id,
        "from the phone",
        Direction::Outbound,
        Role::Assistant,
        Origin::Device,
    );
    write_message(
        &c,
        org.id,
        personal_a.id,
        "hello from the customer",
        Direction::Inbound,
        Role::User,
        Origin::Agent,
    );

    let alice = c.external("alice", &["operator"]);
    let bob = c.external("bob", &["operator"]);
    let carol = c.external("carol", &["operator"]);
    let manager = c.external("manager", &["manager"]);
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);

    let company = id_set(&[company_ai.id, company_none.id, company_without_line.id]);
    let company_with_null_owner = id_set(&[
        company_ai.id,
        company_none.id,
        company_without_line.id,
        personal_b_queue.id,
    ]);

    let bob_company = id_set(&[company_ai.id, company_without_line.id, personal_b_queue.id]);
    for (label, token, expected) in [
        ("alice", &alice, company.clone()),
        ("carol", &carol, company.clone()),
        ("manager", &manager, company_with_null_owner.clone()),
        ("bob", &bob, bob_company),
    ] {
        let response = request(
            &base,
            Method::GET,
            &format!("{list_url}?line=company"),
            token,
            None,
        )
        .await;
        assert_eq!(
            listed_ids(&response),
            expected,
            "line=company for {label}: {}",
            response.text
        );
        if label == "manager" || label == "bob" {
            let item = items_of(&response)
                .into_iter()
                .find(|item| item["id"] == personal_b_queue.id.to_string())
                .expect("the null-owner row is classified as company");
            assert_eq!(
                item["personal"], false,
                "a NULL personal owner is a company conversation"
            );
        }
    }

    let absent_manager = request(&base, Method::GET, &list_url, &manager, None).await;
    assert_eq!(
        listed_ids(&absent_manager),
        company_with_null_owner,
        "{}",
        absent_manager.text
    );
    assert_eq!(count_of(&absent_manager, "all"), 4);
    assert_eq!(count_of(&absent_manager, "queue"), 2);
    assert_eq!(count_of(&absent_manager, "mine"), 1);
    assert_eq!(count_of(&absent_manager, "unread"), 1);

    let absent_alice = request(&base, Method::GET, &list_url, &alice, None).await;
    assert_eq!(
        listed_ids(&absent_alice),
        id_set(&[
            company_ai.id,
            company_none.id,
            company_without_line.id,
            personal_a.id,
            personal_a2.id,
            personal_b.id,
        ]),
        "operator A absent line: {}",
        absent_alice.text
    );

    let absent_carol = request(&base, Method::GET, &list_url, &carol, None).await;
    assert_eq!(
        listed_ids(&absent_carol),
        id_set(&[
            company_ai.id,
            company_none.id,
            company_without_line.id,
            personal_b_carol.id,
        ]),
        "operator C absent line: {}",
        absent_carol.text
    );

    let personal_alice = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        listed_ids(&personal_alice),
        id_set(&[personal_a.id, personal_a2.id, personal_b.id]),
        "operator A personal line: {}",
        personal_alice.text
    );

    let personal_carol = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal"),
        &carol,
        None,
    )
    .await;
    assert_eq!(
        listed_ids(&personal_carol),
        id_set(&[personal_b_carol.id]),
        "operator C personal line: {}",
        personal_carol.text
    );

    let personal_manager = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal"),
        &manager,
        None,
    )
    .await;
    assert!(
        listed_ids(&personal_manager).is_empty(),
        "manager personal line: {}",
        personal_manager.text
    );
    assert_eq!(count_of(&personal_manager, "all"), 0);
    assert_eq!(count_of(&personal_manager, "queue"), 0);
    assert_eq!(count_of(&personal_manager, "mine"), 0);
    assert_eq!(count_of(&personal_manager, "unread"), 0);

    let personal_bob = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal"),
        &bob,
        None,
    )
    .await;
    assert!(
        listed_ids(&personal_bob).is_empty(),
        "the NULL-owner row on the line is company, not personal: {}",
        personal_bob.text
    );

    let mine_alice = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal&line_owner=me"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        listed_ids(&mine_alice),
        id_set(&[personal_a.id, personal_a2.id, personal_b.id]),
        "operator A personal mine: {}",
        mine_alice.text
    );

    let mine_carol = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal&line_owner=me"),
        &carol,
        None,
    )
    .await;
    assert_eq!(
        listed_ids(&mine_carol),
        id_set(&[personal_b_carol.id]),
        "operator C personal mine: {}",
        mine_carol.text
    );

    let mine_bob = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal&line_owner=me"),
        &bob,
        None,
    )
    .await;
    assert!(
        listed_ids(&mine_bob).is_empty(),
        "line_owner=me excludes the NULL-owner company row: {}",
        mine_bob.text
    );

    let mine_manager = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=personal&line_owner=me"),
        &manager,
        None,
    )
    .await;
    assert!(
        listed_ids(&mine_manager).is_empty(),
        "manager personal mine: {}",
        mine_manager.text
    );
    assert_eq!(count_of(&mine_manager, "all"), 0);
    assert_eq!(count_of(&mine_manager, "mine"), 0);
    assert_eq!(count_of(&mine_manager, "unread"), 0);

    let company_manager = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=company"),
        &manager,
        None,
    )
    .await;
    assert_eq!(count_of(&company_manager, "all"), 4);
    assert_eq!(count_of(&company_manager, "queue"), 2);
    assert_eq!(count_of(&company_manager, "mine"), 1);
    assert_eq!(count_of(&company_manager, "unread"), 1);

    let company_alice = request(
        &base,
        Method::GET,
        &format!("{list_url}?line=company"),
        &alice,
        None,
    )
    .await;
    assert_eq!(count_of(&company_alice, "all"), 3);
    assert_eq!(count_of(&company_alice, "mine"), 0);
    assert_eq!(count_of(&company_alice, "unread"), 1);
    assert_eq!(count_of(&company_alice, "queue"), 1);

    let preview = items_of(&absent_manager)
        .into_iter()
        .find(|item| item["id"] == company_ai.id.to_string())
        .expect("the company conversation is listed");
    assert_eq!(
        preview["last_message"]["origin"], "device",
        "device preview origin: {preview}"
    );
    assert!(
        preview["last_message"]["author_name"].is_null(),
        "{preview}"
    );

    let _ = disable.send(());
}

#[tokio::test]
async fn line_filter_rejects_unknown_values_and_combinations() {
    let c = Scenario::new("line-invalid");
    let org = c.org("a");
    let token = c.token(org.id, "a");
    let (base, disable) = serve(c.state()).await;
    let list_url = list_path(org.id);
    const ODD_VALUE: &str = "xyzzy-line-value";

    for (query, field) in [
        (format!("{list_url}?line={ODD_VALUE}"), "line"),
        (format!("{list_url}?line_owner=me"), "line_owner"),
        (
            format!("{list_url}?line=company&line_owner=me"),
            "line_owner",
        ),
        (
            format!("{list_url}?line=personal&line_owner=you"),
            "line_owner",
        ),
        (
            format!("{list_url}?line=personal&line_owner="),
            "line_owner",
        ),
    ] {
        let response = request(&base, Method::GET, &query, &token, None).await;
        assert_eq!(
            response.status,
            StatusCode::BAD_REQUEST,
            "{query}: {}",
            response.text
        );
        assert_eq!(
            response.json["code"], "invalid_request",
            "{query}: {}",
            response.text
        );
        assert_eq!(
            response.json["details"]["field"], field,
            "{query}: {}",
            response.text
        );
        assert!(
            !response.text.contains(ODD_VALUE),
            "the received value does not come back in the error message: {}",
            response.text
        );
    }

    let _ = disable.send(());
}
