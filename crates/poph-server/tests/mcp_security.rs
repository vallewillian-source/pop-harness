mod common;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::http::Method;
use axum::response::IntoResponse;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::mcp::{Scenario, discover_body, tool_call_body};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_mcp::catalogue::spec::{ArgMapping, Effect, ToolSpec, Toolset};
use poph_store::{Audience, ExternalActions, Level, NewOrg, Page};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use reqwest::StatusCode;
use ring::signature::KeyPair as _;
use rmcp::ClientHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ClientCapabilities, ClientConfig, ElicitRequestParams,
    ElicitResult, ElicitationAction, ErrorData as McpError, Implementation, ProtocolVersion,
    ResultType,
};
use rmcp::service::{RequestContext, RoleClient};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Map, Value, json};
use tracing_subscriber::prelude::*;

const EXTERNAL_ISSUER: &str = "https://auth.example.test";
const EXTERNAL_AUDIENCE: &str = "test-harness";
const EXTERNAL_TENANT: &str = "mcp-security-tenant";

fn test_specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "test_status",
            "Test status",
            "Reads the instance health.",
            Toolset::Org,
            Method::GET,
            "/healthz",
            Effect::Read,
        ),
        ToolSpec::new(
            "test_org",
            "Test org get",
            "Reads one organization by id.",
            Toolset::Org,
            Method::GET,
            "/admin/v1/orgs/{org_id}",
            Effect::Read,
        )
        .with_args(ArgMapping::new().with_path(["org_id"])),
        ToolSpec::new(
            "test_write",
            "Test write",
            "Creates a department.",
            Toolset::Org,
            Method::POST,
            "/admin/v1/orgs/{org_id}/departments",
            Effect::Write,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]).with_body(["name"])),
        ToolSpec::new(
            "test_external",
            "Test external",
            "Creates a category with an external effect.",
            Toolset::Org,
            Method::POST,
            "/admin/v1/orgs/{org_id}/categories",
            Effect::External,
        )
        .with_args(ArgMapping::new().with_path(["org_id"]).with_body(["name"])),
        ToolSpec::new(
            "test_admin",
            "Test admin token delete",
            "Deletes an administrator token.",
            Toolset::Org,
            Method::DELETE,
            "/admin/v1/orgs/{org_id}/tokens/{token_id}",
            Effect::Destructive,
        )
        .with_args(ArgMapping::new().with_path(["org_id", "token_id"])),
    ]
}

fn transport_config(
    url: &str,
    token: &str,
    headers: &[(&str, &str)],
) -> StreamableHttpClientTransportConfig {
    let mut custom = HashMap::new();
    for (name, value) in headers {
        custom.insert(
            name.parse().expect("header name"),
            value.parse().expect("header value"),
        );
    }
    StreamableHttpClientTransportConfig::with_uri(url.to_string())
        .auth_header(token.to_string())
        .custom_headers(custom)
}

async fn connect_plain(
    url: &str,
    token: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    ClientConfig::default()
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(transport_config(url, token, &[])),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("client connection")
}

async fn connect_handler<H: ClientHandler>(
    url: &str,
    token: &str,
    handler: H,
) -> rmcp::service::RunningService<rmcp::RoleClient, H> {
    handler
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(transport_config(url, token, &[])),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("handler connection")
}

fn arguments(pairs: &[(&str, Value)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    map
}

fn text_of(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .first()
        .and_then(|block| block.as_text())
        .map(|text| text.text.clone())
        .unwrap_or_default()
}

fn category_names(scenario: &Scenario, org: poph_types::OrgId) -> Vec<String> {
    scenario
        .store
        .categories()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("categories")
        .into_iter()
        .map(|category| category.name)
        .collect()
}

#[derive(Clone)]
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

    fn token(&self, subject: &str, roles: &[&str]) -> String {
        self.token_with_org(subject, roles, Some(EXTERNAL_TENANT))
    }

    fn token_without_org(&self, subject: &str, roles: &[&str]) -> String {
        self.token_with_org(subject, roles, None)
    }

    fn token_with_org(&self, subject: &str, roles: &[&str], tenant: Option<&str>) -> String {
        self.token_with_org_scopes(subject, roles, tenant, &[])
    }

    fn token_with_org_scopes(
        &self,
        subject: &str,
        roles: &[&str],
        tenant: Option<&str>,
        scopes: &[&str],
    ) -> String {
        let issued_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("clock")
            .as_secs() as i64;
        let mut claims = json!({
            "iss": EXTERNAL_ISSUER,
            "aud": [EXTERNAL_AUDIENCE],
            "sub": subject,
            "roles": roles,
            "scope": scopes,
            "sid": "sid_01",
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 320,
        });
        if let Some(tenant) = tenant {
            claims["org_id"] = json!(tenant);
        }
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

#[derive(Clone)]
struct ConfirmClient {
    info: ClientConfig,
    action: ElicitationAction,
    seen: Arc<Mutex<Vec<String>>>,
}

impl ConfirmClient {
    fn new(action: ElicitationAction) -> (Self, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let capabilities = ClientCapabilities::builder().enable_elicitation().build();
        let info = ClientConfig::new(capabilities, Implementation::new("confirm-client", "1.0.0"))
            .with_protocol_version(ProtocolVersion::V_2026_07_28);
        (
            Self {
                info,
                action,
                seen: Arc::clone(&seen),
            },
            seen,
        )
    }
}

impl ClientHandler for ConfirmClient {
    fn get_info(&self) -> ClientConfig {
        self.info.clone()
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, McpError> {
        if let ElicitRequestParams::FormElicitationParams { message, .. } = request {
            self.seen.lock().expect("seen lock").push(message);
        }
        match &self.action {
            ElicitationAction::Accept => {
                Ok(ElicitResult::new(ElicitationAction::Accept)
                    .with_content(json!({"confirm": true})))
            }
            other => Ok(ElicitResult::new(other.clone())),
        }
    }
}

async fn start_security_scenario(
    label: &str,
    configure: impl FnOnce(&mut poph_types::HarnessConfig, &std::path::Path),
) -> Scenario {
    Scenario::spawn(label, Some(test_specs()), configure).await
}

#[tokio::test]
async fn missing_and_bad_tokens_get_challenge_and_mcp_key_is_rejected_on_rest() {
    let scenario = start_security_scenario("auth", |_, _| {}).await;
    let org = scenario.org("auth-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let expected_challenge = format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"mcp:read\"",
        scenario.base
    );

    let missing = scenario
        .raw_mcp(Method::POST, None, None, Some(discover_body()), None)
        .await;
    assert_eq!(missing.status(), 401);
    assert_eq!(
        missing.headers()["www-authenticate"]
            .to_str()
            .expect("header"),
        expected_challenge
    );

    let bad = scenario
        .raw_mcp(
            Method::POST,
            Some("poph_00000000-0000-7000-8000-000000000000_wrong"),
            None,
            Some(discover_body()),
            None,
        )
        .await;
    assert_eq!(bad.status(), 401);
    assert_eq!(
        bad.headers()["www-authenticate"].to_str().expect("header"),
        expected_challenge
    );

    let mcp_key = scenario.token(Some(org), "mcp-read", Some(Level::Read), Audience::Mcp);
    let accepted = scenario
        .raw_mcp(
            Method::POST,
            Some(&mcp_key),
            None,
            Some(discover_body()),
            None,
        )
        .await;
    assert_eq!(accepted.status(), 200);
    let body: Value = accepted.json().await.expect("discover json");
    assert_eq!(body["result"]["resultType"], json!("complete"));

    let (rest_status, rest_body) = scenario
        .rest(Method::GET, &format!("/admin/v1/orgs/{org}"), &mcp_key)
        .await;
    assert_eq!(rest_status, StatusCode::UNAUTHORIZED, "{rest_body}");
}

#[tokio::test]
async fn external_jwt_is_accepted_with_its_role_level() {
    let signer = Signer::new("key-1");
    let scenario = start_security_scenario("external", |config, folder| {
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        config.admin.global_tokens.clear();
        config.auth.mode = AuthMode::External;
        config.auth.external = ExternalAuthConfig {
            issuer: EXTERNAL_ISSUER.to_owned(),
            audience: EXTERNAL_AUDIENCE.to_owned(),
            jwks_file: Some(jwks),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("admin".to_owned(), AuthLevel::Admin),
            ]),
            ..ExternalAuthConfig::default()
        };
    })
    .await;
    let org = scenario
        .store
        .orgs()
        .create_with_external_tenant(
            NewOrg {
                name: "External Org".to_owned(),
                slug: "external-org".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some(EXTERNAL_TENANT.to_owned()),
        )
        .expect("external org")
        .id;
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());

    let operator = signer.token("alice", &["operator"]);
    let client = connect_plain(&scenario.mcp_url(None), &operator).await;
    let tools = client.list_tools(None).await.expect("tools/list");
    assert!(tools.tools.iter().any(|tool| tool.name == "test_write"));
    let created = client
        .call_tool(
            CallToolRequestParams::new("test_write")
                .with_arguments(arguments(&[("name", json!("external-dept"))])),
        )
        .await
        .expect("write through external identity");
    assert_eq!(created.is_error, Some(false));
    client.cancel().await.expect("cancel");

    let viewer = signer.token("bob", &["viewer"]);
    let denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&viewer),
            None,
            Some(tool_call_body(
                2,
                "test_write",
                json!({"name": "viewer-dept"}),
            )),
            None,
        )
        .await;
    assert_eq!(denied.status(), 403);
    assert_eq!(
        denied.headers()["www-authenticate"]
            .to_str()
            .expect("header"),
        "Bearer error=\"insufficient_scope\", scope=\"mcp:write\""
    );
}

#[tokio::test]
async fn level_denial_uses_authz_required_level_and_read_only_filter() {
    let scenario = start_security_scenario("levels", |_, _| {}).await;
    let org = scenario.org("levels-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let read = scenario.token(Some(org), "level-read", Some(Level::Read), Audience::Mcp);
    let write = scenario.token(Some(org), "level-write", Some(Level::Write), Audience::Mcp);

    let denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&read),
            None,
            Some(tool_call_body(
                2,
                "test_write",
                json!({"name": "denied-dept"}),
            )),
            None,
        )
        .await;
    assert_eq!(denied.status(), 403);
    assert_eq!(
        denied.headers()["www-authenticate"]
            .to_str()
            .expect("header"),
        "Bearer error=\"insufficient_scope\", scope=\"mcp:write\""
    );
    let body: Value = denied.json().await.expect("error json");
    assert_eq!(body["error"]["data"]["error"], json!("insufficient_scope"));
    assert_eq!(body["error"]["data"]["required_scope"], json!("mcp:write"));
    assert!(
        scenario
            .store
            .departments()
            .list(
                org,
                Page {
                    after: None,
                    limit: 100
                }
            )
            .expect("departments")
            .is_empty()
    );

    let admin_denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&write),
            None,
            Some(tool_call_body(
                3,
                "test_admin",
                json!({
                    "token_id": "00000000-0000-7000-8000-000000000000"
                }),
            )),
            None,
        )
        .await;
    assert_eq!(admin_denied.status(), 403);
    assert_eq!(
        admin_denied.headers()["www-authenticate"]
            .to_str()
            .expect("header"),
        "Bearer error=\"insufficient_scope\", scope=\"mcp:admin\""
    );

    let read_only_denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&write),
            Some("read_only=true"),
            Some(tool_call_body(4, "test_write", json!({"name": "ro-dept"}))),
            None,
        )
        .await;
    assert_eq!(read_only_denied.status(), 403);
    assert_eq!(
        read_only_denied.headers()["www-authenticate"]
            .to_str()
            .expect("header"),
        "Bearer error=\"insufficient_scope\", scope=\"mcp:write\""
    );

    let read_only = connect_plain(
        &scenario.mcp_url(Some("toolsets=org&read_only=true")),
        &write,
    )
    .await;
    let tools = read_only.list_tools(None).await.expect("read only list");
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, vec!["test_org", "test_status"]);
    read_only.cancel().await.expect("cancel");
}

#[tokio::test]
async fn org_isolation_through_mcp_returns_the_api_403_without_leaking() {
    let scenario = start_security_scenario("isolation", |_, _| {}).await;
    let org_a = scenario.org("isolation-a");
    let org_b = scenario.org("isolation-b");
    scenario.enable_org(org_a, true, "[\"org\"]", ExternalActions::default());
    scenario.enable_org(org_b, true, "[\"org\"]", ExternalActions::default());
    let token = scenario.token(
        Some(org_a),
        "isolation-write",
        Some(Level::Write),
        Audience::Mcp,
    );

    let client = connect_plain(&scenario.mcp_url(None), &token).await;
    let own = client
        .call_tool(CallToolRequestParams::new("test_org"))
        .await
        .expect("own org");
    assert_eq!(own.is_error, Some(false));
    assert_eq!(
        own.structured_content.expect("own org structured")["id"],
        json!(org_a.to_string())
    );

    let foreign = client
        .call_tool(
            CallToolRequestParams::new("test_org")
                .with_arguments(arguments(&[("org_id", json!(org_b.to_string()))])),
        )
        .await
        .expect("foreign org is a tool error");
    assert_eq!(foreign.is_error, Some(true));
    let text = text_of(&foreign);
    assert!(text.contains("HTTP 403"), "{text}");
    assert!(!text.contains("Org isolation-b"), "{text}");
    assert!(!text.contains("isolation-b"), "{text}");
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn rate_limit_hit_returns_retry_after_and_refills() {
    let scenario = start_security_scenario("rate-limit", |config, _| {
        config.mcp.rate_limit_per_minute = 12;
        config.mcp.write_rate_limit_per_minute = 12;
    })
    .await;
    let org = scenario.org("rate-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let token = scenario.token(Some(org), "rate-read", Some(Level::Read), Audience::Mcp);
    let client = connect_plain(&scenario.mcp_url(None), &token).await;

    for _ in 0..12 {
        let ok = client
            .call_tool(CallToolRequestParams::new("test_status"))
            .await
            .expect("within limit");
        assert_eq!(ok.is_error, Some(false));
    }
    let limited = client
        .call_tool(CallToolRequestParams::new("test_status"))
        .await
        .expect("rate limited");
    assert_eq!(limited.is_error, Some(true));
    let structured = limited
        .structured_content
        .clone()
        .expect("rate limit structured");
    assert_eq!(structured["error"], json!("rate_limit_exceeded"));
    let retry_after = structured["retry_after_seconds"]
        .as_u64()
        .expect("retry after");
    assert!(retry_after >= 1, "{structured}");
    assert!(
        text_of(&limited).contains("retry after"),
        "{}",
        text_of(&limited)
    );

    tokio::time::sleep(Duration::from_millis(
        retry_after.saturating_mul(1_000).saturating_add(500),
    ))
    .await;
    let recovered = client
        .call_tool(CallToolRequestParams::new("test_status"))
        .await
        .expect("after refill");
    assert_eq!(recovered.is_error, Some(false));
    client.cancel().await.expect("cancel");
}

#[derive(Clone, Default)]
struct CaptureBuffer(Arc<Mutex<Vec<u8>>>);

impl CaptureBuffer {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().expect("capture lock")).into_owned()
    }
}

fn capture_logs() -> CaptureBuffer {
    static CAPTURE: std::sync::OnceLock<CaptureBuffer> = std::sync::OnceLock::new();
    CAPTURE
        .get_or_init(|| {
            let buffer = CaptureBuffer::default();
            let _ = tracing_subscriber::registry()
                .with(tracing_subscriber::filter::LevelFilter::TRACE)
                .with(
                    tracing_subscriber::fmt::layer()
                        .with_writer(buffer.clone())
                        .with_ansi(false)
                        .with_filter(tracing_subscriber::filter::filter_fn(
                            poph_server::mcp::allow_log_event,
                        )),
                )
                .try_init();
            buffer
        })
        .clone()
}

struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl io::Write for CaptureWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("capture lock").extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureBuffer {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(Arc::clone(&self.0))
    }
}

#[tokio::test]
async fn audit_rows_use_mcp_via_hide_arguments_and_logs_hide_the_token() {
    let capture = capture_logs();
    let scenario = start_security_scenario("audit", |_, _| {}).await;
    let org = scenario.org("audit-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::Off);
    let token = scenario.token(Some(org), "audit-write", Some(Level::Write), Audience::Mcp);
    let secret_argument = "secret-arg-value-XYZ-9137";

    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(tool_call_body(
                7,
                "test_write",
                json!({"name": secret_argument}),
            )),
            None,
        )
        .await;
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("tool call json");
    assert_eq!(body["result"]["isError"], json!(false));

    let departments = scenario
        .store
        .departments()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("departments");
    assert_eq!(departments.len(), 1);
    let department_id = departments[0].id.to_string();

    let rows = scenario
        .store
        .audit()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("audit rows");
    let tool_call = rows
        .iter()
        .find(|row| row.action == "mcp.tool_call")
        .expect("mcp.tool_call row");
    assert_eq!(tool_call.entity, "mcp_tool");
    assert_eq!(tool_call.entity_id.as_deref(), Some("test_write"));
    assert_eq!(tool_call.via.as_deref(), Some("mcp"));
    assert!(!tool_call.detail_json.contains(secret_argument));
    let detail: Value = serde_json::from_str(&tool_call.detail_json).expect("detail json");
    assert_eq!(detail["client"]["name"], json!("raw-test-client"));
    assert_eq!(detail["client"]["version"], json!("2.0.0"));
    assert_eq!(detail["outcome"], json!("success"));
    assert_eq!(detail["http_status"], json!(201));
    assert!(detail["duration_ms"].is_u64());

    let handler_row = rows
        .iter()
        .find(|row| row.action == "create" && row.entity == "department")
        .expect("handler audit row");
    assert_eq!(
        handler_row.entity_id.as_deref(),
        Some(department_id.as_str())
    );
    assert_eq!(
        handler_row.via.as_deref(),
        Some("mcp"),
        "handler audit inherits via=mcp"
    );

    let logs = capture.text();
    let token_secret = token
        .rsplit_once('_')
        .map(|(_, secret)| secret)
        .unwrap_or_default();
    assert!(!logs.contains(&token), "the token leaked into the logs");
    assert!(
        !logs.contains(token_secret),
        "the token secret leaked into the logs"
    );
}

#[tokio::test]
async fn confirm_when_supported_accept_executes_and_decline_does_not() {
    let scenario = start_security_scenario("confirm-accept", |_, _| {}).await;
    let org = scenario.org("confirm-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(
        Some(org),
        "confirm-write",
        Some(Level::Write),
        Audience::Mcp,
    );

    let (accept, seen) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, accept).await;
    let ok = client
        .call_tool(
            CallToolRequestParams::new("test_external")
                .with_arguments(arguments(&[("name", json!("accepted-category"))])),
        )
        .await
        .expect("accepted external action");
    assert_eq!(ok.is_error, Some(false));
    assert!(
        seen.lock()
            .expect("seen")
            .iter()
            .any(|message| message.contains("Test external")),
        "the client received the elicitation form"
    );
    assert!(
        category_names(&scenario, org)
            .iter()
            .any(|name| name == "accepted-category")
    );
    client.cancel().await.expect("cancel");

    let (decline, _) = ConfirmClient::new(ElicitationAction::Decline);
    let client = connect_handler(&scenario.mcp_url(None), &token, decline).await;
    let denied = client
        .call_tool(
            CallToolRequestParams::new("test_external")
                .with_arguments(arguments(&[("name", json!("declined-category"))])),
        )
        .await
        .expect("declined external action");
    assert_eq!(denied.is_error, Some(true));
    assert!(
        text_of(&denied).contains("declined"),
        "{}",
        text_of(&denied)
    );
    assert!(
        !category_names(&scenario, org)
            .iter()
            .any(|name| name == "declined-category")
    );
    client.cancel().await.expect("cancel");

    let rows = scenario
        .store
        .audit()
        .list(
            org,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("audit rows");
    assert!(
        rows.iter().any(|row| row.action == "mcp.tool_call"
            && row.detail_json.contains("confirmation_declined"))
    );
    assert!(
        rows.iter().any(|row| row.action == "mcp.tool_call"
            && row.detail_json.contains("confirmation_required"))
    );
}

#[tokio::test]
async fn always_confirm_without_elicitation_refuses_and_off_executes() {
    let scenario = start_security_scenario("confirm-always", |_, _| {}).await;
    let org = scenario.org("always-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::AlwaysConfirm);
    let token = scenario.token(Some(org), "always-write", Some(Level::Write), Audience::Mcp);
    let client = connect_plain(&scenario.mcp_url(None), &token).await;
    let refused = client
        .call_tool(
            CallToolRequestParams::new("test_external")
                .with_arguments(arguments(&[("name", json!("refused-category"))])),
        )
        .await
        .expect("always confirm refusal");
    assert_eq!(refused.is_error, Some(true));
    assert!(
        text_of(&refused).contains("requires confirmation"),
        "{}",
        text_of(&refused)
    );
    assert!(category_names(&scenario, org).is_empty());
    client.cancel().await.expect("cancel");

    let scenario = start_security_scenario("confirm-off", |_, _| {}).await;
    let org = scenario.org("off-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::Off);
    let token = scenario.token(Some(org), "off-write", Some(Level::Write), Audience::Mcp);
    let (client_handler, seen) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, client_handler).await;
    let ok = client
        .call_tool(
            CallToolRequestParams::new("test_external")
                .with_arguments(arguments(&[("name", json!("off-category"))])),
        )
        .await
        .expect("off executes without confirmation");
    assert_eq!(ok.is_error, Some(false));
    assert!(seen.lock().expect("seen").is_empty());
    assert!(
        category_names(&scenario, org)
            .iter()
            .any(|name| name == "off-category")
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn confirm_when_supported_without_elicitation_falls_back_to_client_approval() {
    let scenario = start_security_scenario("confirm-fallback", |_, _| {}).await;
    let org = scenario.org("fallback-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(
        Some(org),
        "fallback-write",
        Some(Level::Write),
        Audience::Mcp,
    );
    let client = connect_plain(&scenario.mcp_url(None), &token).await;
    let ok = client
        .call_tool(
            CallToolRequestParams::new("test_external")
                .with_arguments(arguments(&[("name", json!("fallback-category"))])),
        )
        .await
        .expect("non-eliciting client executes");
    assert_eq!(ok.is_error, Some(false));
    assert_eq!(ok.result_type, Some(ResultType::COMPLETE));
    assert!(
        category_names(&scenario, org)
            .iter()
            .any(|name| name == "fallback-category")
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn tampered_and_forged_request_state_are_rejected_without_executing() {
    let scenario = start_security_scenario("confirm-state", |_, _| {}).await;
    let org = scenario.org("state-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(Some(org), "state-write", Some(Level::Write), Audience::Mcp);
    let (accept, _) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, accept).await;
    let args = arguments(&[("name", json!("state-category"))]);
    let first = client
        .call_tool_once(CallToolRequestParams::new("test_external").with_arguments(args.clone()))
        .await
        .expect("input required");
    let CallToolResponse::InputRequired(required) = first else {
        panic!("expected input_required");
    };
    let state = required.request_state.clone().expect("request state");
    assert!(required.input_requests.is_some());

    let mut responses = BTreeMap::new();
    responses.insert(
        "confirm".to_string(),
        json!({"action": "accept", "content": {"confirm": true}}),
    );
    let mut tampered = state.clone();
    if let Some(last) = tampered.pop() {
        let replacement = if last == 'A' { 'B' } else { 'A' };
        tampered.push(replacement);
    }
    let rejected = client
        .call_tool_once(
            CallToolRequestParams::new("test_external")
                .with_arguments(args.clone())
                .with_request_state(tampered)
                .with_input_responses(responses.clone()),
        )
        .await
        .expect("tampered state response");
    let CallToolResponse::Complete(result) = rejected else {
        panic!("expected tool error");
    };
    assert_eq!(result.is_error, Some(true));
    assert!(
        text_of(&result).contains("invalid, tampered or expired"),
        "{}",
        text_of(&result)
    );

    let forged = client
        .call_tool_once(
            CallToolRequestParams::new("test_external")
                .with_arguments(args.clone())
                .with_request_state("rs1.forged.state")
                .with_input_responses(responses.clone()),
        )
        .await
        .expect("forged state response");
    let CallToolResponse::Complete(result) = forged else {
        panic!("expected tool error");
    };
    assert_eq!(result.is_error, Some(true));

    let other_args = arguments(&[("name", json!("other-state-category"))]);
    let rebound = client
        .call_tool_once(
            CallToolRequestParams::new("test_external")
                .with_arguments(other_args)
                .with_request_state(state.clone())
                .with_input_responses(responses.clone()),
        )
        .await
        .expect("rebound state response");
    let CallToolResponse::Complete(result) = rebound else {
        panic!("expected tool error");
    };
    assert_eq!(result.is_error, Some(true));
    assert!(category_names(&scenario, org).is_empty());

    let accepted = client
        .call_tool_once(
            CallToolRequestParams::new("test_external")
                .with_arguments(args.clone())
                .with_request_state(state.clone())
                .with_input_responses(responses.clone()),
        )
        .await
        .expect("valid state response");
    let CallToolResponse::Complete(result) = accepted else {
        panic!("expected complete");
    };
    assert_eq!(result.is_error, Some(false));
    assert_eq!(
        category_names(&scenario, org)
            .iter()
            .filter(|name| *name == "state-category")
            .count(),
        1
    );
    let replay = client
        .call_tool_once(
            CallToolRequestParams::new("test_external")
                .with_arguments(args)
                .with_request_state(state)
                .with_input_responses(responses),
        )
        .await
        .expect("replayed state response");
    let CallToolResponse::Complete(result) = replay else {
        panic!("expected tool error");
    };
    assert_eq!(result.is_error, Some(true));
    assert!(
        text_of(&result).contains("already been used"),
        "{}",
        text_of(&result)
    );
    assert_eq!(
        category_names(&scenario, org)
            .iter()
            .filter(|name| *name == "state-category")
            .count(),
        1
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn origin_rules_methods_and_sse_buffering_header() {
    let scenario = start_security_scenario("origin", |_, _| {}).await;
    let org = scenario.org("origin-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let token = scenario.token(Some(org), "origin-read", Some(Level::Read), Audience::Mcp);

    let absent = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(discover_body()),
            None,
        )
        .await;
    assert_eq!(absent.status(), 200);

    let own = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(discover_body()),
            Some(&scenario.base),
        )
        .await;
    assert_eq!(own.status(), 200);

    let invalid = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(discover_body()),
            Some("https://evil.example.test"),
        )
        .await;
    assert_eq!(invalid.status(), 403);

    for method in [Method::GET, Method::DELETE] {
        let response = scenario
            .raw_mcp(method, Some(&token), None, None, None)
            .await;
        assert_eq!(response.status(), 405);
        assert_eq!(response.headers()["allow"], "POST");
    }

    let allowed_scenario = start_security_scenario("origin-allowed", |config, _| {
        config.mcp.allowed_origins = vec!["https://app.example.test".to_owned()];
    })
    .await;
    let allowed_org = allowed_scenario.org("origin-allowed-org");
    allowed_scenario.enable_org(allowed_org, true, "[\"org\"]", ExternalActions::default());
    let allowed_token = allowed_scenario.token(
        Some(allowed_org),
        "origin-allowed-read",
        Some(Level::Read),
        Audience::Mcp,
    );
    let allowed = allowed_scenario
        .raw_mcp(
            Method::POST,
            Some(&allowed_token),
            None,
            Some(discover_body()),
            Some("https://app.example.test"),
        )
        .await;
    assert_eq!(allowed.status(), 200);
    let other = allowed_scenario
        .raw_mcp(
            Method::POST,
            Some(&allowed_token),
            None,
            Some(discover_body()),
            Some("https://other.example.test"),
        )
        .await;
    assert_eq!(other.status(), 403);

    let mut sse = (
        axum::http::StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
        "data: {}\n\n",
    )
        .into_response();
    poph_server::mcp::auth::apply_sse_headers(&mut sse);
    assert_eq!(
        sse.headers()["x-accel-buffering"].to_str().expect("header"),
        "no"
    );
    let mut json_response = (
        axum::http::StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        "{}",
    )
        .into_response();
    poph_server::mcp::auth::apply_sse_headers(&mut json_response);
    assert!(json_response.headers().get("x-accel-buffering").is_none());
}

async fn fresh_challenge(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ConfirmClient>,
    name: &str,
) -> (Map<String, Value>, String) {
    let args = arguments(&[("name", json!(name))]);
    let first = client
        .call_tool_once(CallToolRequestParams::new("test_external").with_arguments(args.clone()))
        .await
        .expect("input required");
    let CallToolResponse::InputRequired(required) = first else {
        panic!("expected input_required");
    };
    let state = required.request_state.expect("request state");
    (args, state)
}

fn responses_for(response: Value) -> BTreeMap<String, Value> {
    let mut responses = BTreeMap::new();
    responses.insert("confirm".to_string(), response);
    responses
}

fn continuation_body(
    id: i64,
    name: &str,
    arguments: Value,
    state: &str,
    response: Value,
    capabilities: Value,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {
                    "name": "raw-test-client",
                    "version": "2.0.0"
                },
                "io.modelcontextprotocol/clientCapabilities": capabilities
            },
            "name": name,
            "arguments": arguments,
            "requestState": state,
            "inputResponses": {"confirm": response}
        }
    })
}

fn raw_result(body: &Value) -> (bool, String) {
    let result = &body["result"];
    let is_error = result["isError"].as_bool().unwrap_or(false);
    let text = result["content"]
        .as_array()
        .and_then(|content| content.first())
        .and_then(|block| block.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    (is_error, text)
}

#[tokio::test]
async fn confirmation_retry_requires_explicit_true_boolean_in_form_content() {
    let scenario = start_security_scenario("confirm-content", |_, _| {}).await;
    let org = scenario.org("content-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(
        Some(org),
        "content-write",
        Some(Level::Write),
        Audience::Mcp,
    );
    let (accept, _) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, accept).await;

    let cases = [
        (
            "false",
            json!({"action": "accept", "content": {"confirm": false}}),
        ),
        ("missing-content", json!({"action": "accept"})),
        (
            "malformed-content",
            json!({"action": "accept", "content": "yes"}),
        ),
        (
            "wrong-type",
            json!({"action": "accept", "content": {"confirm": "true"}}),
        ),
        (
            "non-form-content",
            json!({"action": "accept", "content": {"approved": true}}),
        ),
        (
            "non-object-content",
            json!({"action": "accept", "content": [true]}),
        ),
    ];
    for (label, response) in cases {
        let name = format!("rejected-{label}");
        let (args, state) = fresh_challenge(&client, &name).await;
        let result = client
            .call_tool_once(
                CallToolRequestParams::new("test_external")
                    .with_arguments(args)
                    .with_request_state(state)
                    .with_input_responses(responses_for(response)),
            )
            .await
            .expect("confirmation result");
        let CallToolResponse::Complete(result) = result else {
            panic!("expected tool result for {label}");
        };
        assert_eq!(result.is_error, Some(true), "{label}: {}", text_of(&result));
        assert!(
            !category_names(&scenario, org)
                .iter()
                .any(|existing| existing == &name),
            "{label} executed the external action"
        );
    }
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn confirmation_continuation_ignores_declared_capability_on_retry() {
    let scenario = start_security_scenario("confirm-capability", |_, _| {}).await;
    let org = scenario.org("capability-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(
        Some(org),
        "capability-write",
        Some(Level::Write),
        Audience::Mcp,
    );
    let (accept, _) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, accept).await;

    let (args, state) = fresh_challenge(&client, "capability-declined").await;
    let declined = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(continuation_body(
                60,
                "test_external",
                Value::Object(args),
                &state,
                json!({"action": "decline"}),
                json!({}),
            )),
            None,
        )
        .await;
    assert_eq!(declined.status(), 200);
    let body: Value = declined.json().await.expect("declined json");
    let (is_error, text) = raw_result(&body);
    assert!(is_error, "{body}");
    assert!(text.contains("declined"), "{text}");
    assert!(
        !category_names(&scenario, org)
            .iter()
            .any(|name| name == "capability-declined")
    );

    let (args, state) = fresh_challenge(&client, "capability-accepted").await;
    let accepted = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(continuation_body(
                61,
                "test_external",
                Value::Object(args),
                &state,
                json!({"action": "accept", "content": {"confirm": true}}),
                json!({}),
            )),
            None,
        )
        .await;
    assert_eq!(accepted.status(), 200);
    let body: Value = accepted.json().await.expect("accepted json");
    let (is_error, text) = raw_result(&body);
    assert!(!is_error, "{body} {text}");
    assert!(
        category_names(&scenario, org)
            .iter()
            .any(|name| name == "capability-accepted")
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn confirmation_challenge_is_consumed_once_and_concurrent_accepts_execute_once() {
    let scenario = start_security_scenario("confirm-consumed", |_, _| {}).await;
    let org = scenario.org("consumed-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        ExternalActions::ConfirmWhenSupported,
    );
    let token = scenario.token(
        Some(org),
        "consumed-write",
        Some(Level::Write),
        Audience::Mcp,
    );
    let (accept, _) = ConfirmClient::new(ElicitationAction::Accept);
    let client = connect_handler(&scenario.mcp_url(None), &token, accept).await;

    let (args, state) = fresh_challenge(&client, "decline-then-accept").await;
    let args_value = Value::Object(args);
    let declined = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(continuation_body(
                70,
                "test_external",
                args_value.clone(),
                &state,
                json!({"action": "decline"}),
                json!({}),
            )),
            None,
        )
        .await;
    let body: Value = declined.json().await.expect("declined json");
    assert!(raw_result(&body).0, "{body}");
    let replayed = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(continuation_body(
                71,
                "test_external",
                args_value.clone(),
                &state,
                json!({"action": "accept", "content": {"confirm": true}}),
                json!({}),
            )),
            None,
        )
        .await;
    let body: Value = replayed.json().await.expect("replayed json");
    let (is_error, text) = raw_result(&body);
    assert!(is_error, "{body}");
    assert!(text.contains("already been used"), "{text}");
    assert!(
        !category_names(&scenario, org)
            .iter()
            .any(|name| name == "decline-then-accept")
    );

    let (args, state) = fresh_challenge(&client, "concurrent-category").await;
    let body = continuation_body(
        72,
        "test_external",
        Value::Object(args),
        &state,
        json!({"action": "accept", "content": {"confirm": true}}),
        json!({}),
    );
    let first = scenario.raw_mcp(Method::POST, Some(&token), None, Some(body.clone()), None);
    let second = scenario.raw_mcp(Method::POST, Some(&token), None, Some(body), None);
    let (first, second) = tokio::join!(first, second);
    let first: Value = first.json().await.expect("first concurrent json");
    let second: Value = second.json().await.expect("second concurrent json");
    let results = [raw_result(&first), raw_result(&second)];
    let successes = results.iter().filter(|(is_error, _)| !is_error).count();
    let failures: Vec<&(bool, String)> = results.iter().filter(|(is_error, _)| *is_error).collect();
    assert_eq!(successes, 1, "{first} {second}");
    assert_eq!(failures.len(), 1, "{first} {second}");
    assert!(
        failures[0].1.contains("already been used"),
        "{}",
        failures[0].1
    );
    assert_eq!(
        category_names(&scenario, org)
            .iter()
            .filter(|name| *name == "concurrent-category")
            .count(),
        1
    );
    let replay = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(continuation_body(
                73,
                "test_external",
                json!({"name": "concurrent-category"}),
                &state,
                json!({"action": "accept", "content": {"confirm": true}}),
                json!({}),
            )),
            None,
        )
        .await;
    let body: Value = replay.json().await.expect("replay json");
    let (is_error, text) = raw_result(&body);
    assert!(is_error, "{body}");
    assert!(text.contains("already been used"), "{text}");
    assert_eq!(
        category_names(&scenario, org)
            .iter()
            .filter(|name| *name == "concurrent-category")
            .count(),
        1
    );
    client.cancel().await.expect("cancel");
}

#[tokio::test]
async fn host_validation_and_trusted_authority_cover_all_mcp_and_prm_paths() {
    let scenario = start_security_scenario("origin-spoof", |_, _| {}).await;
    let org = scenario.org("spoof-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let token = scenario.token(Some(org), "spoof-read", Some(Level::Read), Audience::Mcp);
    let well_known = [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ];

    for untrusted in ["harness.test", "other.test"] {
        let origin_text = format!("http://{untrusted}");
        let headers = [
            ("host", untrusted),
            ("origin", origin_text.as_str()),
            ("x-forwarded-host", untrusted),
            ("x-forwarded-proto", "https"),
        ];
        let unauth = scenario
            .raw_mcp_with(Method::POST, None, None, Some(discover_body()), &headers)
            .await;
        assert_eq!(
            unauth.status(),
            403,
            "unauthenticated POST host {untrusted}"
        );
        let auth = scenario
            .raw_mcp_with(
                Method::POST,
                Some(&token),
                None,
                Some(discover_body()),
                &headers,
            )
            .await;
        assert_eq!(auth.status(), 403, "authenticated POST host {untrusted}");
        for path in well_known {
            let prm = scenario
                .client
                .get(format!("{}{path}", scenario.base))
                .header("host", untrusted)
                .header("origin", &origin_text)
                .header("x-forwarded-host", untrusted)
                .header("x-forwarded-proto", "https")
                .send()
                .await
                .expect("PRM request");
            assert_eq!(prm.status(), 403, "PRM {path} host {untrusted}");
        }
    }

    let default_host_authority = scenario
        .base
        .strip_prefix("http://")
        .expect("base authority")
        .to_owned();
    let loopback = scenario
        .raw_mcp_with(
            Method::POST,
            Some(&token),
            None,
            Some(discover_body()),
            &[("host", default_host_authority.as_str())],
        )
        .await;
    assert_eq!(loopback.status(), 200);
    let prm = scenario
        .client
        .get(format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            scenario.base
        ))
        .header("host", default_host_authority.as_str())
        .send()
        .await
        .expect("loopback PRM");
    assert_eq!(prm.status(), 200);
    let body: Value = prm.json().await.expect("loopback PRM json");
    assert_eq!(body["resource"], json!(format!("{}/mcp", scenario.base)));

    let malformed = [
        "evil.test/path",
        "evil.test\"quote",
        "user@evil.test",
        "evil.test:99999",
        "evil.test:0",
    ];
    for host in malformed {
        let post = scenario
            .raw_mcp_with(
                Method::POST,
                Some(&token),
                None,
                Some(discover_body()),
                &[("host", host)],
            )
            .await;
        assert_eq!(post.status(), 400, "POST host {host}");
        for method in [Method::GET, Method::DELETE] {
            let response = scenario
                .raw_mcp_with(
                    method,
                    Some(&token),
                    None,
                    None,
                    &[("host", host), ("origin", "http://other.test")],
                )
                .await;
            assert_eq!(response.status(), 400, "method host {host}");
        }
        for path in well_known {
            let prm = scenario
                .client
                .get(format!("{}{path}", scenario.base))
                .header("host", host)
                .send()
                .await
                .expect("malformed PRM");
            assert_eq!(prm.status(), 400, "PRM {path} host {host}");
        }
    }

    let allowed_scenario = start_security_scenario("origin-allowed", |config, _| {
        config.mcp.allowed_origins = vec!["https://app.example.test".to_owned()];
    })
    .await;
    let allowed_org = allowed_scenario.org("origin-allowed-org");
    allowed_scenario.enable_org(allowed_org, true, "[\"org\"]", ExternalActions::default());
    let allowed_token = allowed_scenario.token(
        Some(allowed_org),
        "origin-allowed-read",
        Some(Level::Read),
        Audience::Mcp,
    );
    let allowed_post = allowed_scenario
        .raw_mcp_with(
            Method::POST,
            Some(&allowed_token),
            None,
            Some(discover_body()),
            &[("host", "app.example.test")],
        )
        .await;
    assert_eq!(allowed_post.status(), 200);
    let allowed_prm = allowed_scenario
        .client
        .get(format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            allowed_scenario.base
        ))
        .header("host", "app.example.test")
        .send()
        .await
        .expect("allowed-origin PRM");
    assert_eq!(allowed_prm.status(), 200);
    let body: Value = allowed_prm.json().await.expect("allowed PRM json");
    assert_eq!(body["resource"], json!("http://app.example.test/mcp"));

    let public_scenario = start_security_scenario("origin-public", |config, _| {
        config.mcp.public_base_url = "https://public.example.test/base/".to_owned();
    })
    .await;
    let public_org = public_scenario.org("public-org");
    public_scenario.enable_org(public_org, true, "[\"org\"]", ExternalActions::default());
    let public_token = public_scenario.token(
        Some(public_org),
        "public-read",
        Some(Level::Read),
        Audience::Mcp,
    );
    for path in well_known {
        let prm = public_scenario
            .client
            .get(format!("{}{path}", public_scenario.base))
            .header("host", "public.example.test")
            .header("x-forwarded-host", "other.test")
            .header("x-forwarded-proto", "https")
            .send()
            .await
            .expect("public PRM request");
        assert_eq!(prm.status(), 200, "public PRM {path}");
        let body: Value = prm.json().await.expect("public PRM json");
        assert_eq!(
            body["resource"],
            json!("https://public.example.test/base/mcp")
        );
    }
    let public_unauth = public_scenario
        .raw_mcp_with(
            Method::POST,
            None,
            None,
            Some(discover_body()),
            &[
                ("host", "public.example.test"),
                ("origin", "https://other.test"),
                ("x-forwarded-host", "other.test"),
                ("x-forwarded-proto", "https"),
            ],
        )
        .await;
    assert_eq!(public_unauth.status(), 403);
    let public_own = public_scenario
        .raw_mcp_with(
            Method::POST,
            Some(&public_token),
            None,
            Some(discover_body()),
            &[
                ("host", "public.example.test"),
                ("origin", "https://public.example.test"),
                ("x-forwarded-host", "other.test"),
                ("x-forwarded-proto", "https"),
            ],
        )
        .await;
    assert_eq!(public_own.status(), 200);
    let public_other_origin = public_scenario
        .raw_mcp_with(
            Method::POST,
            Some(&public_token),
            None,
            Some(discover_body()),
            &[
                ("host", "public.example.test"),
                ("origin", "https://other.test"),
            ],
        )
        .await;
    assert_eq!(public_other_origin.status(), 403);
    let public_untrusted_host = public_scenario
        .raw_mcp_with(
            Method::POST,
            Some(&public_token),
            None,
            Some(discover_body()),
            &[("host", "harness.test")],
        )
        .await;
    assert_eq!(public_untrusted_host.status(), 403);
    let public_untrusted_prm = public_scenario
        .client
        .get(format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            public_scenario.base
        ))
        .header("host", "harness.test")
        .send()
        .await
        .expect("untrusted public PRM");
    assert_eq!(public_untrusted_prm.status(), 403);

    for host in malformed {
        let post = public_scenario
            .raw_mcp_with(
                Method::POST,
                Some(&public_token),
                None,
                Some(discover_body()),
                &[("host", host)],
            )
            .await;
        assert_eq!(post.status(), 400, "configured POST host {host}");
        for method in [Method::GET, Method::DELETE] {
            let response = public_scenario
                .raw_mcp_with(method, Some(&public_token), None, None, &[("host", host)])
                .await;
            assert_eq!(response.status(), 400, "configured method host {host}");
        }
        for path in well_known {
            let prm = public_scenario
                .client
                .get(format!("{}{path}", public_scenario.base))
                .header("host", host)
                .send()
                .await
                .expect("configured malformed PRM");
            assert_eq!(prm.status(), 400, "configured PRM {path} host {host}");
        }
    }
}

#[tokio::test]
async fn orgless_external_viewer_cannot_resolve_foreign_org_or_audit_under_it() {
    let signer = Signer::new("key-orgless");
    let scenario = start_security_scenario("orgless", |config, folder| {
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        config.admin.global_tokens.clear();
        config.auth.mode = AuthMode::External;
        config.auth.external = ExternalAuthConfig {
            issuer: EXTERNAL_ISSUER.to_owned(),
            audience: EXTERNAL_AUDIENCE.to_owned(),
            jwks_file: Some(jwks),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("admin".to_owned(), AuthLevel::Admin),
            ]),
            ..ExternalAuthConfig::default()
        };
    })
    .await;
    let target = scenario.org("target-org");
    scenario.enable_org(target, true, "[\"org\"]", ExternalActions::default());
    let viewer = signer.token_without_org("orgless-viewer", &["viewer"]);

    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(&viewer),
            None,
            Some(tool_call_body(
                80,
                "test_org",
                json!({"org_id": target.to_string()}),
            )),
            None,
        )
        .await;
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("test_org json");
    let (is_error, text) = raw_result(&body);
    assert!(is_error, "{body}");
    assert_eq!(
        body["result"]["structuredContent"]["error"],
        json!("org_disabled")
    );
    assert!(
        text.contains("MCP is disabled for this organization"),
        "{text}"
    );

    let random = poph_types::OrgId::generate();
    let random_response = scenario
        .raw_mcp(
            Method::POST,
            Some(&viewer),
            None,
            Some(tool_call_body(
                81,
                "test_org",
                json!({"org_id": random.to_string()}),
            )),
            None,
        )
        .await;
    let random_body: Value = random_response.json().await.expect("random org json");
    assert_eq!(
        random_body["result"]["structuredContent"],
        body["result"]["structuredContent"]
    );
    assert!(raw_result(&random_body).0);

    let unknown = scenario
        .raw_mcp(
            Method::POST,
            Some(&viewer),
            None,
            Some(tool_call_body(
                82,
                "missing_tool",
                json!({"org_id": target.to_string()}),
            )),
            None,
        )
        .await;
    assert_eq!(unknown.status(), 200);
    let unknown_body: Value = unknown.json().await.expect("unknown tool json");
    assert!(unknown_body.get("error").is_some(), "{unknown_body}");

    let denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&viewer),
            None,
            Some(tool_call_body(
                83,
                "test_write",
                json!({"org_id": target.to_string(), "name": "should-not-exist"}),
            )),
            None,
        )
        .await;
    assert_eq!(denied.status(), 403);

    let rows = scenario
        .store
        .audit()
        .list(
            target,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("target audit rows");
    assert!(rows.is_empty(), "audit rows leaked to target org: {rows:?}");
    assert!(
        scenario
            .store
            .departments()
            .list(
                target,
                Page {
                    after: None,
                    limit: 100,
                },
            )
            .expect("departments")
            .is_empty()
    );
}

#[tokio::test]
async fn mapped_platform_external_jwt_stays_bound_to_its_org() {
    let signer = Signer::new("key-mapped-platform");
    let scenario = start_security_scenario("mapped-platform", |config, folder| {
        let jwks = folder.join("jwks.json");
        fs::write(&jwks, signer.jwks_document()).expect("jwks file");
        config.admin.global_tokens.clear();
        config.auth.mode = AuthMode::External;
        config.auth.external = ExternalAuthConfig {
            issuer: EXTERNAL_ISSUER.to_owned(),
            audience: EXTERNAL_AUDIENCE.to_owned(),
            jwks_file: Some(jwks),
            platform_scopes: ["poph:platform".to_owned()].into_iter().collect(),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("admin".to_owned(), AuthLevel::Admin),
            ]),
            ..ExternalAuthConfig::default()
        };
    })
    .await;
    let org_a = scenario
        .store
        .orgs()
        .create_with_external_tenant(
            NewOrg {
                name: "Mapped Org A".to_owned(),
                slug: "mapped-org-a".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some(EXTERNAL_TENANT.to_owned()),
        )
        .expect("mapped org")
        .id;
    let org_b = scenario.org("mapped-target-b");
    scenario.enable_org(org_b, true, "[\"org\"]", ExternalActions::default());
    let token = signer.token_with_org_scopes(
        "platform-user",
        &["viewer"],
        Some(EXTERNAL_TENANT),
        &["poph:platform"],
    );

    let org_b_text = org_b.to_string();
    let org_get_b = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(tool_call_body(
                110,
                "test_org",
                json!({"org_id": org_b_text}),
            )),
            None,
        )
        .await;
    assert_eq!(org_get_b.status(), 200);
    let body_b: Value = org_get_b.json().await.expect("org_get B json");
    let (is_error_b, text_b) = raw_result(&body_b);
    assert!(is_error_b, "{body_b}");
    assert!(
        text_b.contains("MCP is disabled for this organization"),
        "{text_b}"
    );
    assert_eq!(
        body_b["result"]["structuredContent"]["error"],
        json!("org_disabled")
    );

    let random = poph_types::OrgId::generate();
    let org_get_random = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(tool_call_body(
                111,
                "test_org",
                json!({"org_id": random.to_string()}),
            )),
            None,
        )
        .await;
    let body_random: Value = org_get_random.json().await.expect("org_get random json");
    assert_eq!(
        body_random["result"]["structuredContent"],
        body_b["result"]["structuredContent"]
    );
    assert!(raw_result(&body_random).0);

    let unknown_tool = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(tool_call_body(
                112,
                "missing_tool",
                json!({"org_id": org_b_text}),
            )),
            None,
        )
        .await;
    assert_eq!(unknown_tool.status(), 200);
    let unknown_body: Value = unknown_tool.json().await.expect("unknown tool json");
    assert!(unknown_body.get("error").is_some(), "{unknown_body}");

    let rows_b = scenario
        .store
        .audit()
        .list(
            org_b,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("org B audit rows");
    assert!(rows_b.is_empty(), "foreign audit rows under B: {rows_b:?}");
    let rows_a = scenario
        .store
        .audit()
        .list(
            org_a,
            Page {
                after: None,
                limit: 100,
            },
        )
        .expect("org A audit rows");
    assert!(
        rows_a.iter().any(
            |row| row.action == "mcp.tool_call" && row.entity_id.as_deref() == Some("test_org")
        )
    );
    assert!(rows_a.iter().any(
        |row| row.action == "mcp.tool_call" && row.entity_id.as_deref() == Some("missing_tool")
    ));

    let (rest_b, _) = scenario
        .rest(Method::GET, &format!("/admin/v1/orgs/{org_b}"), &token)
        .await;
    assert_eq!(rest_b, StatusCode::FORBIDDEN);
    let (rest_random, _) = scenario
        .rest(Method::GET, &format!("/admin/v1/orgs/{random}"), &token)
        .await;
    assert_eq!(rest_random, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn invalid_response_format_marker_is_not_echoed_or_logged() {
    let scenario = Scenario::spawn("logs-marker", None, |_, _| {}).await;
    let org = scenario.org("logs-marker-org");
    scenario.enable_org(org, true, "[\"org\"]", ExternalActions::default());
    let token = scenario.token(
        Some(org),
        "logs-marker-read",
        Some(Level::Read),
        Audience::Mcp,
    );
    let capture = capture_logs();
    let marker = "synthetic-marker-6f2c9a";

    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(&token),
            None,
            Some(tool_call_body(
                90,
                "instance_status",
                json!({"response_format": marker}),
            )),
            None,
        )
        .await;
    assert_eq!(response.status(), 200);
    let text = response.text().await.expect("response text");
    assert!(!text.contains(marker), "marker echoed in response: {text}");
    assert!(text.contains("response_format"), "{text}");
    let body: Value = serde_json::from_str(&text).expect("json response");
    assert_eq!(body["error"]["code"], json!(-32602), "{body}");

    tracing::warn!(target: "poph_server::test", "log-capture-sentinel-93a1");
    let logs = capture.text();
    assert!(
        logs.contains("log-capture-sentinel-93a1"),
        "capture inactive"
    );
    assert!(!logs.contains(marker), "marker leaked into logs: {logs}");
}
