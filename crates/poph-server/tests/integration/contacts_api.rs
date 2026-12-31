use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{
    AddressBookName, Agent, ContactObservation, Direction, IntegrationOwner, NewAgent,
    NewConversation, NewDepartment, NewMessage, NewOrg, ObservationSource, Org, Role, Store,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{DepartmentId, HarnessConfig, IntegrationId, MessageId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const T0: i64 = 1_800_000_000_000;
const AGATA: &str = "\u{00C1}gata Lima";
const AGATA_UPPER: &str = "\u{00C1}GATA";
const ELODIE: &str = "\u{00C9}lodie";
const ELO_UPPER: &str = "\u{00C9}LO";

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
            "poph-contacts-api-{label}-{}-{n}",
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
        let clock = Arc::new(AtomicI64::new(T0));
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

    fn agent(&self, org: OrgId, slug: &str, default_department: Option<DepartmentId>) -> Agent {
        self.store
            .agents()
            .create(
                org,
                NewAgent {
                    name: format!("Agent {slug}"),
                    slug: slug.to_owned(),
                    default_department,
                    ..NewAgent::default()
                },
            )
            .expect("creates the agent")
    }

    fn department(&self, org: OrgId, name: &str) -> DepartmentId {
        self.store
            .departments()
            .create(
                org,
                NewDepartment {
                    name: name.to_owned(),
                    description: String::new(),
                },
            )
            .expect("creates the department")
            .id
    }

    fn channel(
        &self,
        org: OrgId,
        owner: IntegrationOwner,
        kind: &str,
        configuration: Value,
    ) -> IntegrationId {
        self.store
            .create_org_integration(
                org,
                owner,
                kind.to_owned(),
                "active".to_owned(),
                configuration,
                None,
            )
            .expect("creates the channel")
            .id
            .parse()
            .expect("integration id")
    }

    fn company_channel(&self, org: OrgId, agent: &Agent, instance: &str) -> IntegrationId {
        self.channel(
            org,
            IntegrationOwner::Agent(agent.id),
            "whatsapp",
            json!({ "evolution_instance_name": instance }),
        )
    }

    fn apply_observation(
        &self,
        org: OrgId,
        integration: IntegrationId,
        observation: ContactObservation,
    ) {
        self.store
            .contacts()
            .apply_observations(org, integration, &[observation])
            .expect("applies contact observation");
    }

    fn message_observe(
        &self,
        org: OrgId,
        integration: IntegrationId,
        phone: &str,
        name: &str,
        details: Option<Value>,
        observed_at: i64,
    ) {
        self.apply_observation(
            org,
            integration,
            ContactObservation {
                external_key: phone.to_owned(),
                phone: Some(phone.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Keep,
                business_name: None,
                profile_name: Some(name.to_owned()),
                details,
                source: ObservationSource::Message,
                line_phone: None,
                observed_at,
            },
        );
    }

    fn conversation(
        &self,
        org: OrgId,
        agent: &Agent,
        integration: IntegrationId,
        peer: &str,
        department: Option<DepartmentId>,
    ) -> poph_store::Conversation {
        self.store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent.id,
                    integration_id: Some(integration),
                    channel: "whatsapp".to_owned(),
                    external_peer: Some(peer.to_owned()),
                    target_department: department,
                },
            )
            .expect("creates the conversation")
    }

    fn message(
        &self,
        org: OrgId,
        conversation: &poph_store::Conversation,
        text: &str,
    ) -> MessageId {
        self.store
            .messages()
            .write(
                org,
                NewMessage {
                    conversation_id: conversation.id,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: poph_store::Origin::Agent,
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

    fn channel_contact_id(&self, org: OrgId, integration: IntegrationId, key: &str) -> String {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT id FROM channel_contacts
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("channel contact id")
    }

    fn org_contact_id(&self, org: OrgId, integration: IntegrationId, key: &str) -> String {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT org_contact_id FROM org_contact_origins
              WHERE org_id = ?1 AND integration_id = ?2 AND external_key = ?3",
            rusqlite::params![org.to_string(), integration.to_string(), key],
            |row| row.get(0),
        )
        .expect("org contact id")
    }

    fn set_personal(&self, conversation: poph_types::ConversationId, owner: &str) {
        let connection = rusqlite::Connection::open(self.store.harness_path()).expect("opens db");
        connection
            .execute(
                "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
                rusqlite::params![owner, conversation.to_string()],
            )
            .expect("sets the personal owner");
    }

    fn requested_at(&self, org: OrgId, integration: IntegrationId) -> Option<i64> {
        let conn = rusqlite::Connection::open(self.store.harness_path()).expect("opens db");
        conn.query_row(
            "SELECT requested_at FROM channel_contact_sync
              WHERE org_id = ?1 AND integration_id = ?2",
            rusqlite::params![org.to_string(), integration.to_string()],
            |row| row.get(0),
        )
        .ok()
        .flatten()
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

async fn call(
    base: &str,
    method: Method,
    path: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client");
    let mut request = client
        .request(method, format!("{base}{path}"))
        .bearer_auth(token);
    if let Some(payload) = body {
        request = request.json(&payload);
    }
    let response = request.send().await.expect("HTTP request");
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json)
}

fn contacts_path(org: OrgId) -> String {
    format!("/admin/v1/orgs/{org}/contacts")
}

fn list_query(org: OrgId, query: &str) -> String {
    format!("{}?{}", contacts_path(org), query)
}

fn source_path(org: OrgId) -> String {
    format!("{}/sources", contacts_path(org))
}

fn detail_path(org: OrgId, contact_id: &str) -> String {
    format!("{}/{}", contacts_path(org), contact_id)
}

fn sync_path(org: OrgId) -> String {
    format!("{}/sync", contacts_path(org))
}

fn ids(body: &Value) -> BTreeSet<String> {
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

fn source_ids(body: &Value) -> BTreeSet<String> {
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| {
            item["integration_id"]
                .as_str()
                .expect("integration id")
                .to_owned()
        })
        .collect()
}

fn channel_contact_ids(body: &Value) -> BTreeSet<String> {
    body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

#[tokio::test]
async fn capabilities_report_contacts_available() {
    let c = Scenario::new("capabilities");
    let org = c.org("a", TENANT_A);
    let token = c.token(org.id, "console");
    let (base, disable) = serve(c.state()).await;

    let (status, body) = call(
        &base,
        Method::GET,
        &format!("/admin/v1/orgs/{}/capabilities", org.id),
        &token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["contacts"], json!({ "available": true }));

    drop(disable);
    drop(base);
}

struct Matrix {
    org: Org,
    other_org: Org,
    support: IntegrationId,
    sales: IntegrationId,
    general: IntegrationId,
    sales_config: IntegrationId,
    personal: IntegrationId,
    unsupported: IntegrationId,
    support_ana: String,
    sales_ana: String,
    org_ana: String,
    org_bruno: String,
    org_caio: String,
    org_davi: String,
    personal_eve: String,
    other_channel: IntegrationId,
    other_contact: String,
    other_org_contact: String,
}

fn matrix_scenario(c: &Scenario) -> Matrix {
    let org = c.org("a", TENANT_A);
    let other_org = c.org("b", TENANT_B);
    let support_dept = c.department(org.id, "Support");
    let sales_dept = c.department(org.id, "Sales");

    let support_agent = c.agent(org.id, "support", Some(support_dept));
    let sales_agent = c.agent(org.id, "sales", Some(sales_dept));
    let general_agent = c.agent(org.id, "general", None);

    c.store
        .department_memberships()
        .replace(org.id, support_dept, &["user:bob".to_owned()])
        .expect("support member");
    c.store
        .department_memberships()
        .replace(org.id, sales_dept, &["user:carol".to_owned()])
        .expect("sales member");

    let support = c.company_channel(org.id, &support_agent, "support-line");
    let sales = c.company_channel(org.id, &sales_agent, "sales-line");
    let general = c.company_channel(org.id, &general_agent, "general-line");
    let sales_config = c.channel(
        org.id,
        IntegrationOwner::None,
        "whatsapp",
        json!({
            "evolution_instance_name": "config-line",
            "department_id": sales_dept.to_string(),
        }),
    );
    let personal = c.channel(
        org.id,
        IntegrationOwner::Member("user:alice".to_owned()),
        "whatsapp",
        json!({ "evolution_instance_name": "alice-line" }),
    );
    let unsupported = c.channel(
        org.id,
        IntegrationOwner::Agent(general_agent.id),
        "site",
        json!({}),
    );

    c.message_observe(
        org.id,
        support,
        "5511999000001",
        "Ana Support",
        None,
        T0 + 1_000,
    );
    c.message_observe(
        org.id,
        sales,
        "5511999000001",
        "Ana Sales",
        None,
        T0 + 2_000,
    );
    c.message_observe(
        org.id,
        sales,
        "5511999000002",
        "Bruno Sales",
        None,
        T0 + 3_000,
    );
    c.message_observe(
        org.id,
        general,
        "5511999000003",
        "Caio General",
        None,
        T0 + 4_000,
    );
    c.message_observe(
        org.id,
        sales_config,
        "5511999000004",
        "Davi Config",
        None,
        T0 + 5_000,
    );
    c.apply_observation(
        org.id,
        personal,
        ContactObservation {
            external_key: "5511999000005".to_owned(),
            phone: Some("5511999000005".to_owned()),
            alias: None,
            address_book_name: AddressBookName::Keep,
            business_name: None,
            profile_name: Some("Private Eve".to_owned()),
            details: None,
            source: ObservationSource::Snapshot,
            line_phone: None,
            observed_at: T0 + 6_000,
        },
    );

    let other_agent = c.agent(other_org.id, "other", None);
    let other_channel = c.company_channel(other_org.id, &other_agent, "other-line");
    c.message_observe(
        other_org.id,
        other_channel,
        "5511999000006",
        "Other Frank",
        None,
        T0 + 7_000,
    );

    let support_ana = c.channel_contact_id(org.id, support, "5511999000001");
    let sales_ana = c.channel_contact_id(org.id, sales, "5511999000001");
    let org_ana = c.org_contact_id(org.id, support, "5511999000001");
    let org_bruno = c.org_contact_id(org.id, sales, "5511999000002");
    let org_caio = c.org_contact_id(org.id, general, "5511999000003");
    let org_davi = c.org_contact_id(org.id, sales_config, "5511999000004");
    let personal_eve = c.channel_contact_id(org.id, personal, "5511999000005");
    let other_contact = c.channel_contact_id(other_org.id, other_channel, "5511999000006");
    let other_org_contact = c.org_contact_id(other_org.id, other_channel, "5511999000006");

    Matrix {
        org,
        other_org,
        support,
        sales,
        general,
        sales_config,
        personal,
        unsupported,
        support_ana,
        sales_ana,
        org_ana,
        org_bruno,
        org_caio,
        org_davi,
        personal_eve,
        other_channel,
        other_contact,
        other_org_contact,
    }
}

#[tokio::test]
async fn contact_channel_identity_is_scoped_on_sources_and_conversation_choices() {
    let c = Scenario::new("channel-identity");
    let org = c.org("a", TENANT_A).id;
    let other = c.org("b", TENANT_B).id;
    let agent = c.agent(org, "support", None);
    let company = c.channel(
        org,
        IntegrationOwner::Agent(agent.id),
        "whatsapp",
        json!({"phone": "+1 (202) 555-0111", "label": "Support", "api_key": "private-setting"}),
    );
    let personal = c.channel(
        org,
        IntegrationOwner::Member("user:alice".to_owned()),
        "whatsapp",
        json!({"phone": "12025550112", "label": "Direct"}),
    );
    let unassigned = c.channel(org, IntegrationOwner::None, "whatsapp", json!({}));
    let restricted = c.department(org, "Restricted");
    let hidden = c.agent(org, "hidden", Some(restricted));
    c.channel(
        org,
        IntegrationOwner::Agent(hidden.id),
        "whatsapp",
        json!({"phone": "12025550113"}),
    );
    c.store
        .actor_profiles()
        .remember(other, "user:alice", "Other tenant")
        .unwrap();
    c.message_observe(org, company, "12025550110", "Customer", None, T0);
    let contact = c.org_contact_id(org, company, "12025550110");
    let paths = [
        source_path(org),
        format!("{}/channels", detail_path(org, &contact)),
    ];
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager", TENANT_A, &["manager"]);
    let outsider = c.signer.token("alice", TENANT_B, &["manager"]);
    let (base, disable) = serve(c.state()).await;
    for path in &paths {
        let (status, body) = call(&base, Method::GET, path, &alice, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let member = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["personal"] == true)
            .unwrap();
        assert_eq!(member["owner_kind"], "member");
        assert!(member["owner_display_name"].is_null());
        assert!(!body.to_string().contains("Other tenant"));
    }
    c.store
        .actor_profiles()
        .remember(org, "user:alice", "Alice Smith")
        .unwrap();
    for path in &paths {
        let (status, body) = call(&base, Method::GET, path, &alice, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            source_ids(&body),
            BTreeSet::from([
                company.to_string(),
                personal.to_string(),
                unassigned.to_string()
            ])
        );
        let text = body.to_string();
        for hidden in [
            "private-setting",
            "user:alice",
            "12025550113",
            "Agent hidden",
            "configuration",
            "config_json",
        ] {
            assert!(!text.contains(hidden), "{body}");
        }
        for item in body["items"].as_array().unwrap() {
            if item["integration_id"] == company.to_string() {
                assert_eq!(item["primary_identifier"], "12025550111");
                assert_eq!(item["owner_kind"], "agent");
                assert_eq!(item["owner_display_name"], "Agent support");
            } else if item["integration_id"] == personal.to_string() {
                assert_eq!(item["primary_identifier"], "12025550112");
                assert_eq!(item["owner_kind"], "member");
                assert_eq!(item["owner_display_name"], "Alice Smith");
            } else {
                for key in ["primary_identifier", "owner_kind", "owner_display_name"] {
                    assert_eq!(item.get(key), Some(&Value::Null));
                }
            }
            if path.ends_with("/channels") {
                assert_eq!(item["available"], false);
                assert_eq!(item["reason"], "channel_disconnected");
            }
        }
        let (status, body) = call(&base, Method::GET, path, &manager, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!source_ids(&body).contains(&personal.to_string()));
        assert!(!body.to_string().contains("Alice Smith"));
        assert!(!body.to_string().contains("12025550112"));
        let (status, _) = call(&base, Method::GET, path, &outsider, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    drop(disable);
}

#[tokio::test]
async fn role_matrix_controls_channel_org_detail_sources_and_sync() {
    let c = Scenario::new("matrix");
    let m = matrix_scenario(&c);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let carol = c.signer.token("carol", TENANT_A, &["operator"]);
    let dave = c.signer.token("dave", TENANT_A, &["operator"]);
    let alice = c.signer.token("alice", TENANT_A, &["operator"]);
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);
    let admin_token = c.token(m.org.id, "console");
    let other_manager = c.signer.token("manager2", TENANT_B, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let company_ids = BTreeSet::from([
        m.support.to_string(),
        m.sales.to_string(),
        m.general.to_string(),
        m.sales_config.to_string(),
    ]);

    for (label, token) in [
        ("manager", manager.as_str()),
        ("viewer", viewer.as_str()),
        ("admin_token", admin_token.as_str()),
    ] {
        for channel in [m.support, m.sales, m.general, m.sales_config] {
            let (status, body) = call(
                &base,
                Method::GET,
                &list_query(m.org.id, &format!("integration_id={channel}")),
                token,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{label} channel {channel}: {body}");
            assert!(body["sync"].is_object(), "{label} channel sync: {body}");
            assert_eq!(body["sync"]["state"], json!("never"));
        }
        let (status, body) = call(
            &base,
            Method::GET,
            &list_query(m.org.id, &format!("integration_id={}", m.personal)),
            token,
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{label} personal list: {body}"
        );
        let (status, body) = call(
            &base,
            Method::GET,
            &list_query(m.org.id, &format!("integration_id={}", m.unsupported)),
            token,
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{label} unsupported list: {body}"
        );
        let (status, body) = call(&base, Method::GET, &source_path(m.org.id), token, None).await;
        assert_eq!(status, StatusCode::OK, "{label} sources: {body}");
        assert_eq!(source_ids(&body), company_ids, "{label} sources");
        let (status, body) = call(
            &base,
            Method::GET,
            &detail_path(m.org.id, &m.support_ana),
            token,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{label} support detail: {body}");
        let (status, body) = call(
            &base,
            Method::GET,
            &detail_path(m.org.id, &m.personal_eve),
            token,
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{label} personal detail: {body}"
        );
    }

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(m.org.id, ""),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        ids(&body),
        BTreeSet::from([
            m.org_ana.clone(),
            m.org_bruno.clone(),
            m.org_caio.clone(),
            m.org_davi.clone(),
        ])
    );
    assert_eq!(body["total"], json!(4));
    assert!(body["sync"].is_null(), "org list sync is null: {body}");

    let (status, body) = call(&base, Method::GET, &list_query(m.org.id, ""), &viewer, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], json!(4));

    let (status, body) = call(&base, Method::GET, &list_query(m.org.id, ""), &bob, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        ids(&body),
        BTreeSet::from([m.org_ana.clone(), m.org_caio.clone()])
    );

    let (status, body) = call(&base, Method::GET, &list_query(m.org.id, ""), &carol, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], json!(4));

    let (status, body) = call(&base, Method::GET, &list_query(m.org.id, ""), &dave, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), BTreeSet::from([m.org_caio.clone()]));

    let (status, body) = call(&base, Method::GET, &list_query(m.org.id, ""), &alice, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), BTreeSet::from([m.org_caio.clone()]));

    let channel_expectations = [
        (
            bob.as_str(),
            BTreeSet::from([m.support, m.general]),
            BTreeSet::from([m.support_ana.clone()]),
        ),
        (
            carol.as_str(),
            BTreeSet::from([m.sales, m.general, m.sales_config]),
            BTreeSet::from([m.sales_ana.clone()]),
        ),
        (dave.as_str(), BTreeSet::from([m.general]), BTreeSet::new()),
        (
            alice.as_str(),
            BTreeSet::from([m.general, m.personal]),
            BTreeSet::from([m.personal_eve.clone()]),
        ),
    ];
    for (label, expected_sources, expected_channel_ids) in channel_expectations {
        let (status, body) = call(&base, Method::GET, &source_path(m.org.id), label, None).await;
        assert_eq!(status, StatusCode::OK, "{label} sources: {body}");
        let expected_sources: BTreeSet<String> =
            expected_sources.iter().map(ToString::to_string).collect();
        assert_eq!(source_ids(&body), expected_sources, "{label} sources");
        if label == alice.as_str() {
            let personal_source = body["items"]
                .as_array()
                .expect("items")
                .iter()
                .find(|item| item["integration_id"] == json!(m.personal.to_string()))
                .expect("personal source");
            assert_eq!(personal_source["personal"], json!(true));
        }
        if label == bob.as_str() {
            let (status, body) = call(
                &base,
                Method::GET,
                &list_query(m.org.id, &format!("integration_id={}", m.support)),
                label,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{label} support list: {body}");
            assert_eq!(channel_contact_ids(&body), expected_channel_ids);
            let (status, _) = call(
                &base,
                Method::GET,
                &list_query(m.org.id, &format!("integration_id={}", m.sales)),
                label,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            let (status, _) = call(
                &base,
                Method::GET,
                &list_query(m.org.id, &format!("integration_id={}", m.sales_config)),
                label,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
    }

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.personal_eve),
        &alice,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["integration_id"], json!(m.personal.to_string()));

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.org_bruno),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.org_bruno),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.org_ana),
        &dave,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &viewer,
        Some(json!({ "integration_id": m.support.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &bob,
        Some(json!({ "integration_id": m.support.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["requested"], json!(true));
    assert!(c.requested_at(m.org.id, m.support).is_some());

    let (status, _) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &bob,
        Some(json!({ "integration_id": m.sales.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &dave,
        Some(json!({ "integration_id": m.support.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &alice,
        Some(json!({ "integration_id": m.personal.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");

    let (status, _) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &manager,
        Some(json!({ "integration_id": m.personal.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &admin_token,
        Some(json!({ "integration_id": m.personal.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &admin_token,
        Some(json!({ "integration_id": m.support.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.other_org.id, &m.other_contact),
        &other_manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.other_contact),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.other_org_contact),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(m.org.id, &format!("integration_id={}", m.other_channel)),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = call(
        &base,
        Method::POST,
        &sync_path(m.org.id),
        &manager,
        Some(json!({ "integration_id": m.other_channel.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, _) = call(
        &base,
        Method::GET,
        &detail_path(m.org.id, &m.other_contact),
        &other_manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn org_contact_hides_origins_details_and_conversations_of_invisible_channels() {
    let c = Scenario::new("org-origins");
    let org = c.org("a", TENANT_A);
    let support_dept = c.department(org.id, "Support");
    let sales_dept = c.department(org.id, "Sales");
    let support_agent = c.agent(org.id, "support", Some(support_dept));
    let sales_agent = c.agent(org.id, "sales", Some(sales_dept));
    let support = c.company_channel(org.id, &support_agent, "support-line");
    let sales = c.company_channel(org.id, &sales_agent, "sales-line");
    c.store
        .department_memberships()
        .replace(org.id, support_dept, &["user:bob".to_owned()])
        .expect("support member");
    let phone = "5511999000001";
    c.message_observe(
        org.id,
        support,
        phone,
        "Ana Support",
        Some(json!({
            "version": 1,
            "about": "support note",
            "business": { "email": "support@example.test" }
        })),
        T0 + 1_000,
    );
    c.message_observe(
        org.id,
        sales,
        phone,
        "Ana Sales",
        Some(json!({
            "version": 1,
            "about": "sales note",
            "business": { "website": ["https://sales.example.test"] }
        })),
        T0 + 2_000,
    );
    let org_ana = c.org_contact_id(org.id, support, phone);
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_ana),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["phone"], json!(phone));
    assert_eq!(body["letter"], json!("A"));
    assert_eq!(body["name"], json!("Ana Sales"));
    assert!(body["integration_id"].is_null());
    assert_eq!(body["first_contact_at"], json!(T0 + 1_000));
    assert_eq!(body["last_contact_at"], json!(T0 + 2_000));
    assert!(body["updated_at"].is_i64());
    assert_eq!(body["details"]["about"], json!("sales note"));
    assert_eq!(body["details_at"], json!(T0 + 2_000));
    let origins = body["origins"].as_array().expect("origins");
    assert_eq!(origins.len(), 2);
    assert_eq!(origins[0]["integration_id"], json!(sales.to_string()));
    assert_eq!(origins[0]["label"], json!("sales-line"));
    assert_eq!(origins[0]["kind"], json!("whatsapp"));
    assert_eq!(origins[0]["name"], json!("Ana Sales"));
    assert_eq!(origins[0]["first_contact_at"], json!(T0 + 2_000));
    assert_eq!(origins[0]["last_contact_at"], json!(T0 + 2_000));
    assert_eq!(origins[1]["integration_id"], json!(support.to_string()));
    assert_eq!(origins[1]["label"], json!("support-line"));
    assert_eq!(origins[1]["name"], json!("Ana Support"));
    assert_eq!(origins[1]["first_contact_at"], json!(T0 + 1_000));

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_ana),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let origins = body["origins"].as_array().expect("origins");
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0]["integration_id"], json!(support.to_string()));
    assert_eq!(origins[0]["name"], json!("Ana Support"));
    assert_eq!(body["details"]["about"], json!("support note"));
    assert_eq!(body["details_at"], json!(T0 + 1_000));

    let (status, body) = call(&base, Method::GET, &list_query(org.id, ""), &bob, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let item = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == json!(org_ana))
        .expect("visible org contact");
    let item_origins = item["origins"].as_array().expect("origins");
    assert_eq!(item_origins.len(), 1);
    assert_eq!(
        item_origins[0]["integration_id"],
        json!(support.to_string())
    );

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &c.channel_contact_id(org.id, support, phone)),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["integration_id"], json!(support.to_string()));
    assert_eq!(body["origins"][0]["name"], json!("Ana Support"));
    assert_eq!(body["details"]["about"], json!("support note"));

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn detail_returns_up_to_five_recent_conversations_with_conversation_permissions() {
    let c = Scenario::new("detail-conversations");
    let org = c.org("a", TENANT_A);
    let support_dept = c.department(org.id, "Support");
    let sales_dept = c.department(org.id, "Sales");
    let support_agent = c.agent(org.id, "support", Some(support_dept));
    let sales_agent = c.agent(org.id, "sales", Some(sales_dept));
    let support = c.company_channel(org.id, &support_agent, "support-line");
    let sales = c.company_channel(org.id, &sales_agent, "sales-line");
    c.store
        .department_memberships()
        .replace(org.id, support_dept, &["user:bob".to_owned()])
        .expect("support member");
    let phone = "5511999000001";
    c.message_observe(org.id, support, phone, "Ana Support", None, T0 + 1_000);
    c.message_observe(org.id, sales, phone, "Ana Sales", None, T0 + 2_000);
    let org_ana = c.org_contact_id(org.id, support, phone);
    let support_contact = c.channel_contact_id(org.id, support, phone);

    let mut support_conversations = Vec::new();
    for index in 0..6 {
        let conversation =
            c.conversation(org.id, &support_agent, support, phone, Some(support_dept));
        c.message(org.id, &conversation, &format!("support {index}"));
        support_conversations.push(conversation.id);
    }
    let hidden = c.conversation(org.id, &support_agent, support, phone, Some(sales_dept));
    c.message(org.id, &hidden, "hidden from bob");
    let assigned = c.conversation(org.id, &support_agent, support, phone, Some(sales_dept));
    c.message(org.id, &assigned, "assigned to bob");
    c.store
        .conversations()
        .assign_audited(
            org.id,
            assigned.id,
            Some("user:bob".to_owned()),
            "user:manager1".to_owned(),
        )
        .expect("assigns to bob");
    let sales_conversation = c.conversation(org.id, &sales_agent, sales, phone, Some(sales_dept));
    c.message(org.id, &sales_conversation, "sales channel");

    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let bob = c.signer.token("bob", TENANT_A, &["operator"]);
    let viewer = c.signer.token("viewer1", TENANT_A, &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_ana),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let manager_conversations = body["conversations"].as_array().expect("conversations");
    assert_eq!(manager_conversations.len(), 5);
    assert_eq!(
        manager_conversations
            .iter()
            .map(|conversation| conversation["id"].as_str().expect("id").to_owned())
            .collect::<Vec<_>>(),
        vec![
            sales_conversation.id.to_string(),
            assigned.id.to_string(),
            hidden.id.to_string(),
            support_conversations[5].to_string(),
            support_conversations[4].to_string(),
        ]
    );
    let stamps: Vec<i64> = manager_conversations
        .iter()
        .map(|conversation| {
            conversation["last_message_at"]
                .as_i64()
                .or_else(|| conversation["created_at"].as_i64())
                .expect("stamp")
        })
        .collect();
    assert!(stamps.windows(2).all(|pair| pair[0] >= pair[1]));

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_ana),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let bob_conversations = body["conversations"].as_array().expect("conversations");
    assert_eq!(bob_conversations.len(), 5);
    assert_eq!(
        bob_conversations
            .iter()
            .map(|conversation| conversation["id"].as_str().expect("id").to_owned())
            .collect::<Vec<_>>(),
        vec![
            assigned.id.to_string(),
            support_conversations[5].to_string(),
            support_conversations[4].to_string(),
            support_conversations[3].to_string(),
            support_conversations[2].to_string(),
        ]
    );
    assert!(
        bob_conversations
            .iter()
            .all(|conversation| conversation["id"] != json!(sales_conversation.id.to_string()))
    );
    assert!(
        bob_conversations
            .iter()
            .all(|conversation| conversation["id"] != json!(hidden.id.to_string()))
    );

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &support_contact),
        &bob,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let channel_conversations = body["conversations"].as_array().expect("conversations");
    assert_eq!(channel_conversations.len(), 5);
    assert_eq!(
        channel_conversations[0]["id"],
        json!(assigned.id.to_string())
    );
    assert!(
        channel_conversations
            .iter()
            .all(|conversation| conversation["id"] != json!(hidden.id.to_string()))
    );

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_ana),
        &viewer,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["conversations"]
            .as_array()
            .expect("conversations")
            .len(),
        5
    );

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn detail_hides_other_people_personal_conversations_from_recent_lists() {
    let c = Scenario::new("detail-personal");
    let org = c.org("a", TENANT_A);
    let support_dept = c.department(org.id, "Support");
    let support_agent = c.agent(org.id, "support", Some(support_dept));
    let support = c.company_channel(org.id, &support_agent, "support-line");
    c.store
        .department_memberships()
        .replace(
            org.id,
            support_dept,
            &["user:ana".to_owned(), "user:bruno".to_owned()],
        )
        .expect("support members");
    let phone = "5511999000009";
    c.message_observe(org.id, support, phone, "Ana Personal", None, T0 + 1_000);
    let org_contact = c.org_contact_id(org.id, support, phone);
    let channel_contact = c.channel_contact_id(org.id, support, phone);

    let mut company_conversations = Vec::new();
    for index in 0..5 {
        let conversation =
            c.conversation(org.id, &support_agent, support, phone, Some(support_dept));
        c.message(org.id, &conversation, &format!("company {index}"));
        company_conversations.push(conversation.id);
    }
    let personal = c.conversation(org.id, &support_agent, support, phone, Some(support_dept));
    c.message(org.id, &personal, "personal for ana");
    c.set_personal(personal.id, "user:ana");

    let ana = c.signer.token("ana", TENANT_A, &["operator"]);
    let bruno = c.signer.token("bruno", TENANT_A, &["operator"]);
    let gerente = c.signer.token("gerente", TENANT_A, &["manager"]);
    let org_token = c.token(org.id, "org");
    let (base, disable) = serve(c.state()).await;

    for (label, token) in [
        ("bruno", &bruno),
        ("gerente", &gerente),
        ("token", &org_token),
    ] {
        for contact in [&org_contact, &channel_contact] {
            let (status, body) = call(
                &base,
                Method::GET,
                &detail_path(org.id, contact),
                token,
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{label} {body}");
            let recent: Vec<String> = body["conversations"]
                .as_array()
                .expect("conversations")
                .iter()
                .map(|item| item["id"].as_str().expect("id").to_owned())
                .collect();
            let expected: Vec<String> = company_conversations
                .iter()
                .rev()
                .map(ToString::to_string)
                .collect();
            assert_eq!(recent, expected, "{label} contact {contact}");
            assert!(
                !body.to_string().contains(&personal.id.to_string()),
                "{label} sees the personal conversation in contact {contact}"
            );
        }
    }

    let (status, body) = call(
        &base,
        Method::GET,
        &detail_path(org.id, &org_contact),
        &ana,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let recent: Vec<String> = body["conversations"]
        .as_array()
        .expect("conversations")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect();
    let mut expected = vec![personal.id.to_string()];
    expected.extend(
        company_conversations
            .iter()
            .rev()
            .take(4)
            .map(ToString::to_string),
    );
    assert_eq!(recent, expected);

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn pagination_and_search_cover_accents_phone_offsets_and_literal_wildcards() {
    let c = Scenario::new("search-page");
    let org = c.org("a", TENANT_A);
    let support_dept = c.department(org.id, "Support");
    let agent = c.agent(org.id, "support", Some(support_dept));
    let search = c.company_channel(org.id, &agent, "search-line");
    let page = c.company_channel(org.id, &agent, "page-line");
    let search_rows = [
        ("5511999110001", AGATA),
        ("5511999110002", "Bruno 77%"),
        ("5511999110003", "Ana_100"),
        ("5511999110004", "Caio 100X"),
        ("5511999110005", ELODIE),
        ("5511999110006", "Bruno 77Z"),
    ];
    for (index, (phone, name)) in search_rows.iter().enumerate() {
        c.message_observe(
            org.id,
            search,
            phone,
            name,
            None,
            T0 + 10_000 + index as i64 * 10,
        );
    }
    let page_rows = [
        ("5511999220001", "Page Alpha"),
        ("5511999220002", "Page Beta"),
        ("5511999220003", "Page Gamma"),
        ("5511999220004", "Page Delta"),
        ("5511999220005", "Page Epsilon"),
    ];
    for (index, (phone, name)) in page_rows.iter().enumerate() {
        c.message_observe(
            org.id,
            page,
            phone,
            name,
            None,
            T0 + 20_000 + index as i64 * 10,
        );
    }
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={search}&limit=200")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], json!(6));
    assert_eq!(
        body["letters"],
        json!([
            { "letter": "A", "count": 2, "offset": 0 },
            { "letter": "B", "count": 2, "offset": 2 },
            { "letter": "C", "count": 1, "offset": 4 },
            { "letter": "E", "count": 1, "offset": 5 }
        ])
    );
    let names: Vec<&str> = body["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["name"].as_str().expect("name"))
        .collect();
    assert_eq!(
        names,
        vec![
            AGATA,
            "Ana_100",
            "Bruno 77%",
            "Bruno 77Z",
            "Caio 100X",
            ELODIE
        ]
    );

    for (query, expected) in [
        ("agata", vec![AGATA]),
        (AGATA_UPPER, vec![AGATA]),
        ("elodie", vec![ELODIE]),
        (ELO_UPPER, vec![ELODIE]),
        ("77%", vec!["Bruno 77%"]),
        ("_", vec!["Ana_100"]),
        ("0003", vec!["Ana_100"]),
        ("+55 (11) 99911-0005", vec![ELODIE]),
    ] {
        let encoded = urlencoding(query);
        let (status, body) = call(
            &base,
            Method::GET,
            &list_query(
                org.id,
                &format!("integration_id={search}&q={encoded}&limit=200"),
            ),
            &manager,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "q={query}: {body}");
        let found: Vec<&str> = body["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["name"].as_str().expect("name"))
            .collect();
        assert_eq!(found, expected, "q={query}");
    }

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={search}&q=")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], json!("validation_error"));
    assert_eq!(body["details"]["field"], json!("q"));

    let long = "a".repeat(101);
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={search}&q={long}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["details"]["field"], json!("q"));

    let exact = "a".repeat(100);
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={search}&q={exact}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], json!(0));

    let (_, full) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={page}&limit=200")),
        &manager,
        None,
    )
    .await;
    let full_ids: Vec<String> = full["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect();
    let mut collected = Vec::new();
    for offset in [0, 2, 4] {
        let (status, body) = call(
            &base,
            Method::GET,
            &list_query(
                org.id,
                &format!("integration_id={page}&offset={offset}&limit=2"),
            ),
            &manager,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["total"], json!(5));
        let page_ids: Vec<String> = body["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|item| item["id"].as_str().expect("id").to_owned())
            .collect();
        assert_eq!(page_ids.len(), if offset == 4 { 1 } else { 2 });
        collected.extend(page_ids);
    }
    assert_eq!(collected, full_ids);
    assert_eq!(
        collected.iter().collect::<BTreeSet<_>>().len(),
        collected.len()
    );

    let (_, org_full) = call(
        &base,
        Method::GET,
        &list_query(org.id, "limit=200"),
        &manager,
        None,
    )
    .await;
    let org_total = org_full["total"].as_u64().expect("total");
    let mut org_collected = Vec::new();
    let mut offset = 0;
    loop {
        let (status, body) = call(
            &base,
            Method::GET,
            &list_query(org.id, &format!("offset={offset}&limit=2")),
            &manager,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let page_items = body["items"].as_array().expect("items");
        if page_items.is_empty() {
            break;
        }
        for item in page_items {
            org_collected.push(item["id"].as_str().expect("id").to_owned());
        }
        offset += 2;
        assert!(offset < 100, "pagination loop must terminate");
    }
    assert_eq!(org_collected.len() as u64, org_total);
    assert_eq!(
        org_collected.iter().collect::<BTreeSet<_>>().len(),
        org_collected.len()
    );
    let full_org_ids: BTreeSet<String> = ids(&org_full);
    assert_eq!(
        org_collected.into_iter().collect::<BTreeSet<_>>(),
        full_org_ids
    );

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, "limit=0"),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().expect("items").len(), 11);

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, "offset=bad"),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    drop(disable);
    drop(base);
}

fn urlencoding(raw: &str) -> String {
    let mut output = String::new();
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                output.push(byte as char);
            }
            other => output.push_str(&format!("%{other:02X}")),
        }
    }
    output
}

#[tokio::test]
async fn sync_state_reports_pending_paused_completed_and_error_fields() {
    let c = Scenario::new("sync-state");
    let org = c.org("a", TENANT_A);
    let support_dept = c.department(org.id, "Support");
    let agent = c.agent(org.id, "support", Some(support_dept));
    let support = c.company_channel(org.id, &agent, "support-line");
    c.message_observe(
        org.id,
        support,
        "5511999000001",
        "Ana Support",
        None,
        T0 + 1_000,
    );
    let manager = c.signer.token("manager1", TENANT_A, &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={support}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["sync"],
        json!({
            "state": "never",
            "last_completed_at": null,
            "total": 0,
            "hidden": 0,
            "error_code": null
        })
    );

    let now = c.store.now();
    let reservation = c
        .store
        .contacts()
        .reserve_sync(org.id, support, now, 60_000)
        .expect("reserves")
        .expect("reservation");
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={support}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sync"]["state"], json!("syncing"));

    c.store
        .contacts()
        .finish_sync(
            org.id,
            support,
            &reservation,
            poph_store::SyncCompletion {
                ok: true,
                total: 42,
                hidden: 3,
                error_code: None,
            },
            now + 100,
        )
        .expect("finishes");
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={support}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sync"]["state"], json!("ok"));
    assert_eq!(body["sync"]["last_completed_at"], json!(now + 100));
    assert_eq!(body["sync"]["total"], json!(42));
    assert_eq!(body["sync"]["hidden"], json!(3));
    assert_eq!(body["sync"]["error_code"], Value::Null);

    let failed_now = c.store.now();
    let reservation = c
        .store
        .contacts()
        .reserve_sync(org.id, support, failed_now, 60_000)
        .expect("reserves")
        .expect("reservation");
    c.store
        .contacts()
        .finish_sync(
            org.id,
            support,
            &reservation,
            poph_store::SyncCompletion {
                ok: false,
                total: 0,
                hidden: 0,
                error_code: Some("evolution_unavailable"),
            },
            failed_now + 100,
        )
        .expect("finishes");
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={support}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sync"]["state"], json!("error"));
    assert_eq!(body["sync"]["error_code"], json!("evolution_unavailable"));

    c.store
        .contacts()
        .set_paused(org.id, support, true, c.store.now())
        .expect("pauses");
    let (status, body) = call(
        &base,
        Method::GET,
        &list_query(org.id, &format!("integration_id={support}")),
        &manager,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sync"]["state"], json!("paused"));
    assert_eq!(body["sync"]["error_code"], json!("evolution_unavailable"));

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn contact_list_with_ten_thousand_contacts_keeps_p95_within_200ms() {
    let c = Scenario::new("load-10k");
    let org = c.org("load10k", "tenant-load10k");
    let agent = c.agent(org.id, "load-agent", None);
    let integration = c.company_channel(org.id, &agent, "load-instance");
    let total: usize = 10_000;
    for chunk_start in (0..total).step_by(200) {
        let batch: Vec<ContactObservation> = (chunk_start..(chunk_start + 200).min(total))
            .map(|index| {
                let phone = format!("5511{index:07}");
                ContactObservation {
                    external_key: phone.clone(),
                    phone: Some(phone),
                    alias: None,
                    address_book_name: AddressBookName::Keep,
                    business_name: None,
                    profile_name: Some(format!("Load Contact {index:05}")),
                    details: None,
                    source: ObservationSource::Snapshot,
                    line_phone: None,
                    observed_at: T0 + index as i64,
                }
            })
            .collect();
        c.store
            .contacts()
            .apply_observations(org.id, integration, &batch)
            .expect("seeds load contacts");
    }
    let token = c.token(org.id, "load-reader");
    let (base, disable) = serve(c.state()).await;
    let path = list_query(org.id, &format!("integration_id={integration}&limit=200"));

    for _ in 0..5 {
        let (status, body) = call(&base, Method::GET, &path, &token, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["total"], json!(total));
    }

    let mut samples_ms: Vec<f64> = Vec::new();
    for _ in 0..60 {
        let started = Instant::now();
        let (status, body) = call(&base, Method::GET, &path, &token, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        samples_ms.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let percentile = |samples: &[f64], rank: f64| {
        let index = ((rank * samples.len() as f64).ceil() as usize)
            .saturating_sub(1)
            .min(samples.len() - 1);
        samples[index]
    };
    let p50 = percentile(&samples_ms, 0.50);
    let p95 = percentile(&samples_ms, 0.95);
    let max = samples_ms[samples_ms.len() - 1];
    eprintln!(
        "CTT-17 load: contacts=10000 samples={} p50={p50:.2}ms p95={p95:.2}ms max={max:.2}ms",
        samples_ms.len()
    );
    assert!(
        p95 <= 200.0,
        "p95 {p95:.2}ms exceeds the 200ms target for 10000 contacts"
    );

    drop(disable);
    drop(base);
}
