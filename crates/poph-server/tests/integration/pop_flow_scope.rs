use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{NewAgent, NewFlow, NewLibraryFile, NewOrg, Org, Page, Store};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "pop-harness";
const FLOW_SCOPE: &str = "popflow:editor";
const FLOW_AUDIENCE: &str = "pop-flow";
const PLATFORM_SCOPE: &str = "poph:platform";
const SUBJECT: &str = "usr_0123456789abcdef";
const SESSION: &str = "sid_01";
const GLOBAL_TOKEN: &str = "pophg_test-global-flow";
const GLOBAL_LABEL: &str = "flow-global";

const SCRIPT: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule, reschedule or cancel a technical visit.",
        not_when = "They only want to know the price or deadline, without asking for a visit.",
        examples = ["I wanted to schedule a visit", "can you come here tomorrow?"],
    ),
)

step(
    id = "collect",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
        field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True),
    ],
    actions = [
        action("confirm", "Complete data", requires = ["address", "period"], goes_to = "confirmation"),
        action("withdraw", "Client gave up", goes_to = end("withdrawal", result = "Client gave up")),
    ],
)

step(
    id = "confirmation",
    name = "Confirm visit",
    instruction = "Repeat the agreed address and period and ask the client to confirm.",
    actions = [
        action("ok", "Visit arranged", goes_to = end("completed", result = "Visit scheduled")),
    ],
)
"#;

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("hash argon2")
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
        let pair = ring::signature::Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("ed25519");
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

    fn token(&self, tenant: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        self.token_with(
            tenant,
            roles,
            scope,
            &[AUDIENCE],
            SUBJECT,
            Some(SESSION),
            300,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn token_with(
        &self,
        tenant: Option<&str>,
        roles: &[&str],
        scope: &[&str],
        audience: &[&str],
        subject: &str,
        session: Option<&str>,
        lifetime_seconds: i64,
    ) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": ISSUER,
            "aud": audience,
            "sub": subject,
            "roles": roles,
            "scope": scope,
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + lifetime_seconds,
        });
        if let Some(tenant) = tenant {
            claims["org_id"] = json!(tenant);
        }
        if let Some(session) = session {
            claims["sid"] = json!(session);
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
        platform_scopes: BTreeSet::from([PLATFORM_SCOPE.to_owned(), FLOW_SCOPE.to_owned()]),
        clock_skew_seconds: 60,
        levels: BTreeMap::from([
            ("viewer".to_owned(), AuthLevel::Read),
            ("operator".to_owned(), AuthLevel::Write),
            ("manager".to_owned(), AuthLevel::Write),
            ("admin".to_owned(), AuthLevel::Admin),
            ("owner".to_owned(), AuthLevel::Admin),
            ("service".to_owned(), AuthLevel::Write),
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct Scenario {
    base: String,
    client: Client,
    directory: PathBuf,
    store: Arc<Store>,
    signer: Signer,
    org_a: Org,
    org_b: Org,
    agent_a: poph_store::Agent,
    flow_a: poph_store::Flow,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-flow-scope-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data directory");

        let signer = Signer::new("key-1");
        let jwks = directory.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = external_config(jwks);
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: GLOBAL_LABEL.to_owned(),
            hash: hash_argon2(GLOBAL_TOKEN),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("open database"));
        let org_a = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org A".to_owned(),
                    slug: "org-a".to_owned(),
                    config_json: "{}".to_owned(),
                },
                Some("tenant-a".to_owned()),
            )
            .expect("org a");
        let org_b = store
            .orgs()
            .create_with_external_tenant(
                NewOrg {
                    name: "Org B".to_owned(),
                    slug: "org-b".to_owned(),
                    config_json: "{}".to_owned(),
                },
                Some("tenant-b".to_owned()),
            )
            .expect("org b");
        let agent_a = store
            .agents()
            .create(
                org_a.id,
                NewAgent {
                    name: "Agent A".to_owned(),
                    slug: "agent-a".to_owned(),
                    ..NewAgent::default()
                },
            )
            .expect("agent a");
        let flow_a = store
            .flows()
            .create(
                org_a.id,
                NewFlow {
                    slug: "flow_a".to_owned(),
                    name: "Flow A".to_owned(),
                    description: String::new(),
                    draft_source: String::new(),
                },
            )
            .expect("flow a");

        let state = Arc::new(ServerState::new(Arc::clone(&store), config).expect("server state"));
        let serving_state = state.as_ref().clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, serving_state, async {
                let _ = signal.await;
            })
            .await;
        });

        let base = format!("http://{address}");
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("http client");
        let scenario = Self {
            base,
            client,
            directory,
            store,
            signer,
            org_a,
            org_b,
            agent_a,
            flow_a,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
        let started_at = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started_at.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn token(&self, tenant: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        self.signer.token(tenant, roles, scope)
    }

    fn flow_token(&self, roles: &[&str]) -> String {
        self.signer.token_with(
            Some("tenant-a"),
            roles,
            &[FLOW_SCOPE],
            &[AUDIENCE, FLOW_AUDIENCE],
            SUBJECT,
            Some(SESSION),
            300,
        )
    }

    fn org_token(&self, org: &Org, secret: &str) -> String {
        let hash = hash_argon2(secret);
        let token = self
            .store
            .tokens()
            .create(Some(org.id), "org token", &hash)
            .expect("org token");
        format!("poph_{}_{}", token.id, secret)
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(method, self.url(path));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("http request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn raw_get(&self, path: &str, token: &str) -> StatusCode {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let address = self.base.strip_prefix("http://").expect("base address");
        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("raw connection");
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("raw write");
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.expect("raw read");
        let text = String::from_utf8_lossy(&response);
        let status = text
            .split_whitespace()
            .nth(1)
            .expect("raw status line")
            .to_owned();
        StatusCode::from_bytes(status.as_bytes()).expect("raw status code")
    }

    fn agent_version(&self) -> u64 {
        self.store
            .agents()
            .version(self.org_a.id, self.agent_a.id)
            .expect("agent version")
    }

    fn audit(&self) -> Vec<poph_store::AuditEntry> {
        self.store
            .audit()
            .list(self.org_a.id, Page::default())
            .expect("audit entries")
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[tokio::test]
async fn flow_credential_reads_the_contract_matrix_inside_its_tenant() {
    let scenario = Scenario::new("matrix").await;
    let token = scenario.flow_token(&["admin"]);
    let a = scenario.org_a.id.to_string();
    let b = scenario.org_b.id.to_string();
    let flow = scenario.flow_a.id.to_string();
    let agent = scenario.agent_a.id.to_string();
    let document = scenario
        .store
        .library()
        .create(
            scenario.org_a.id,
            NewLibraryFile {
                agent_id: scenario.agent_a.id,
                name: "Proposal.pdf".to_owned(),
                description: String::new(),
                mime: "application/pdf".to_owned(),
                size_bytes: 1024,
                sha256: "a".repeat(64),
                blob_path: format!("{}/{}", scenario.org_a.id, "a".repeat(64)),
            },
        )
        .expect("document")
        .id
        .to_string();

    let (status, body) = scenario
        .request(Method::GET, "/admin/v1/orgs", &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["items"][0]["id"], json!(a));

    for path in [
        format!("/admin/v1/orgs/{a}/flows"),
        format!("/admin/v1/orgs/{a}/flows/{flow}"),
        format!("/admin/v1/orgs/{a}/flows/{flow}/revisions"),
        format!("/admin/v1/orgs/{a}/agents"),
        format!("/admin/v1/orgs/{a}/departments"),
        format!("/admin/v1/orgs/{a}/agents/{agent}/flows"),
        format!("/admin/v1/orgs/{a}/documents"),
        format!("/admin/v1/orgs/{a}/documents/{document}"),
    ] {
        let (status, body) = scenario
            .request(Method::GET, &path, &token, None, None)
            .await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
    }
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/documents"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["items"][0]["id"], json!(document));

    let version = scenario.agent_version();
    let (status, body) = scenario
        .request(
            Method::PUT,
            &format!("/admin/v1/orgs/{a}/agents/{agent}/flows"),
            &token,
            Some(json!({ "flow_ids": [flow] })),
            Some(version),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "PUT agent flows: {body}");
    let audited = scenario
        .audit()
        .into_iter()
        .find(|entry| entry.action == "agent_flows_update")
        .expect("agent flows audit row");
    let expected_actor = format!("user:{SUBJECT}");
    assert_eq!(audited.actor_kind, "human");
    assert_eq!(audited.actor_id.as_deref(), Some(expected_actor.as_str()));

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/flows/format"),
            &token,
            Some(json!({ "source": SCRIPT })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "POST format: {body}");
    assert!(body["source"].as_str().is_some_and(|text| !text.is_empty()));

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/flows/authoring/project"),
            &token,
            Some(json!({ "source": SCRIPT })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "POST project: {body}");
    assert_eq!(body["status"], json!("valid"));

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{b}/flows"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "wrong tenant: {body}");
    assert_eq!(body["code"], json!("forbidden"));
}

#[tokio::test]
async fn flow_credential_is_denied_outside_the_contract_matrix() {
    let scenario = Scenario::new("denied").await;
    let token = scenario.flow_token(&["admin"]);
    let a = scenario.org_a.id.to_string();
    let b = scenario.org_b.id.to_string();
    let flow = scenario.flow_a.id.to_string();
    let agent = scenario.agent_a.id.to_string();
    let case = "019c2f4e-0000-7000-8000-0000000000aa";
    let run = "019c2f4e-0000-7000-8000-0000000000bb";
    let file = "019c2f4e-0000-7000-8000-0000000000cc";

    let denied = [
        (
            Method::POST,
            "/admin/v1/orgs".to_owned(),
            Some(json!({ "name": "Platform Org", "slug": "platform-org" })),
        ),
        (Method::POST, "/admin/v1/cluster/reload".to_owned(), None),
        (Method::GET, format!("/admin/v1/orgs/{a}/cases"), None),
        (
            Method::GET,
            format!("/admin/v1/orgs/{a}/cases/{case}"),
            None,
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/cases/{case}/flow-runs"),
            Some(json!({ "flow_id": flow })),
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/cases/{case}/flow-runs/{run}/actions"),
            Some(json!({ "action_id": "confirm" })),
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/cases/{case}/flow-runs/{run}/abandon"),
            None,
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/cases/{case}/close"),
            None,
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/flows"),
            Some(json!({ "source": SCRIPT })),
        ),
        (
            Method::PATCH,
            format!("/admin/v1/orgs/{a}/flows/{flow}"),
            Some(json!({ "name": "Renamed" })),
        ),
        (
            Method::DELETE,
            format!("/admin/v1/orgs/{a}/flows/{flow}"),
            None,
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/flows/{flow}/publish"),
            None,
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/flows/validate"),
            Some(json!({ "source": SCRIPT })),
        ),
        (
            Method::GET,
            format!("/admin/v1/orgs/{a}/flows/{flow}/preview"),
            None,
        ),
        (Method::GET, format!("/admin/v1/orgs/{a}/tokens"), None),
        (Method::POST, format!("/admin/v1/orgs/{a}/tokens"), None),
        (Method::GET, format!("/admin/v1/orgs/{a}/backup"), None),
        (Method::GET, format!("/admin/v1/orgs/{a}/products"), None),
        (Method::DELETE, format!("/admin/v1/orgs/{a}"), None),
        (
            Method::DELETE,
            format!("/admin/v1/orgs/{a}/agents/{agent}"),
            None,
        ),
        (Method::GET, format!("/admin/v1/orgs/{b}/flows"), None),
        (Method::GET, format!("/admin/v1/orgs/{b}/agents"), None),
        (Method::GET, format!("/admin/v1/orgs/{b}/documents"), None),
        (
            Method::GET,
            format!("/admin/v1/orgs/{a}/agents/{agent}/files/{file}/fields"),
            None,
        ),
        (
            Method::PUT,
            format!("/admin/v1/orgs/{a}/agents/{agent}/files/{file}/fields"),
            Some(json!({ "fields": [] })),
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{a}/agents/{agent}/files/{file}/fields/preview"),
            Some(json!({ "fields": [], "values": {} })),
        ),
        (Method::HEAD, format!("/admin/v1/orgs/{a}/flows"), None),
        (Method::HEAD, "/admin/v1/orgs".to_owned(), None),
    ];

    for (method, path, body) in denied {
        let (status, response) = scenario
            .request(method.clone(), &path, &token, body, Some(1))
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{method} {path} must be denied: {response}"
        );
        if !response.is_null() {
            assert_eq!(response["code"], json!("forbidden"), "{method} {path}");
        }
    }
}

#[tokio::test]
async fn flow_credential_needs_the_admin_intersection_without_platform_bypass() {
    let scenario = Scenario::new("admin").await;
    let a = scenario.org_a.id.to_string();
    let flow_route = format!("/admin/v1/orgs/{a}/flows");
    let org = format!("/admin/v1/orgs/{a}");

    for role in ["viewer", "operator"] {
        let token = scenario.flow_token(&[role]);
        let (status, body) = scenario
            .request(Method::GET, &flow_route, &token, None, None)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{role}: {body}");
    }

    let flow = scenario.flow_token(&["admin"]);
    let (status, body) = scenario
        .request(Method::GET, &flow_route, &flow, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = scenario
        .request(
            Method::POST,
            "/admin/v1/orgs",
            &flow,
            Some(json!({ "name": "Platform Org", "slug": "platform-org" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "platform bypass: {body}");

    let platform = scenario.token(Some("tenant-a"), &["admin"], &[PLATFORM_SCOPE]);
    let (status, body) = scenario
        .request(
            Method::POST,
            "/admin/v1/orgs",
            &platform,
            Some(json!({ "name": "Platform Org", "slug": "platform-org" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "existing platform: {body}");

    let admin = scenario.token(Some("tenant-a"), &["admin"], &[]);
    let (status, body) = scenario
        .request(
            Method::PATCH,
            &org,
            &admin,
            Some(json!({ "name": "Org A renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "existing admin: {body}");
    let (status, body) = scenario
        .request(
            Method::PATCH,
            &org,
            &scenario.flow_token(&["admin"]),
            Some(json!({ "name": "Org A renamed again" })),
            Some(2),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "flow out of matrix: {body}");
}

#[tokio::test]
async fn flow_credential_must_match_the_human_session_profile() {
    let scenario = Scenario::new("profile").await;
    let a = scenario.org_a.id.to_string();
    let route = format!("/admin/v1/orgs/{a}/flows");
    let signer = &scenario.signer;

    let valid = scenario.flow_token(&["admin"]);
    let (status, body) = scenario
        .request(Method::GET, &route, &valid, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "valid flow credential: {body}");

    let rejected = [
        (
            "incomplete audience",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE],
                SUBJECT,
                Some(SESSION),
                300,
            ),
        ),
        (
            "only the flow audience",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[FLOW_AUDIENCE],
                SUBJECT,
                Some(SESSION),
                300,
            ),
        ),
        (
            "extra audience",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE, "another-service"],
                SUBJECT,
                Some(SESSION),
                300,
            ),
        ),
        (
            "missing session",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                SUBJECT,
                None,
                300,
            ),
        ),
        (
            "blank session",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                SUBJECT,
                Some("   "),
                300,
            ),
        ),
        (
            "service principal",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                "client:abc123",
                Some(SESSION),
                300,
            ),
        ),
        (
            "mixed scope",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE, PLATFORM_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                SUBJECT,
                Some(SESSION),
                300,
            ),
        ),
        (
            "missing tenant",
            signer.token_with(
                None,
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                SUBJECT,
                Some(SESSION),
                300,
            ),
        ),
        (
            "expired inside the clock skew",
            signer.token_with(
                Some("tenant-a"),
                &["admin"],
                &[FLOW_SCOPE],
                &[AUDIENCE, FLOW_AUDIENCE],
                SUBJECT,
                Some(SESSION),
                -10,
            ),
        ),
    ];

    for (label, token) in rejected {
        let (status, body) = scenario
            .request(Method::GET, &route, &token, None, None)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}: {body}");
    }

    let unmapped = signer.token_with(
        Some("tenant-unknown"),
        &["admin"],
        &[FLOW_SCOPE],
        &[AUDIENCE, FLOW_AUDIENCE],
        SUBJECT,
        Some(SESSION),
        300,
    );
    let (status, body) = scenario
        .request(Method::GET, &route, &unmapped, None, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "unmapped tenant: {body}");

    let other_subject = signer.token_with(
        Some("tenant-a"),
        &["admin"],
        &[FLOW_SCOPE],
        &[AUDIENCE, FLOW_AUDIENCE],
        "usr_ffffffffffffffff",
        Some(SESSION),
        300,
    );
    let (status, body) = scenario
        .request(Method::GET, &route, &other_subject, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "another person: {body}");
}

#[tokio::test]
async fn existing_credentials_keep_their_prior_routes() {
    let scenario = Scenario::new("existing").await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);
    let org_token = scenario.org_token(&scenario.org_a, "org-secret");

    for (path, token) in [
        (format!("/admin/v1/orgs/{a}/agents"), org_token.as_str()),
        (format!("/admin/v1/orgs/{a}/flows"), org_token.as_str()),
        (format!("/admin/v1/orgs/{a}/agents"), viewer.as_str()),
        (format!("/admin/v1/orgs/{a}/flows"), viewer.as_str()),
    ] {
        let (status, body) = scenario
            .request(Method::GET, &path, token, None, None)
            .await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
    }

    let (status, body) = scenario
        .request(Method::GET, "/admin/v1/orgs", GLOBAL_TOKEN, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().map(Vec::len), Some(2));

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/flows"),
            &org_token,
            Some(json!({ "source": SCRIPT })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "org token create: {body}");

    let (status, body) = scenario
        .request(
            Method::PATCH,
            &format!("/admin/v1/orgs/{a}/agents/{}", scenario.agent_a.id),
            &viewer,
            Some(json!({ "name": "Renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "viewer write: {body}");
}

#[tokio::test]
async fn flow_credential_rejects_other_path_shapes() {
    let scenario = Scenario::new("shapes").await;
    let token = scenario.flow_token(&["admin"]);
    let a = scenario.org_a.id.to_string();
    let flow = scenario.flow_a.id.to_string();

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/flows"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    for path in [
        format!("/admin/v1/orgs/{a}/flows/"),
        format!("/admin/v1/orgs/{a}//flows"),
        format!("/admin/v1/orgs/{a}/Flows"),
        format!("/admin/v1/orgs/{a}/%66lows"),
        format!("/admin//v1/orgs/{a}/flows"),
    ] {
        let (status, body) = scenario
            .request(Method::GET, &path, &token, None, None)
            .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "{path} must not reach the route: {body}"
        );
    }

    for path in [
        format!("/admin/v1/orgs/{a}/flows/../cases"),
        format!("/admin/v1/orgs/{a}/flows/{flow}/revisions/../preview"),
    ] {
        let (status, body) = scenario
            .request(Method::GET, &path, &token, None, None)
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{path} must be fenced after normalization: {body}"
        );
    }

    let status = scenario
        .raw_get(&format!("/admin/v1/orgs/{a}/flows/../cases"), &token)
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a raw dot-segment path must not reach a Case route"
    );
    let status = scenario
        .raw_get(&format!("/admin/v1/orgs/{a}/flows/%2e%2e/cases"), &token)
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a raw encoded dot-segment path must not reach a Case route"
    );

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/flows/authoring/project/"),
            &token,
            Some(json!({ "source": SCRIPT })),
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a trailing slash must not reach the projection route: {body}"
    );

    for path in ["/healthz", "/admin/v1/openapi.json", "/admin/v1/ui-config"] {
        let (status, body) = scenario
            .request(Method::GET, path, &token, None, None)
            .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{path} is a public route outside the flow credential authorization: {body}"
        );
    }
}
