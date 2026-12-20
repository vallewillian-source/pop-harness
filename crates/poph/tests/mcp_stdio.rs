use std::process::{Command as StdCommand, Stdio as StdStdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rmcp::model::{CallToolRequestParams, ClientConfig, ProtocolVersion};
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Map, Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::task::JoinHandle;

const READ_TOKEN: &str = "mcp-stdio-read-token-value";
const ORG_ID: &str = "01900000-0000-7000-8000-000000000001";

#[derive(Clone)]
struct TestState {
    read_token: String,
    org_id: String,
    writes: Arc<AtomicUsize>,
}

struct TestServer {
    base: String,
    state: TestState,
    task: JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn authorize(state: &TestState, headers: &HeaderMap, method: &Method) -> Option<Response> {
    let expected = format!("Bearer {}", state.read_token);
    let presented = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if presented != expected {
        return Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"code": "unauthorized", "message": "invalid token"})),
            )
                .into_response(),
        );
    }
    if *method != Method::GET && *method != Method::HEAD {
        state.writes.fetch_add(1, Ordering::SeqCst);
        return Some(
            (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "code": "forbidden",
                    "message": "this token's access level does not allow this action"
                })),
            )
                .into_response(),
        );
    }
    None
}

fn org_json(state: &TestState) -> Value {
    json!({
        "id": state.org_id,
        "name": "Test org",
        "slug": "test-org",
        "status": "active",
        "config": {},
        "version": 1,
        "created_at": 0,
        "updated_at": 0,
        "agents_active_count": 0,
    })
}

async fn openapi(State(state): State<TestState>, headers: HeaderMap, method: Method) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(serde_json::to_value(poph_server::openapi()).expect("openapi json")).into_response()
}

async fn orgs(State(state): State<TestState>, headers: HeaderMap, method: Method) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(json!({"items": [org_json(&state)], "next_cursor": null})).into_response()
}

async fn org_show(State(state): State<TestState>, headers: HeaderMap, method: Method) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(org_json(&state)).into_response()
}

async fn capabilities(
    State(state): State<TestState>,
    headers: HeaderMap,
    method: Method,
) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(json!({"enabled": true})).into_response()
}

async fn ui_config(State(state): State<TestState>, headers: HeaderMap, method: Method) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(json!({})).into_response()
}

async fn write_route(
    State(state): State<TestState>,
    headers: HeaderMap,
    method: Method,
) -> Response {
    if let Some(response) = authorize(&state, &headers, &method).await {
        return response;
    }
    Json(json!({"id": "created"})).into_response()
}

async fn spawn_test_server() -> TestServer {
    let state = TestState {
        read_token: READ_TOKEN.to_string(),
        org_id: ORG_ID.to_string(),
        writes: Arc::new(AtomicUsize::new(0)),
    };
    let router = Router::new()
        .route("/openapi.json", get(openapi))
        .route("/admin/v1/orgs", get(orgs))
        .route("/admin/v1/orgs/{org_id}", get(org_show))
        .route("/admin/v1/orgs/{org_id}/capabilities", get(capabilities))
        .route("/admin/v1/ui-config", get(ui_config))
        .route("/admin/v1/orgs/{org_id}/agents", post(write_route))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("binds the test server");
    let address = listener.local_addr().expect("test server address");
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    TestServer {
        base: format!("http://{address}"),
        state,
        task,
    }
}

fn arguments(pairs: &[(&str, Value)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    map
}

struct ChildBridge {
    child: tokio::process::Child,
    stderr: JoinHandle<String>,
}

impl ChildBridge {
    async fn finish(mut self) -> (Option<i32>, String) {
        let status = tokio::time::timeout(Duration::from_secs(15), self.child.wait())
            .await
            .expect("bridge exits after the client closes")
            .expect("bridge wait");
        let stderr = tokio::time::timeout(Duration::from_secs(5), self.stderr)
            .await
            .expect("stderr reader finishes")
            .expect("stderr task");
        (status.code(), stderr)
    }
}

fn spawn_bridge(
    base: &str,
    token_env: &str,
    token: &str,
    extra_args: &[&str],
) -> (
    tokio::process::ChildStdin,
    tokio::process::ChildStdout,
    ChildBridge,
) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_poph"));
    command
        .args(["mcp", "stdio", "--url", base, "--token-env", token_env])
        .args(extra_args)
        .env_clear()
        .env(token_env, token)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("spawns poph mcp stdio");
    let stdin = child.stdin.take().expect("bridge stdin");
    let stdout = child.stdout.take().expect("bridge stdout");
    let mut stderr = child.stderr.take().expect("bridge stderr");
    let stderr_task = tokio::spawn(async move {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text).await;
        text
    });
    (
        stdin,
        stdout,
        ChildBridge {
            child,
            stderr: stderr_task,
        },
    )
}

fn text_of(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .first()
        .and_then(|block| block.as_text())
        .map(|text| text.text.clone())
        .unwrap_or_default()
}

#[tokio::test]
async fn stdio_bridge_discovers_lists_reads_and_denies_writes_with_a_read_key() {
    let server = spawn_test_server().await;
    let (stdin, stdout, bridge) = spawn_bridge(&server.base, "POPH_MCP_TOKEN", READ_TOKEN, &[]);
    let client = tokio::time::timeout(
        Duration::from_secs(20),
        ClientConfig::default().serve_with_lifecycle(
            (stdout, stdin),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        ),
    )
    .await
    .expect("discover completes")
    .expect("discovers over stdio");

    assert_eq!(
        client.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2026_07_28
    );
    let server_info = client
        .peer_info()
        .expect("peer info")
        .server_info
        .clone()
        .expect("server info");
    assert_eq!(server_info.name.to_string(), "pop-harness");

    let tools = client.list_tools(None).await.expect("tools/list");
    assert_eq!(tools.tools.len(), 142);
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert!(names.contains(&"org_get"));
    assert!(names.contains(&"agent_create"));

    let org = client
        .call_tool(CallToolRequestParams::new("org_get"))
        .await
        .expect("org_get over stdio");
    assert_eq!(org.is_error, Some(false));
    let structured = org.structured_content.clone().expect("structured org");
    assert_eq!(structured["id"], json!(ORG_ID));
    assert_eq!(structured["slug"], json!("test-org"));
    assert_eq!(structured["capabilities"]["enabled"], json!(true));
    assert!(text_of(&org).contains("test-org"));

    let denied = client
        .call_tool(
            CallToolRequestParams::new("agent_create")
                .with_arguments(arguments(&[("name", json!("Test agent"))])),
        )
        .await
        .expect("agent_create is a tool error, not a protocol error");
    assert_eq!(denied.is_error, Some(true));
    assert!(text_of(&denied).contains("does not allow this action"));
    assert_eq!(server.state.writes.load(Ordering::SeqCst), 1);

    client.cancel().await.expect("cancel");
    let (code, stderr) = bridge.finish().await;
    assert_eq!(code, Some(0), "bridge stderr: {stderr}");
    assert!(!stderr.contains(READ_TOKEN));
    assert!(!stderr.contains("Bearer"));
}

#[tokio::test]
async fn stdio_bridge_supports_legacy_initialize_and_a_custom_token_variable() {
    let server = spawn_test_server().await;
    let (stdin, stdout, bridge) = spawn_bridge(&server.base, "CUSTOM_MCP_TOKEN", READ_TOKEN, &[]);
    let mut config = ClientConfig::default();
    config.protocol_version = ProtocolVersion::V_2025_11_25;
    let client = tokio::time::timeout(
        Duration::from_secs(20),
        config.serve_with_lifecycle((stdout, stdin), ClientLifecycleMode::Initialize),
    )
    .await
    .expect("initialize completes")
    .expect("initializes over stdio");
    assert_eq!(
        client.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2025_11_25
    );
    let tools = client.list_tools(None).await.expect("tools/list");
    assert_eq!(tools.tools.len(), 142);
    let org = client
        .call_tool(CallToolRequestParams::new("org_get"))
        .await
        .expect("org_get over stdio");
    assert_eq!(org.is_error, Some(false));
    assert_eq!(
        org.structured_content.clone().expect("structured org")["id"],
        json!(ORG_ID)
    );
    client.cancel().await.expect("cancel");
    let (code, stderr) = bridge.finish().await;
    assert_eq!(code, Some(0), "bridge stderr: {stderr}");
    assert!(!stderr.contains(READ_TOKEN));
}

fn run_failure(args: &[&str], environment: &[(&str, &str)]) -> (Option<i32>, String, String) {
    let mut command = StdCommand::new(env!("CARGO_BIN_EXE_poph"));
    command
        .args(args)
        .env_clear()
        .stdin(StdStdio::null())
        .stdout(StdStdio::piped())
        .stderr(StdStdio::piped());
    for (name, value) in environment {
        command.env(name, value);
    }
    let output = command.output().expect("runs poph mcp stdio");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn missing_token_environment_variable_is_a_clear_error() {
    let (code, stdout, stderr) = run_failure(&["mcp", "stdio", "--url", "http://127.0.0.1:1"], &[]);
    assert_ne!(code, Some(0));
    assert!(stdout.is_empty(), "stdout must stay reserved for MCP");
    assert!(stderr.contains("POPH_MCP_TOKEN"), "{stderr}");
    assert!(stderr.contains("not set"), "{stderr}");
}

#[test]
fn plain_http_outside_loopback_is_refused_and_the_token_is_not_echoed() {
    let token = "secret-token-for-refused-url-a1b2c3";
    let (code, stdout, stderr) = run_failure(
        &["mcp", "stdio", "--url", "http://harness.example.test:18491"],
        &[("POPH_MCP_TOKEN", token)],
    );
    assert_ne!(code, Some(0));
    assert!(stdout.is_empty());
    assert!(stderr.contains("loopback"), "{stderr}");
    assert!(stderr.contains("https"), "{stderr}");
    assert!(!stderr.contains(token));
    assert!(!stdout.contains(token));
}

#[test]
fn token_passed_as_an_argument_is_refused_without_echoing_it() {
    let token = "secret-token-in-argv-z9y8x7";
    let (code, stdout, stderr) = run_failure(
        &[
            "mcp",
            "stdio",
            "--url",
            "http://127.0.0.1:1",
            "--token",
            token,
        ],
        &[("POPH_MCP_TOKEN", "another-token-value")],
    );
    assert_ne!(code, Some(0));
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("refusing a token given as an argument"),
        "{stderr}"
    );
    assert!(!stderr.contains(token));
    assert!(!stdout.contains(token));
}

#[test]
fn url_with_credentials_is_refused() {
    let token = "secret-token-in-url-q1w2e3";
    let (code, stdout, stderr) = run_failure(
        &[
            "mcp",
            "stdio",
            "--url",
            &format!("https://user:{token}@harness.example.test"),
        ],
        &[("POPH_MCP_TOKEN", token)],
    );
    assert_ne!(code, Some(0));
    assert!(stdout.is_empty());
    assert!(stderr.contains("credentials"), "{stderr}");
    assert!(!stderr.contains(token));
    assert!(!stdout.contains(token));
}
