use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::StreamExt as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_server::ServerState;
use poph_store::{Agent, EVENT_AGENT_AVATAR, NewAgent, NewConversation, NewOrg, Org, Store};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig, MediaBackend, MediaS3Config};
use poph_types::{AgentId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::Client;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT_A: &str = "tenant-a";
const TENANT_B: &str = "tenant-b";
const PNG: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-clean.png");
const JPG: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-clean.jpg");
const WEBP: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-clean.webp");
const PNG_WIDE: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-wide.png");
const MAX_BYTES: usize = 2_097_152;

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
            ("admin".to_owned(), AuthLevel::Admin),
        ]),
        ..ExternalAuthConfig::default()
    }
}

struct Scenario {
    dir: PathBuf,
    store: Arc<Store>,
    config: HarnessConfig,
    signer: Signer,
    state: ServerState,
}

impl Scenario {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "poph-agent-avatars-{label}-{}-{n}",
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
        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config.clone()).expect("server state");
        Self {
            dir,
            store,
            config,
            signer,
            state,
        }
    }

    fn dead_state(&self, port: u16) -> ServerState {
        let mut config = self.config.clone();
        config.media.backend = MediaBackend::S3;
        config.media.s3 = Some(MediaS3Config {
            endpoint: format!("http://127.0.0.1:{port}"),
            bucket: "pop-harness-media-test".to_owned(),
            access_key_env: "POPH_AVA04_DEAD_ACCESS".to_owned(),
            secret_key_env: "POPH_AVA04_DEAD_SECRET".to_owned(),
            ..MediaS3Config::default()
        });
        ServerState::new(Arc::clone(&self.store), config).expect("server state")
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

    fn conversation(&self, org: &Org, agent: AgentId) -> poph_store::Conversation {
        self.store
            .conversations()
            .create(
                org.id,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "test".to_owned(),
                    external_peer: Some("peer-1".to_owned()),
                    target_department: None,
                },
            )
            .expect("creates the conversation")
    }

    async fn media_exists(&self, org: OrgId, sha: &str) -> bool {
        self.state
            .media()
            .exists_agent_avatar(org, sha)
            .await
            .expect("media exists check")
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

fn client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client")
}

fn avatar_path(org: OrgId, agent: AgentId) -> String {
    format!("/admin/v1/orgs/{org}/agents/{agent}/avatar")
}

fn agent_path(org: OrgId, agent: AgentId) -> String {
    format!("/admin/v1/orgs/{org}/agents/{agent}")
}

fn multipart_body(file_bytes: &[u8], border: Option<&str>) -> (Vec<u8>, String) {
    let boundary = "poph-avatar-test-boundary-0123456789";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"avatar.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(file_bytes);
    body.extend_from_slice(b"\r\n");
    if let Some(border) = border {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"border_color\"\r\n\r\n{border}\r\n")
                .as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (body, format!("multipart/form-data; boundary={boundary}"))
}

async fn body_json(response: reqwest::Response) -> (reqwest::StatusCode, Value) {
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let json = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json)
}

async fn put_avatar(
    base: &str,
    org: OrgId,
    agent: AgentId,
    token: &str,
    file_bytes: &[u8],
    border: Option<&str>,
    if_match: Option<&str>,
) -> (reqwest::StatusCode, Value) {
    let (body, content_type) = multipart_body(file_bytes, border);
    let mut request = client()
        .put(format!("{base}{}", avatar_path(org, agent)))
        .bearer_auth(token)
        .header(reqwest::header::CONTENT_TYPE, content_type)
        .body(body);
    if let Some(version) = if_match {
        request = request.header(reqwest::header::IF_MATCH, version);
    }
    body_json(request.send().await.expect("PUT avatar")).await
}

async fn get_avatar(
    base: &str,
    org: OrgId,
    agent: AgentId,
    token: &str,
    suffix: &str,
    if_none_match: Option<&str>,
) -> reqwest::Response {
    let mut request = client()
        .get(format!("{base}{}{suffix}", avatar_path(org, agent)))
        .bearer_auth(token);
    if let Some(etag) = if_none_match {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    request.send().await.expect("GET avatar")
}

async fn delete_avatar(
    base: &str,
    org: OrgId,
    agent: AgentId,
    token: &str,
    if_match: Option<&str>,
) -> (reqwest::StatusCode, Value) {
    let mut request = client()
        .delete(format!("{base}{}", avatar_path(org, agent)))
        .bearer_auth(token);
    if let Some(version) = if_match {
        request = request.header(reqwest::header::IF_MATCH, version);
    }
    body_json(request.send().await.expect("DELETE avatar")).await
}

async fn get_agent(
    base: &str,
    org: OrgId,
    agent: AgentId,
    token: &str,
) -> (reqwest::StatusCode, Value) {
    let response = client()
        .get(format!("{base}{}", agent_path(org, agent)))
        .bearer_auth(token)
        .send()
        .await
        .expect("GET agent");
    body_json(response).await
}

async fn patch_agent(
    base: &str,
    org: OrgId,
    agent: AgentId,
    token: &str,
    body: Value,
    if_match: Option<&str>,
) -> (reqwest::StatusCode, Value) {
    let mut request = client()
        .patch(format!("{base}{}", agent_path(org, agent)))
        .bearer_auth(token)
        .json(&body);
    if let Some(version) = if_match {
        request = request.header(reqwest::header::IF_MATCH, version);
    }
    body_json(request.send().await.expect("PATCH agent")).await
}

async fn get_json(base: &str, path: &str, token: &str) -> (reqwest::StatusCode, Value) {
    let response = client()
        .get(format!("{base}{path}"))
        .bearer_auth(token)
        .send()
        .await
        .expect("GET json");
    body_json(response).await
}

fn sanitized(bytes: &[u8]) -> poph_files::agent_avatar::SanitizedAvatar {
    poph_files::agent_avatar::validate_and_sanitize(bytes, MAX_BYTES, 2048).expect("valid image")
}

fn code_of(body: &Value) -> &str {
    body["code"].as_str().expect("error code")
}

#[tokio::test]
async fn upload_get_304_and_delete_round_trip() {
    let scenario = Scenario::new("roundtrip");
    let org = scenario.org("org-roundtrip", TENANT_A);
    let agent = scenario.agent(&org, "agent-roundtrip", "Roundtrip Agent");
    let token = scenario.token(org.id, "roundtrip");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(PNG);

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
    let (_, body) = body_json(response).await;
    assert_eq!(code_of(&body), "avatar_unavailable");

    let missing = AgentId::generate();
    let response = get_avatar(&base, org.id, missing, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
    let (_, body) = body_json(response).await;
    assert_eq!(code_of(&body), "not_found");

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(
        body["avatar_version"].as_str(),
        Some(expected.version.as_str())
    );
    assert_eq!(body["avatar_border_color"].as_str(), Some("teal"));
    assert_eq!(body["version"].as_u64(), Some(2));
    assert!(scenario.media_exists(org.id, &expected.sha256).await);

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let headers = response.headers();
    assert_eq!(headers["content-type"], "image/png");
    assert_eq!(
        headers["content-disposition"],
        "inline; filename=\"avatar\""
    );
    assert_eq!(headers["etag"], format!("\"{}\"", expected.version));
    assert_eq!(headers["cache-control"], "private, no-cache");
    assert_eq!(headers["vary"], "Authorization");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'none'; sandbox"
    );
    assert_eq!(headers["cross-origin-resource-policy"], "same-origin");
    let bytes = response.bytes().await.expect("avatar bytes");
    assert_eq!(&bytes[..], &expected.bytes[..]);

    let etag = format!("\"{}\"", expected.version);
    let response = get_avatar(&base, org.id, agent.id, &token, "", Some(&etag)).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_MODIFIED);
    assert_eq!(response.headers()["etag"], etag.as_str());

    let response = get_avatar(
        &base,
        org.id,
        agent.id,
        &token,
        &format!("?v={}", expected.version),
        None,
    )
    .await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(
        response.headers()["cache-control"],
        "private, max-age=31536000, immutable"
    );

    let response = get_avatar(&base, org.id, agent.id, &token, "?v=stale", None).await;
    assert_eq!(response.headers()["cache-control"], "private, no-cache");

    let (status, body) = delete_avatar(&base, org.id, agent.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body["avatar_version"].is_null(), "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("teal"));
    assert!(!scenario.media_exists(org.id, &expected.sha256).await);

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);

    let (status, body) = delete_avatar(&base, org.id, agent.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body["avatar_version"].is_null(), "{body}");
}

#[tokio::test]
async fn border_color_put_and_patch_paths() {
    let scenario = Scenario::new("border");
    let org = scenario.org("org-border", TENANT_A);
    let agent = scenario.agent(&org, "agent-border", "Border Agent");
    let token = scenario.token(org.id, "border");
    let (base, _off) = serve(scenario.state.clone()).await;

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("teal"));
    let version = body["version"].as_u64().expect("version");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &token,
        json!({"avatar_border_color": "amber"}),
        Some(&version.to_string()),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("amber"));
    let version = body["version"].as_u64().expect("version");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &token,
        json!({"avatar_border_color": ""}),
        Some(&version.to_string()),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body["avatar_border_color"].is_null(), "{body}");
    let version = body["version"].as_u64().expect("version");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &token,
        json!({"avatar_border_color": "blue"}),
        Some(&version.to_string()),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("blue"));
    let version = body["version"].as_u64().expect("version");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &token,
        json!({"avatar_border_color": "purple"}),
        Some(&version.to_string()),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code_of(&body), "validation_error");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &token,
        json!({"avatar_border_color": "cyan"}),
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::PRECONDITION_REQUIRED, "{body}");

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, JPG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("blue"));

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, WEBP, Some(""), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(body["avatar_border_color"].is_null(), "{body}");

    let (status, body) =
        put_avatar(&base, org.id, agent.id, &token, PNG, Some("violet"), None).await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(code_of(&body), "validation_error");

    let (status, body) =
        put_avatar(&base, org.id, agent.id, &token, PNG, Some("indigo"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["avatar_border_color"].as_str(), Some("indigo"));

    let created = client()
        .post(format!("{base}/admin/v1/orgs/{}/agents", org.id))
        .bearer_auth(&token)
        .json(&json!({"name": "Borderless Agent", "slug": "borderless-agent", "avatar_border_color": "teal"}))
        .send()
        .await
        .expect("POST agent");
    assert_eq!(created.status(), reqwest::StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn cross_org_identity_is_forbidden_on_every_avatar_method() {
    let scenario = Scenario::new("crossorg");
    let org_a = scenario.org("org-cross-a", TENANT_A);
    let org_b = scenario.org("org-cross-b", TENANT_B);
    let agent = scenario.agent(&org_a, "agent-cross", "Cross Agent");
    let token_a = scenario.token(org_a.id, "cross-a");
    let token_b = scenario.token(org_b.id, "cross-b");
    let (base, _off) = serve(scenario.state.clone()).await;

    let (status, body) = put_avatar(&base, org_a.id, agent.id, &token_a, PNG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let response = get_avatar(&base, org_a.id, agent.id, &token_b, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);

    let (status, body) = put_avatar(&base, org_a.id, agent.id, &token_b, JPG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert_eq!(code_of(&body), "forbidden");

    let (status, body) = delete_avatar(&base, org_a.id, agent.id, &token_b, None).await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");

    let response = get_avatar(&base, org_a.id, agent.id, &token_a, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
}

#[tokio::test]
async fn viewer_reads_but_cannot_write_avatar_or_border_color() {
    let scenario = Scenario::new("viewer");
    let org = scenario.org("org-viewer", TENANT_A);
    let agent = scenario.agent(&org, "agent-viewer", "Viewer Agent");
    let token = scenario.token(org.id, "viewer-admin");
    let viewer = scenario
        .signer
        .token("usr_0000000000000001", TENANT_A, &["viewer"]);
    let (base, _off) = serve(scenario.state.clone()).await;

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let version = body["version"].as_u64().expect("version");

    let response = get_avatar(&base, org.id, agent.id, &viewer, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    let (status, body) = put_avatar(&base, org.id, agent.id, &viewer, JPG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert_eq!(code_of(&body), "forbidden");

    let (status, body) = delete_avatar(&base, org.id, agent.id, &viewer, None).await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");

    let (status, body) = patch_agent(
        &base,
        org.id,
        agent.id,
        &viewer,
        json!({"avatar_border_color": "amber"}),
        Some(&version.to_string()),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
}

#[tokio::test]
async fn invalid_uploads_are_rejected_without_touching_the_agent() {
    let scenario = Scenario::new("invalid");
    let org = scenario.org("org-invalid", TENANT_A);
    let agent = scenario.agent(&org, "agent-invalid", "Invalid Agent");
    let token = scenario.token(org.id, "invalid");
    let (base, _off) = serve(scenario.state.clone()).await;
    let (_, before) = get_agent(&base, org.id, agent.id, &token).await;

    let svg: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"></svg>";
    let (status, body) = put_avatar(&base, org.id, agent.id, &token, svg, None, None).await;
    assert_eq!(
        status,
        reqwest::StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "{body}"
    );
    assert_eq!(code_of(&body), "file_type_not_accepted");

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, b"", None, None).await;
    assert_eq!(status, reqwest::StatusCode::BAD_REQUEST, "{body}");

    let oversized = vec![0x89u8; MAX_BYTES + 1];
    let (status, body) = put_avatar(&base, org.id, agent.id, &token, &oversized, None, None).await;
    assert_eq!(status, reqwest::StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(code_of(&body), "file_too_large");
    assert_eq!(body["details"]["limit_bytes"].as_u64(), Some(2_097_152));

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, &PNG[..40], None, None).await;
    assert_eq!(status, reqwest::StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(code_of(&body), "invalid_image");

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG_WIDE, None, None).await;
    assert_eq!(status, reqwest::StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(code_of(&body), "dimensions_too_large");

    let (_, after) = get_agent(&base, org.id, agent.id, &token).await;
    assert_eq!(after["version"], before["version"], "{after}");
    assert!(after["avatar_version"].is_null(), "{after}");

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
}

fn jpeg_with_exif() -> Vec<u8> {
    let marker: &[u8] = b"Exif\0\0EXIFSECRET123";
    let mut out = Vec::new();
    out.extend_from_slice(&JPG[..2]);
    let len = u16::try_from(marker.len() + 2).expect("segment length");
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(marker);
    out.extend_from_slice(&JPG[2..]);
    out
}

#[tokio::test]
async fn exif_metadata_never_reaches_the_stored_object() {
    let scenario = Scenario::new("exif");
    let org = scenario.org("org-exif", TENANT_A);
    let agent = scenario.agent(&org, "agent-exif", "Exif Agent");
    let token = scenario.token(org.id, "exif");
    let (base, _off) = serve(scenario.state.clone()).await;

    let raw = jpeg_with_exif();
    let expected = sanitized(&raw);
    let (status, body) = put_avatar(&base, org.id, agent.id, &token, &raw, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(
        body["avatar_version"].as_str(),
        Some(expected.version.as_str())
    );

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/jpeg");
    let bytes = response.bytes().await.expect("avatar bytes");
    assert_eq!(&bytes[..], &expected.bytes[..]);
    assert!(
        !bytes.windows(9).any(|chunk| chunk == b"EXIFSECRET"),
        "stored bytes carry no EXIF payload"
    );
    assert!(bytes.len() < raw.len());
}

#[tokio::test]
async fn shared_hash_survives_until_the_last_reference_goes() {
    let scenario = Scenario::new("refcount");
    let org = scenario.org("org-refcount", TENANT_A);
    let first = scenario.agent(&org, "agent-refcount-1", "Refcount One");
    let second = scenario.agent(&org, "agent-refcount-2", "Refcount Two");
    let token = scenario.token(org.id, "refcount");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(PNG);

    for agent in [&first, &second] {
        let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, None, None).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{body}");
        assert_eq!(
            body["avatar_version"].as_str(),
            Some(expected.version.as_str())
        );
    }
    assert!(scenario.media_exists(org.id, &expected.sha256).await);

    let (status, body) = delete_avatar(&base, org.id, first.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(scenario.media_exists(org.id, &expected.sha256).await);
    let response = get_avatar(&base, org.id, second.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    let (status, body) = delete_avatar(&base, org.id, second.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(!scenario.media_exists(org.id, &expected.sha256).await);
}

#[tokio::test]
async fn replacing_an_avatar_deletes_the_unreferenced_old_object() {
    let scenario = Scenario::new("replace");
    let org = scenario.org("org-replace", TENANT_A);
    let agent = scenario.agent(&org, "agent-replace", "Replace Agent");
    let token = scenario.token(org.id, "replace");
    let (base, _off) = serve(scenario.state.clone()).await;
    let png = sanitized(PNG);
    let jpg = sanitized(JPG);
    assert_ne!(png.sha256, jpg.sha256);

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(scenario.media_exists(org.id, &png.sha256).await);

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, JPG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert!(!scenario.media_exists(org.id, &png.sha256).await);
    assert!(scenario.media_exists(org.id, &jpg.sha256).await);
}

#[tokio::test]
async fn deleting_an_agent_cleans_its_unreferenced_avatar_object() {
    let scenario = Scenario::new("agentdelete");
    let org = scenario.org("org-agentdelete", TENANT_A);
    let first = scenario.agent(&org, "agent-delete-1", "Delete One");
    let second = scenario.agent(&org, "agent-delete-2", "Delete Two");
    let token = scenario.token(org.id, "agentdelete");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(PNG);

    for agent in [&first, &second] {
        let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, None, None).await;
        assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    }

    let response = client()
        .delete(format!("{base}{}", agent_path(org.id, first.id)))
        .bearer_auth(&token)
        .send()
        .await
        .expect("DELETE agent");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert!(scenario.media_exists(org.id, &expected.sha256).await);

    let response = client()
        .delete(format!("{base}{}", agent_path(org.id, second.id)))
        .bearer_auth(&token)
        .send()
        .await
        .expect("DELETE agent");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    assert!(!scenario.media_exists(org.id, &expected.sha256).await);
}

#[tokio::test]
async fn stale_if_match_answers_412_and_cleans_the_new_object() {
    let scenario = Scenario::new("stale");
    let org = scenario.org("org-stale", TENANT_A);
    let agent = scenario.agent(&org, "agent-stale", "Stale Agent");
    let token = scenario.token(org.id, "stale");
    let (base, _off) = serve(scenario.state.clone()).await;
    let png = sanitized(PNG);
    let jpg = sanitized(JPG);

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, JPG, None, Some("999")).await;
    assert_eq!(status, reqwest::StatusCode::PRECONDITION_FAILED, "{body}");
    assert_eq!(code_of(&body), "version_conflict");
    assert!(!scenario.media_exists(org.id, &jpg.sha256).await);
    assert!(scenario.media_exists(org.id, &png.sha256).await);

    let (status, body) = delete_avatar(&base, org.id, agent.id, &token, Some("999")).await;
    assert_eq!(status, reqwest::StatusCode::PRECONDITION_FAILED, "{body}");

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let bytes = response.bytes().await.expect("avatar bytes");
    assert_eq!(&bytes[..], &png.bytes[..]);
}

#[tokio::test]
async fn missing_blob_answers_404_avatar_unavailable() {
    let scenario = Scenario::new("missingblob");
    let org = scenario.org("org-missingblob", TENANT_A);
    let agent = scenario.agent(&org, "agent-missingblob", "Missing Blob Agent");
    let token = scenario.token(org.id, "missingblob");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(PNG);

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, None, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    scenario
        .state
        .media()
        .delete_agent_avatar(org.id, &expected.sha256)
        .await
        .expect("delete object directly");

    let response = get_avatar(&base, org.id, agent.id, &token, "", None).await;
    assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
    let (_, body) = body_json(response).await;
    assert_eq!(code_of(&body), "avatar_unavailable");
}

fn child_runs(test: &str, values: &[(&str, &str)]) -> bool {
    let marker = format!("POPH_AVA04_CHILD_{}", test.len());
    if std::env::var(&marker).as_deref() == Ok(test) {
        return true;
    }
    let exe = std::env::current_exe().expect("current test executable");
    let exact = format!("agent_avatars::{test}");
    let mut command = std::process::Command::new(exe);
    command.args(["--exact", &exact, "--nocapture"]);
    for (name, value) in values {
        command.env(name, value);
    }
    command.env(marker, test);
    let output = command.output().expect("child test process");
    assert!(
        output.status.success(),
        "child `{test}` failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

fn dead_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("address").port()
}

#[tokio::test]
async fn storage_down_put_answers_503_and_leaves_the_row_untouched() {
    if !child_runs(
        "storage_down_put_answers_503_and_leaves_the_row_untouched",
        &[
            ("POPH_AVA04_DEAD_ACCESS", "test-access"),
            ("POPH_AVA04_DEAD_SECRET", "test-secret"),
        ],
    ) {
        return;
    }
    let scenario = Scenario::new("down");
    let org = scenario.org("org-down", TENANT_A);
    let agent = scenario.agent(&org, "agent-down", "Down Agent");
    let token = scenario.token(org.id, "down");
    let state = scenario.dead_state(dead_port());
    assert!(state.media().is_s3());
    let (base, _off) = serve(state).await;

    let (_, before) = get_agent(&base, org.id, agent.id, &token).await;
    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(code_of(&body), "storage_unavailable");

    let (_, after) = get_agent(&base, org.id, agent.id, &token).await;
    assert_eq!(after["version"], before["version"], "{after}");
    assert!(after["avatar_version"].is_null(), "{after}");
    assert!(after["avatar_border_color"].is_null(), "{after}");

    let row = scenario
        .store
        .agents()
        .get(org.id, agent.id)
        .expect("agent row");
    assert_eq!(row.version, 1);
    assert!(row.avatar_sha256.is_none());
    assert!(row.avatar_border_color.is_none());

    let events = scenario
        .store
        .org_events()
        .list_since(org.id, None, 200)
        .expect("org events");
    assert!(
        !events.iter().any(|event| event.kind == EVENT_AGENT_AVATAR),
        "no avatar event without a stored avatar"
    );
}

#[tokio::test]
async fn avatar_changes_publish_the_agent_avatar_event_over_sse() {
    let scenario = Scenario::new("sse");
    let org = scenario.org("org-sse", TENANT_A);
    let agent = scenario.agent(&org, "agent-sse", "Sse Agent");
    let token = scenario.token(org.id, "sse");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(PNG);

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let events = scenario
        .store
        .org_events()
        .list_since(org.id, None, 200)
        .expect("org events");
    let event = events
        .iter()
        .find(|event| event.kind == EVENT_AGENT_AVATAR)
        .expect("agent.avatar event");
    assert!(event.conversation_id.is_none());
    let payload: Value = serde_json::from_str(&event.payload).expect("payload json");
    assert_eq!(
        payload["agent_id"].as_str(),
        Some(agent.id.to_string().as_str())
    );
    assert_eq!(
        payload["avatar_version"].as_str(),
        Some(expected.version.as_str())
    );
    assert_eq!(payload["avatar_border_color"].as_str(), Some("teal"));

    let response = client()
        .get(format!("{base}/admin/v1/orgs/{}/events", org.id))
        .bearer_auth(&token)
        .send()
        .await
        .expect("events stream");
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let mut stream = response.bytes_stream();
    let mut seen = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !seen.contains("\"kind\":\"agent.avatar\"") {
        assert!(
            std::time::Instant::now() < deadline,
            "the SSE stream did not deliver agent.avatar: {seen}"
        );
        let chunk = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("stream chunk in time")
            .expect("stream chunk")
            .expect("stream bytes");
        seen.push_str(&String::from_utf8_lossy(&chunk));
    }
    assert!(
        seen.contains(&format!("\"agent_id\":\"{}\"", agent.id)),
        "{seen}"
    );
    assert!(seen.contains("event: agent.avatar"), "{seen}");

    let (status, body) = delete_avatar(&base, org.id, agent.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let events = scenario
        .store
        .org_events()
        .list_since(org.id, None, 200)
        .expect("org events");
    let cleared: Vec<_> = events
        .iter()
        .filter(|event| event.kind == EVENT_AGENT_AVATAR)
        .collect();
    assert_eq!(cleared.len(), 2);
    let payload: Value = serde_json::from_str(&cleared[1].payload).expect("payload json");
    assert!(payload["avatar_version"].is_null(), "{payload}");
    assert_eq!(payload["avatar_border_color"].as_str(), Some("teal"));
}

#[tokio::test]
async fn conversations_carry_the_agent_avatar_fields_in_batch() {
    let scenario = Scenario::new("conversations");
    let org = scenario.org("org-conversations", TENANT_A);
    let with_avatar = scenario.agent(&org, "agent-conversations-1", "Conversations One");
    let plain = scenario.agent(&org, "agent-conversations-2", "Conversations Two");
    let token = scenario.token(org.id, "conversations");
    let (base, _off) = serve(scenario.state.clone()).await;
    let expected = sanitized(JPG);

    let (status, body) = put_avatar(
        &base,
        org.id,
        with_avatar.id,
        &token,
        JPG,
        Some("rose"),
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let first = scenario.conversation(&org, with_avatar.id);
    let second = scenario.conversation(&org, with_avatar.id);
    let other = scenario.conversation(&org, plain.id);

    let (status, body) = get_json(
        &base,
        &format!("/admin/v1/orgs/{}/conversations", org.id),
        &token,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let items = body["items"].as_array().expect("items");
    assert_eq!(items.len(), 3, "{body}");
    for conversation in [&first, &second] {
        let item = items
            .iter()
            .find(|item| item["id"].as_str() == Some(conversation.id.to_string().as_str()))
            .expect("conversation in the page");
        assert_eq!(
            item["agent_avatar_version"].as_str(),
            Some(expected.version.as_str()),
            "{item}"
        );
        assert_eq!(
            item["agent_avatar_border_color"].as_str(),
            Some("rose"),
            "{item}"
        );
        assert_eq!(
            item["agent_name"].as_str(),
            Some("Conversations One"),
            "{item}"
        );
    }
    let item = items
        .iter()
        .find(|item| item["id"].as_str() == Some(other.id.to_string().as_str()))
        .expect("plain conversation in the page");
    assert!(item["agent_avatar_version"].is_null(), "{item}");
    assert!(item["agent_avatar_border_color"].is_null(), "{item}");

    let (status, body) = get_json(
        &base,
        &format!("/admin/v1/orgs/{}/conversations/{}", org.id, first.id),
        &token,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(
        body["agent_avatar_version"].as_str(),
        Some(expected.version.as_str())
    );
    assert_eq!(body["agent_avatar_border_color"].as_str(), Some("rose"));
}

#[tokio::test]
async fn avatar_put_and_delete_are_audited() {
    let scenario = Scenario::new("audit");
    let org = scenario.org("org-audit", TENANT_A);
    let agent = scenario.agent(&org, "agent-audit", "Audit Agent");
    let token = scenario.token(org.id, "audit");
    let (base, _off) = serve(scenario.state.clone()).await;

    let (status, body) = put_avatar(&base, org.id, agent.id, &token, PNG, Some("teal"), None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let (status, body) = delete_avatar(&base, org.id, agent.id, &token, None).await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");

    let records = scenario
        .store
        .audit()
        .list(org.id, poph_store::Page::default())
        .expect("audit records");
    let updates: Vec<_> = records
        .iter()
        .filter(|record| {
            record.entity == "agent"
                && record.action == "update"
                && record.entity_id.as_deref() == Some(agent.id.to_string().as_str())
        })
        .collect();
    assert_eq!(
        updates.len(),
        2,
        "one audit record per avatar write: {records:?}"
    );
    for record in &updates {
        assert_eq!(record.actor_kind, "admin_token");
        assert!(!format!("{record:?}").contains(&token));
    }
}
