use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_server::auth::{Identity, authenticate};
use poph_store::{NewAgent, NewConversation, NewOrg, Org, Page, Store};
use poph_types::HarnessConfig;
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const GLOBAL_TOKEN: &str = "pophg_test-global-external";
const GLOBAL_LABEL: &str = "teste";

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

    fn token(&self, subject: &str, org: Option<&str>, roles: &[&str], scope: &[&str]) -> String {
        self.token_with_name(subject, None, org, roles, scope)
    }

    fn token_with_name(
        &self,
        subject: &str,
        name: Option<&str>,
        org: Option<&str>,
        roles: &[&str],
        scope: &[&str],
    ) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "roles": roles,
            "scope": scope,
            "sid": "sid_01",
            "amr": ["pwd"],
            "jti": "jti_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 300,
        });
        if let Some(org) = org {
            claims["org_id"] = json!(org);
        }
        if let Some(name) = name {
            claims["name"] = json!(name);
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn external_config(jwks_file: PathBuf, platform_scopes: BTreeSet<String>) -> ExternalAuthConfig {
    ExternalAuthConfig {
        issuer: ISSUER.to_owned(),
        audience: AUDIENCE.to_owned(),
        jwks_file: Some(jwks_file),
        platform_scopes,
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
    store: std::sync::Arc<Store>,
    state: std::sync::Arc<ServerState>,
    signer: Signer,
    org_a: Org,
    org_b: Org,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str, mode: AuthMode) -> Self {
        Self::new_with(label, mode, |_| {}).await
    }

    async fn new_with_platform_scopes(
        label: &str,
        mode: AuthMode,
        platform_scopes: BTreeSet<String>,
    ) -> Self {
        Self::new_with(label, mode, move |config| {
            config.auth.external.platform_scopes = platform_scopes;
        })
        .await
    }

    async fn new_with_name_claim(label: &str, mode: AuthMode, name_claim: &str) -> Self {
        let name_claim = name_claim.to_owned();
        Self::new_with(label, mode, move |config| {
            config.auth.external.name_claim = name_claim;
        })
        .await
    }

    async fn new_with(
        label: &str,
        mode: AuthMode,
        adjust: impl FnOnce(&mut HarnessConfig),
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-external-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data directory");

        let signer = Signer::new("key-1");
        let jwks = directory.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7480;
        config.auth.mode = mode;
        config.auth.external = external_config(jwks, BTreeSet::from(["poph:platform".to_owned()]));
        adjust(&mut config);
        if mode == AuthMode::TokenAndExternal {
            config.admin.global_tokens = vec![GlobalTokenConfig {
                label: GLOBAL_LABEL.to_owned(),
                hash: hash_argon2(GLOBAL_TOKEN),
            }];
        }
        config.validate().expect("valid configuration");

        let store = std::sync::Arc::new(Store::open(&config).expect("open database"));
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

        let state = std::sync::Arc::new(
            ServerState::new(std::sync::Arc::clone(&store), config).expect("server state"),
        );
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
            state,
            signer,
            org_a,
            org_b,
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
        self.signer
            .token("usr_0123456789abcdef", tenant, roles, scope)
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
async fn external_identity_reads_and_writes_its_own_org() {
    let scenario = Scenario::new("own-org", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let operator = scenario.token(Some("tenant-a"), &["operator"], &[]);
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = scenario
        .request(
            Method::PATCH,
            &format!("/admin/v1/orgs/{a}"),
            &operator,
            Some(json!({ "name": "Org A renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], json!("Org A renamed"));
}

#[tokio::test]
async fn external_identity_is_denied_in_another_org() {
    let scenario = Scenario::new("other-org", AuthMode::External).await;
    let b = scenario.org_b.id.to_string();
    let operator = scenario.token(Some("tenant-a"), &["operator"], &[]);

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{b}/agents"),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = scenario
        .request(
            Method::PATCH,
            &format!("/admin/v1/orgs/{b}"),
            &operator,
            Some(json!({ "name": "Org B renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn external_mode_requires_a_token_and_refuses_admin_tokens() {
    let scenario = Scenario::new("no-token", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let route = format!("/admin/v1/orgs/{a}/agents");

    let (status, _) = scenario.request(Method::GET, &route, "", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let valid_admin_token = scenario.org_token(&scenario.org_a, "valid-secret");
    let (status, _) = scenario
        .request(Method::GET, &route, &valid_admin_token, None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = scenario
        .request(Method::GET, &route, "poph_abcd_secret", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = scenario
        .request(Method::GET, &route, "pophg_any", None, None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn external_create_org_follows_the_configured_platform_scopes() {
    let unconfigured =
        Scenario::new_with_platform_scopes("platform-off", AuthMode::External, BTreeSet::new())
            .await;
    let platform = unconfigured.token(Some("tenant-a"), &["viewer"], &["poph:platform"]);

    let (status, body) = unconfigured
        .request(
            Method::POST,
            "/admin/v1/orgs",
            &platform,
            Some(json!({ "name": "New", "slug": "new-without-configuration" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let configured = Scenario::new("platform", AuthMode::External).await;
    let operator = configured.token(Some("tenant-a"), &["operator"], &[]);
    let platform = configured.token(Some("tenant-a"), &["viewer"], &["poph:platform"]);

    let (status, body) = configured
        .request(
            Method::POST,
            "/admin/v1/orgs",
            &operator,
            Some(json!({ "name": "New", "slug": "new-without-scope" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let (status, body) = configured
        .request(
            Method::POST,
            "/admin/v1/orgs",
            &platform,
            Some(json!({ "name": "New", "slug": "new-with-scope" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["slug"], json!("new-with-scope"));
}

#[tokio::test]
async fn viewer_reads_but_cannot_mutate() {
    let scenario = Scenario::new("viewer", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, _) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/agents"),
            &viewer,
            Some(json!({ "name": "Agente" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn viewer_reads_org_integrations_but_cannot_write_them() {
    let scenario = Scenario::new("viewer-integrations", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);
    let agent = scenario
        .store
        .agents()
        .create(
            scenario.org_a.id,
            NewAgent {
                name: "Agent".to_owned(),
                slug: "agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("agent")
        .id;
    let integration = scenario
        .store
        .create_integration(
            scenario.org_a.id,
            agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
        )
        .expect("integration")
        .id;
    let collection = format!("/admin/v1/orgs/{a}/integrations");
    let item = format!("{collection}/{integration}");
    let (status, body) = scenario
        .request(Method::GET, &collection, &viewer, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0]["id"], integration);
    assert_eq!(body["items"][0]["agent_id"], agent.to_string());
    let (status, body) = scenario
        .request(Method::GET, &item, &viewer, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["agent_id"], agent.to_string());
    for (method, path, body, if_match) in [
        (
            Method::POST,
            collection.clone(),
            Some(json!({"kind": "whatsapp"})),
            None,
        ),
        (
            Method::PATCH,
            item.clone(),
            Some(json!({"status": "inactive"})),
            Some(1),
        ),
        (Method::DELETE, item.clone(), None, None),
        (
            Method::POST,
            format!("{item}/whatsapp/qrcode"),
            None,
            Some(1),
        ),
        (
            Method::POST,
            format!("{item}/whatsapp/disconnect"),
            None,
            Some(1),
        ),
    ] {
        let (status, response) = scenario
            .request(method.clone(), &path, &viewer, body, if_match)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {response}");
    }
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("{item}/whatsapp/state"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

#[tokio::test]
async fn viewer_cannot_reopen_a_closed_conversation_by_message_or_file() {
    let scenario = Scenario::new("viewer-closed", AuthMode::External).await;
    let org = scenario.org_a.clone();
    let agent = scenario
        .store
        .agents()
        .create(
            org.id,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");
    let conversation = scenario
        .store
        .conversations()
        .create(
            org.id,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999999999".to_owned()),
                target_department: None,
            },
        )
        .expect("creates the conversation");
    scenario
        .store
        .conversations()
        .close_by_agent(org.id, conversation.id, agent.id, "done".to_owned())
        .expect("closes the conversation");

    let count = |sql: &str, parameter: &str| -> i64 {
        let conn =
            rusqlite::Connection::open(scenario.store.harness_path()).expect("opens the file");
        conn.query_row(sql, [parameter], |row| row.get(0))
            .expect("counts")
    };
    let messages_before = count(
        "SELECT count(*) FROM messages WHERE conversation_id = ?1",
        &conversation.id.to_string(),
    );
    let audit_before = count(
        "SELECT count(*) FROM audit_log WHERE org_id = ?1",
        &org.id.to_string(),
    );
    let events_before = count(
        "SELECT count(*) FROM org_events WHERE org_id = ?1",
        &org.id.to_string(),
    );

    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);
    let base = format!(
        "/admin/v1/orgs/{}/conversations/{}",
        org.id, conversation.id
    );

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("{base}/messages"),
            &viewer,
            Some(json!({"text": "I am back", "client_message_id": "viewer-reopen"})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let boundary = "viewer-closed-boundary";
    let payload = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"client_message_id\"\r\n\r\nviewer-file\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--{boundary}--\r\n"
    );
    let file_response = scenario
        .client
        .post(scenario.url(&format!("{base}/files")))
        .bearer_auth(&viewer)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(payload)
        .send()
        .await
        .expect("http request");
    assert_eq!(file_response.status(), StatusCode::FORBIDDEN);

    assert_eq!(
        count(
            "SELECT count(*) FROM messages WHERE conversation_id = ?1",
            &conversation.id.to_string()
        ),
        messages_before,
        "the viewer wrote no message"
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM audit_log WHERE org_id = ?1",
            &org.id.to_string()
        ),
        audit_before,
        "the viewer wrote no audit row"
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM org_events WHERE org_id = ?1",
            &org.id.to_string()
        ),
        events_before,
        "the viewer wrote no org event"
    );
    let later = scenario
        .store
        .conversations()
        .get(org.id, conversation.id)
        .expect("reads the conversation");
    assert_eq!(later.status, poph_store::ConversationStatus::Closed);
}

#[tokio::test]
async fn operator_reads_usage_but_cannot_manage_tokens() {
    let scenario = Scenario::new("admin-routes", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let operator = scenario.token(Some("tenant-a"), &["operator"], &[]);

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/usage/tokens?from=0&to=1"),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/tokens"),
            &operator,
            Some(json!({ "label": "usage token" })),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn external_org_admin_manages_own_org_mcp_keys() {
    let scenario = Scenario::new("mcp-admin", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let b = scenario.org_b.id.to_string();
    let admin = scenario.token(Some("tenant-a"), &["admin"], &[]);
    let operator = scenario.token(Some("tenant-a"), &["operator"], &[]);

    let mut created = Value::Null;
    for level in ["read", "write", "admin"] {
        let (status, body) = scenario
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{a}/tokens"),
                &admin,
                Some(json!({
                    "label": format!("external mcp {level}"),
                    "access_level": level,
                    "audience": "mcp"
                })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{level}: {body}");
        assert_eq!(body["token"]["access_level"], level);
        assert_eq!(body["token"]["audience"], "mcp");
        if level == "read" {
            created = body;
        }
    }
    let created_id = created["token"]["id"].as_str().expect("token id");

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/tokens"),
            &operator,
            Some(json!({"label": "operator mcp", "audience": "mcp", "access_level": "read"})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "operator create: {body}");

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{a}/tokens"),
            &admin,
            Some(json!({"label": "api token"})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "api audience: {body}");

    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{b}/tokens"),
            &admin,
            Some(json!({"label": "foreign mcp", "audience": "mcp"})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "foreign create: {body}");

    let (status, body) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{b}/tokens/{created_id}"),
            &admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "foreign revoke: {body}");

    let (status, body) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{a}/tokens/{created_id}"),
            &operator,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "operator revoke: {body}");

    let (status, body) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{a}/tokens/{created_id}"),
            &admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "own-org revoke: {body}");

    let api = scenario
        .store
        .tokens()
        .create(
            Some(scenario.org_a.id),
            "api seed",
            &hash_argon2("secret-api"),
        )
        .expect("api token");
    let (status, body) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{a}/tokens/{}", api.id),
            &admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "api revoke: {body}");
}

#[tokio::test]
async fn unmapped_role_is_denied() {
    let scenario = Scenario::new("unmapped", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let guest = scenario.token(Some("tenant-a"), &["guest"], &[]);

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}"),
            &guest,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn audit_records_the_user_subject() {
    let scenario = Scenario::new("audit", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let operator = scenario.token(Some("tenant-a"), &["operator"], &[]);

    let (status, body) = scenario
        .request(
            Method::PATCH,
            &format!("/admin/v1/orgs/{a}"),
            &operator,
            Some(json!({ "name": "Org A renamed" })),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let records = scenario
        .store
        .audit()
        .list(scenario.org_a.id, Page::default())
        .expect("audit records");
    let record = records
        .iter()
        .find(|record| record.entity == "org" && record.action == "update")
        .expect("org update audited");
    assert_eq!(
        record.actor_id.as_deref(),
        Some("user:usr_0123456789abcdef")
    );
}

#[tokio::test]
async fn orgs_list_returns_only_the_identity_org() {
    let scenario = Scenario::new("list", AuthMode::External).await;
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);

    let (status, body) = scenario
        .request(Method::GET, "/admin/v1/orgs", &viewer, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(scenario.org_a.id.to_string()));
}

#[tokio::test]
async fn identity_without_org_and_without_platform_is_denied() {
    let scenario = Scenario::new("no-org", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let admin = scenario.token(None, &["admin"], &[]);

    let (status, _) = scenario
        .request(Method::GET, "/admin/v1/orgs", &admin, None, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}"),
            &admin,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn token_and_external_accepts_both_origins() {
    let scenario = Scenario::new("both", AuthMode::TokenAndExternal).await;
    let a = scenario.org_a.id.to_string();
    let external = scenario.token(Some("tenant-a"), &["viewer"], &[]);
    let org_token = scenario.org_token(&scenario.org_a, "secret-external");

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &external,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &org_token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = scenario
        .request(Method::GET, "/admin/v1/orgs", GLOBAL_TOKEN, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"].as_array().map(Vec::len), Some(2));
}

#[tokio::test]
async fn token_without_name_authenticates_without_a_name() {
    let scenario = Scenario::new("name-absent", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.token(Some("tenant-a"), &["viewer"], &[]);

    let identity = authenticate(&viewer, &scenario.state)
        .await
        .expect("authenticates");
    match identity {
        Identity::External { subject, name, .. } => {
            assert_eq!(subject, "usr_0123456789abcdef");
            assert_eq!(name, None);
        }
        other => panic!("expected an external identity, got {other:?}"),
    }

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn token_with_name_exposes_it_on_the_external_identity() {
    let scenario = Scenario::new("name-present", AuthMode::External).await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.signer.token_with_name(
        "usr_0123456789abcdef",
        Some("Ana Souza"),
        Some("tenant-a"),
        &["viewer"],
        &[],
    );

    let identity = authenticate(&viewer, &scenario.state)
        .await
        .expect("authenticates");
    match identity {
        Identity::External { subject, name, .. } => {
            assert_eq!(subject, "usr_0123456789abcdef");
            assert_eq!(name.as_deref(), Some("Ana Souza"));
        }
        other => panic!("expected an external identity, got {other:?}"),
    }

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn empty_name_claim_disables_reading_the_name() {
    let scenario = Scenario::new_with_name_claim("name-off", AuthMode::External, "").await;
    let a = scenario.org_a.id.to_string();
    let viewer = scenario.signer.token_with_name(
        "usr_0123456789abcdef",
        Some("Ana Souza"),
        Some("tenant-a"),
        &["viewer"],
        &[],
    );

    let identity = authenticate(&viewer, &scenario.state)
        .await
        .expect("authenticates");
    match identity {
        Identity::External { name, .. } => assert_eq!(name, None),
        other => panic!("expected an external identity, got {other:?}"),
    }

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{a}/agents"),
            &viewer,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
