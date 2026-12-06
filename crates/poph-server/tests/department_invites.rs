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
use poph_store::{NewDepartment, NewOrg, Org, Store};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use poph_types::{DepartmentId, DepartmentInviteId, OrgId};
use reqwest::{Client, Method};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT: &str = "tenant-invites";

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

    fn token(&self, subject: &str, roles: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": TENANT,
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
            std::env::temp_dir().join(format!("poph-invites-{label}-{}-{n}", std::process::id()));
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

    fn org(&self, slug: &str) -> Org {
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

fn department_invites_path(org: OrgId, department: DepartmentId) -> String {
    format!("{}/departments/{department}/invites", org_path(org))
}

fn invite_action_path(org: OrgId, invite: &str, action: &str) -> String {
    format!("{}/department-invites/{invite}/{action}", org_path(org))
}

fn actor(subject: &str) -> String {
    format!("user:{subject}")
}

fn invites(response: &Response) -> Vec<Value> {
    response.json["invites"]
        .as_array()
        .expect("invites")
        .clone()
}

fn invite_id(response: &Response) -> String {
    response.json["id"].as_str().expect("invite id").to_owned()
}

fn memberships(scenario: &Scenario, org: &Org, department: DepartmentId, actor: &str) -> bool {
    scenario
        .store
        .department_memberships()
        .departments_of(org.id, actor)
        .expect("memberships")
        .contains(&department)
}

#[tokio::test]
async fn invited_actor_sees_and_accepts_the_invite() {
    let c = Scenario::new("accept");
    let org = c.org("accept");
    let support = c.department(&org, "Support");
    let manager = c.signer.token("manager1", &["manager"]);
    let alice = c.signer.token("alice", &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(
        created.status,
        reqwest::StatusCode::CREATED,
        "{}",
        created.json
    );
    assert_eq!(created.json["department_id"], support.id.to_string());
    assert_eq!(created.json["department_name"], "Support");
    assert_eq!(created.json["actor_id"], actor("alice"));
    assert_eq!(created.json["invited_by"], actor("manager1"));
    assert!(created.json["created_at"].is_number());
    let invite = invite_id(&created);

    let mine = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &alice,
        None,
    )
    .await;
    assert_eq!(mine.status, reqwest::StatusCode::OK);
    assert_eq!(invites(&mine).len(), 1);
    assert_eq!(invites(&mine)[0]["id"], invite);

    let manager_mine = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &manager,
        None,
    )
    .await;
    assert_eq!(manager_mine.status, reqwest::StatusCode::OK);
    assert!(
        invites(&manager_mine).is_empty(),
        "only the actor's invites"
    );

    let accepted = request(
        &base,
        Method::POST,
        &invite_action_path(org.id, &invite, "accept"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        accepted.status,
        reqwest::StatusCode::OK,
        "{}",
        accepted.json
    );
    assert_eq!(accepted.json["actor_id"], actor("alice"));

    let after = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &alice,
        None,
    )
    .await;
    assert!(invites(&after).is_empty(), "the invite is gone");
    assert!(
        memberships(&c, &org, support.id, &actor("alice")),
        "accepting creates the membership"
    );

    let listed = request(
        &base,
        Method::GET,
        &department_invites_path(org.id, support.id),
        &manager,
        None,
    )
    .await;
    assert!(
        invites(&listed).is_empty(),
        "the department has no pending invite"
    );

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn decline_removes_the_invite_without_membership() {
    let c = Scenario::new("decline");
    let org = c.org("decline");
    let support = c.department(&org, "Support");
    let manager = c.signer.token("manager1", &["manager"]);
    let alice = c.signer.token("alice", &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    let invite = invite_id(&created);

    let declined = request(
        &base,
        Method::POST,
        &invite_action_path(org.id, &invite, "decline"),
        &alice,
        None,
    )
    .await;
    assert_eq!(
        declined.status,
        reqwest::StatusCode::OK,
        "{}",
        declined.json
    );

    let mine = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &alice,
        None,
    )
    .await;
    assert!(invites(&mine).is_empty());
    assert!(
        !memberships(&c, &org, support.id, &actor("alice")),
        "declining does not create the membership"
    );

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn another_actor_cannot_accept_or_decline() {
    let c = Scenario::new("other");
    let org = c.org("other");
    let support = c.department(&org, "Support");
    let manager = c.signer.token("manager1", &["manager"]);
    let alice = c.signer.token("alice", &["operator"]);
    let bob = c.signer.token("bob", &["operator"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    let invite = invite_id(&created);

    for action in ["accept", "decline"] {
        let denied = request(
            &base,
            Method::POST,
            &invite_action_path(org.id, &invite, action),
            &bob,
            None,
        )
        .await;
        assert_eq!(
            denied.status,
            reqwest::StatusCode::FORBIDDEN,
            "bob cannot {action}"
        );
    }

    let mine = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &alice,
        None,
    )
    .await;
    assert_eq!(invites(&mine).len(), 1, "the invite stays pending");
    assert!(!memberships(&c, &org, support.id, &actor("alice")));

    let unknown = DepartmentInviteId::generate().to_string();
    for action in ["accept", "decline"] {
        let missing = request(
            &base,
            Method::POST,
            &invite_action_path(org.id, &unknown, action),
            &alice,
            None,
        )
        .await;
        assert_eq!(missing.status, reqwest::StatusCode::NOT_FOUND);
    }

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn operator_and_viewer_cannot_create_list_or_revoke() {
    let c = Scenario::new("authority");
    let org = c.org("authority");
    let support = c.department(&org, "Support");
    let manager = c.signer.token("manager1", &["manager"]);
    let operator = c.signer.token("operator1", &["operator"]);
    let viewer = c.signer.token("viewer1", &["viewer"]);
    let (base, disable) = serve(c.state()).await;

    for token in [&operator, &viewer] {
        let denied = request(
            &base,
            Method::POST,
            &department_invites_path(org.id, support.id),
            token,
            Some(json!({ "actor_id": actor("alice") })),
        )
        .await;
        assert_eq!(denied.status, reqwest::StatusCode::FORBIDDEN);

        let listed = request(
            &base,
            Method::GET,
            &department_invites_path(org.id, support.id),
            token,
            None,
        )
        .await;
        assert_eq!(listed.status, reqwest::StatusCode::FORBIDDEN);
    }

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    let invite = invite_id(&created);
    let revoke_path = format!(
        "{}/departments/{}/invites/{invite}",
        org_path(org.id),
        support.id
    );

    for token in [&operator, &viewer] {
        let denied = request(&base, Method::DELETE, &revoke_path, token, None).await;
        assert_eq!(denied.status, reqwest::StatusCode::FORBIDDEN);
    }

    let revoked = request(&base, Method::DELETE, &revoke_path, &manager, None).await;
    assert_eq!(revoked.status, reqwest::StatusCode::NO_CONTENT);

    let listed = request(
        &base,
        Method::GET,
        &department_invites_path(org.id, support.id),
        &manager,
        None,
    )
    .await;
    assert!(invites(&listed).is_empty());

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn duplicate_invite_and_existing_member_conflict() {
    let c = Scenario::new("conflict");
    let org = c.org("conflict");
    let support = c.department(&org, "Support");
    let manager = c.signer.token("manager1", &["manager"]);
    let (base, disable) = serve(c.state()).await;

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(created.status, reqwest::StatusCode::CREATED);

    let repeated = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(
        repeated.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        repeated.json
    );

    let replaced = request(
        &base,
        Method::PUT,
        &format!("{}/departments/{}/members", org_path(org.id), support.id),
        &manager,
        Some(json!({ "actor_ids": [actor("carol")] })),
    )
    .await;
    assert_eq!(
        replaced.status,
        reqwest::StatusCode::OK,
        "{}",
        replaced.json
    );

    let member = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, support.id),
        &manager,
        Some(json!({ "actor_id": actor("carol") })),
    )
    .await;
    assert_eq!(
        member.status,
        reqwest::StatusCode::CONFLICT,
        "{}",
        member.json
    );

    drop(disable);
    drop(base);
}

#[tokio::test]
async fn unknown_department_and_invite_are_not_found() {
    let c = Scenario::new("missing");
    let org = c.org("missing");
    let manager = c.signer.token("manager1", &["manager"]);
    let alice = c.signer.token("alice", &["operator"]);
    let unknown_department = DepartmentId::generate();
    let unknown_invite = DepartmentInviteId::generate().to_string();
    let (base, disable) = serve(c.state()).await;

    let listed = request(
        &base,
        Method::GET,
        &department_invites_path(org.id, unknown_department),
        &manager,
        None,
    )
    .await;
    assert_eq!(listed.status, reqwest::StatusCode::NOT_FOUND);

    let created = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, unknown_department),
        &manager,
        Some(json!({ "actor_id": actor("alice") })),
    )
    .await;
    assert_eq!(created.status, reqwest::StatusCode::NOT_FOUND);

    let revoked = request(
        &base,
        Method::DELETE,
        &format!(
            "{}/departments/{}/invites/{unknown_invite}",
            org_path(org.id),
            unknown_department
        ),
        &manager,
        None,
    )
    .await;
    assert_eq!(revoked.status, reqwest::StatusCode::NOT_FOUND);

    for action in ["accept", "decline"] {
        let missing = request(
            &base,
            Method::POST,
            &invite_action_path(org.id, &unknown_invite, action),
            &alice,
            None,
        )
        .await;
        assert_eq!(missing.status, reqwest::StatusCode::NOT_FOUND);
    }

    let mine = request(
        &base,
        Method::GET,
        &format!("{}/department-invites", org_path(org.id)),
        &alice,
        None,
    )
    .await;
    assert_eq!(mine.status, reqwest::StatusCode::OK);
    assert!(invites(&mine).is_empty());

    let invalid_body = request(
        &base,
        Method::POST,
        &department_invites_path(org.id, DepartmentId::generate()),
        &manager,
        Some(json!({ "actor_id": "  " })),
    )
    .await;
    assert_eq!(invalid_body.status, reqwest::StatusCode::BAD_REQUEST);

    drop(disable);
    drop(base);
}
