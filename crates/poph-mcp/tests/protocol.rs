use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use http::Method;
use poph_mcp::catalogue::spec::{ArgMapping, Effect, ShapingHints, ToolSpec, Toolset, UploadArg};
use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use poph_mcp::executor::{ApiBody, ApiExecutor, ApiRequest, ApiResponse, ExecutorError};
use poph_mcp::policy::{Effective, ExternalActions, Level};
use poph_mcp::server::{McpServer, RequestSettings, ServerLimits, SettingsSource};
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ClientCapabilities,
    ClientConfig, ErrorCode, Implementation, ProtocolVersion, RequestStateCodec, ResultType,
};
use rmcp::service::ServiceError;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

fn openapi() -> Value {
    serde_json::from_str(include_str!("fixtures/openapi-mini.json")).expect("valid fixture")
}

fn list_spec() -> ToolSpec {
    ToolSpec::new(
        "things_list",
        "List things",
        "Lists things in an organization.",
        Toolset::Org,
        Method::GET,
        "/admin/v1/orgs/{org_id}/things",
        Effect::Read,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id"])
            .with_query(["q", "limit"]),
    )
    .with_shaping(ShapingHints::pagination("cursor", "next_cursor"))
    .with_concise_fields(["debug"])
    .with_untrusted_fields(["text"])
}

fn create_spec() -> ToolSpec {
    ToolSpec::new(
        "things_create",
        "Create thing",
        "Creates a thing.",
        Toolset::Org,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        Effect::Write,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id", "thing_id"])
            .with_body(["title", "count"]),
    )
}

fn upload_spec() -> ToolSpec {
    ToolSpec::new(
        "things_upload",
        "Upload thing file",
        "Uploads a file to a thing.",
        Toolset::Org,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}/upload",
        Effect::Write,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id", "thing_id"])
            .with_upload([UploadArg::new("content", "file")]),
    )
}

fn two_tool_catalogue() -> Catalogue {
    Catalogue::from_specs(
        vec![list_spec(), create_spec()],
        &openapi(),
        CatalogueSettings::default(),
    )
    .expect("catalogue")
}

fn upload_catalogue() -> Catalogue {
    Catalogue::from_specs(
        vec![list_spec(), create_spec(), upload_spec()],
        &openapi(),
        CatalogueSettings::default(),
    )
    .expect("catalogue")
}

#[derive(Clone)]
struct FakeExecutor {
    requests: Arc<Mutex<Vec<ApiRequest>>>,
}

impl FakeExecutor {
    fn new() -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<ApiRequest> {
        self.requests.lock().expect("requests lock").clone()
    }
}

#[async_trait]
impl ApiExecutor for FakeExecutor {
    async fn call(&self, request: ApiRequest) -> Result<ApiResponse, ExecutorError> {
        self.requests
            .lock()
            .expect("requests lock")
            .push(request.clone());
        if request.path.ends_with("/upload") {
            return Ok(ApiResponse::json(200, &json!({"ok": true})));
        }
        if request.method == Method::POST {
            return Ok(ApiResponse::json(
                201,
                &json!({"id": "1", "title": "created"}),
            ));
        }
        if request
            .query
            .iter()
            .any(|(name, value)| name == "q" && value == "missing")
        {
            return Ok(ApiResponse {
                status: 404,
                content_type: Some("application/json".to_string()),
                body: br#"{"error":{"message":"thing not found"}}"#.to_vec(),
            });
        }
        Ok(ApiResponse::json(
            200,
            &json!({
                "items": [{"id": "1", "title": "Hello", "text": "untrusted"}],
                "next_cursor": null
            }),
        ))
    }
}

struct StaticSettings {
    value: RequestSettings,
}

impl SettingsSource for StaticSettings {
    fn settings(&self) -> RequestSettings {
        self.value.clone()
    }
}

fn base_settings(effective: Effective) -> RequestSettings {
    RequestSettings::new(effective)
        .with_org_id("org-1")
        .with_authorization("Bearer test-token")
}

async fn spawn(
    catalogue: Catalogue,
    settings: RequestSettings,
) -> (
    String,
    FakeExecutor,
    CancellationToken,
    tokio::task::JoinHandle<()>,
) {
    let executor = FakeExecutor::new();
    let server = McpServer::new(
        catalogue,
        Arc::new(executor.clone()),
        Arc::new(StaticSettings { value: settings }),
    );
    let ct = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_cancellation_token(ct.child_token());
    let service: StreamableHttpService<McpServer, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let router = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let shutdown = ct.clone();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await;
    });
    (format!("http://{address}/mcp"), executor, ct, handle)
}

async fn connect_discover(
    url: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url.to_string()),
    );
    ClientConfig::default()
        .serve_with_lifecycle(
            transport,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("discover connection")
}

async fn connect_legacy(
    url: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let transport = StreamableHttpClientTransport::from_config(
        StreamableHttpClientTransportConfig::with_uri(url.to_string()),
    );
    let mut config = ClientConfig::default();
    config.protocol_version = ProtocolVersion::V_2025_11_25;
    config
        .serve_with_lifecycle(transport, ClientLifecycleMode::Initialize)
        .await
        .expect("legacy connection")
}

fn arguments(pairs: &[(&str, Value)]) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    map
}

fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .first()
        .and_then(|block| block.as_text())
        .map(|text| text.text.clone())
        .unwrap_or_default()
}

#[tokio::test]
async fn discover_reports_both_versions_and_server_info() {
    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin)),
    )
    .await;
    let client = reqwest::Client::new();
    let response = client
        .post(&url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2026-07-28")
        .header("Mcp-Method", "server/discover")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "server/discover",
            "params": {
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientInfo": {
                        "name": "test-client",
                        "version": "1.0.0"
                    },
                    "io.modelcontextprotocol/clientCapabilities": {}
                }
            }
        }))
        .send()
        .await
        .expect("discover request");
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("json body");
    let result = &body["result"];
    assert_eq!(result["resultType"], json!("complete"));
    assert_eq!(
        result["supportedVersions"],
        json!(["2026-07-28", "2025-11-25"])
    );
    assert_eq!(result["cacheScope"], json!("private"));
    assert!(result["ttlMs"].is_u64());
    let capabilities = result["capabilities"].as_object().expect("capabilities");
    assert!(capabilities.contains_key("tools"));
    assert!(capabilities.contains_key("resources"));
    assert!(capabilities.contains_key("prompts"));
    assert!(!capabilities.contains_key("logging"));
    assert!(capabilities["tools"].get("listChanged").is_none());
    assert!(capabilities["resources"].get("listChanged").is_none());
    assert!(capabilities["prompts"].get("listChanged").is_none());
    let server_info = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(server_info["name"], json!("pop-harness"));
    assert_eq!(server_info["version"], json!(env!("CARGO_PKG_VERSION")));
    let catalogue = two_tool_catalogue();
    let names: Vec<&str> = catalogue
        .tools()
        .iter()
        .map(|tool| tool.spec.name.as_str())
        .collect();
    println!(
        "server/discover supportedVersions={} tools={names:?}",
        result["supportedVersions"]
    );
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn discover_mode_client_lists_and_calls_tools_with_cache_hints() {
    let (url, executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin)),
    )
    .await;
    let client = connect_discover(&url).await;
    assert_eq!(
        client.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2026_07_28
    );
    let tools = client.list_tools(None).await.expect("tools/list");
    assert_eq!(tools.result_type, Some(ResultType::COMPLETE));
    assert_eq!(tools.ttl_ms, Some(60_000));
    assert_eq!(tools.cache_scope, Some(CacheScope::Private));
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, vec!["things_create", "things_list"]);
    let list_tool = &tools.tools[1];
    assert_eq!(list_tool.title.as_deref(), Some("List things"));
    assert_eq!(
        list_tool.input_schema["$schema"],
        json!("https://json-schema.org/draft/2020-12/schema")
    );
    assert!(list_tool.input_schema["properties"]["org_id"].is_object());
    assert_eq!(
        list_tool.input_schema["properties"]["response_format"]["enum"],
        json!(["concise", "detailed"])
    );
    assert!(list_tool.output_schema.is_some());
    let annotations = list_tool.annotations.as_ref().expect("annotations");
    assert_eq!(annotations.read_only_hint, Some(true));
    assert_eq!(annotations.open_world_hint, Some(false));
    let create_annotations = tools.tools[0]
        .annotations
        .as_ref()
        .expect("create annotations");
    assert_eq!(create_annotations.read_only_hint, Some(false));
    assert_eq!(create_annotations.destructive_hint, Some(false));

    let read = client
        .call_tool(
            CallToolRequestParams::new("things_list")
                .with_arguments(arguments(&[("q", json!("hello")), ("limit", json!(5))])),
        )
        .await
        .expect("things_list");
    assert_eq!(read.is_error, Some(false));
    assert_eq!(read.result_type, Some(ResultType::COMPLETE));
    assert_eq!(
        read.structured_content,
        Some(json!({
            "items": [{"id": "1", "title": "Hello", "text": "untrusted"}],
            "next_cursor": null
        }))
    );
    let read_text = text_of(&read);
    assert!(read_text.contains("<untrusted-data field=\\\"text\\\">"));
    assert!(read_text.contains("Hello"));
    let first_request = executor.requests()[0].clone();
    assert_eq!(first_request.method, Method::GET);
    assert_eq!(first_request.path, "/admin/v1/orgs/org-1/things");
    assert_eq!(
        first_request.query,
        vec![
            ("q".to_string(), "hello".to_string()),
            ("limit".to_string(), "5".to_string())
        ]
    );
    assert_eq!(
        first_request
            .authorization
            .as_ref()
            .map(|secret| secret.expose().as_str()),
        Some("Bearer test-token")
    );

    let write = client
        .call_tool(
            CallToolRequestParams::new("things_create").with_arguments(arguments(&[
                ("thing_id", json!("t-1")),
                ("title", json!("New thing")),
                ("count", json!(2)),
            ])),
        )
        .await
        .expect("things_create");
    assert_eq!(write.is_error, Some(false));
    assert_eq!(
        write.structured_content,
        Some(json!({"id": "1", "title": "created"}))
    );
    let second_request = executor.requests()[1].clone();
    assert_eq!(second_request.method, Method::POST);
    assert_eq!(second_request.path, "/admin/v1/orgs/org-1/things/t-1");
    assert_eq!(
        second_request.body,
        ApiBody::Json(json!({"title": "New thing", "count": 2}))
    );

    let failure = client
        .call_tool(
            CallToolRequestParams::new("things_list")
                .with_arguments(arguments(&[("q", json!("missing"))])),
        )
        .await
        .expect("execution error is a tool result");
    assert_eq!(failure.is_error, Some(true));
    let failure_text = text_of(&failure);
    assert!(failure_text.contains("HTTP 404"));
    assert!(failure_text.contains("thing not found"));
    assert!(!failure_text.contains("Bearer test-token"));

    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn legacy_client_uses_initialize_handshake() {
    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin)),
    )
    .await;
    let client = connect_legacy(&url).await;
    assert_eq!(
        client.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2025_11_25
    );
    let tools = client.list_tools(None).await.expect("tools/list");
    assert_eq!(tools.tools.len(), 2);
    assert_eq!(tools.result_type, None);
    assert_eq!(tools.ttl_ms, None);
    let result = client
        .call_tool(
            CallToolRequestParams::new("things_list")
                .with_arguments(arguments(&[("q", json!("legacy"))])),
        )
        .await
        .expect("things_list");
    assert_eq!(result.is_error, Some(false));
    assert!(text_of(&result).contains("Hello"));
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn read_level_key_cannot_list_or_call_write_tools() {
    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Read)),
    )
    .await;
    let client = connect_discover(&url).await;
    let tools = client.list_tools(None).await.expect("tools/list");
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, vec!["things_list"]);
    let denied = client
        .call_tool(
            CallToolRequestParams::new("things_create")
                .with_arguments(arguments(&[("thing_id", json!("t-1"))])),
        )
        .await
        .expect("denial is a tool error");
    assert_eq!(denied.is_error, Some(true));
    assert_eq!(
        denied.structured_content,
        Some(json!({"error": "insufficient_scope", "required_scope": "mcp:write"}))
    );
    assert!(text_of(&denied).contains("insufficient scope"));
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn toolset_filter_read_only_cap_and_disabled_org_apply() {
    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Write).read_only(true)),
    )
    .await;
    let client = connect_discover(&url).await;
    let tools = client.list_tools(None).await.expect("tools/list");
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, vec!["things_list"]);
    let denied = client
        .call_tool(
            CallToolRequestParams::new("things_create")
                .with_arguments(arguments(&[("thing_id", json!("t-1"))])),
        )
        .await
        .expect("denied read-only");
    assert_eq!(denied.is_error, Some(true));
    assert_eq!(
        denied.structured_content,
        Some(json!({"error": "insufficient_scope", "required_scope": "mcp:write"}))
    );
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;

    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin).with_toolsets([Toolset::Access])),
    )
    .await;
    let client = connect_discover(&url).await;
    let tools = client.list_tools(None).await.expect("tools/list");
    assert!(tools.tools.is_empty());
    let denied = client
        .call_tool(CallToolRequestParams::new("things_list"))
        .await
        .expect("disabled toolset");
    assert_eq!(denied.is_error, Some(true));
    assert_eq!(
        denied.structured_content,
        Some(json!({"error": "toolset_disabled", "toolset": "org"}))
    );
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;

    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin)).enabled(false),
    )
    .await;
    let client = connect_discover(&url).await;
    let tools = client.list_tools(None).await.expect("tools/list");
    assert!(tools.tools.is_empty());
    let denied = client
        .call_tool(CallToolRequestParams::new("things_list"))
        .await
        .expect("disabled org");
    assert_eq!(denied.is_error, Some(true));
    assert_eq!(
        denied.structured_content,
        Some(json!({"error": "org_disabled"}))
    );
    assert!(text_of(&denied).contains("MCP is disabled for this organization"));
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn protocol_errors_cover_unknown_tools_and_invalid_parameters() {
    let (url, _executor, ct, handle) = spawn(
        two_tool_catalogue(),
        base_settings(Effective::for_level(Level::Admin)),
    )
    .await;
    let client = connect_discover(&url).await;
    let error = client
        .call_tool(CallToolRequestParams::new("missing_tool"))
        .await
        .expect_err("unknown tool");
    match error {
        ServiceError::McpError(data) => {
            assert_eq!(data.code, ErrorCode::INVALID_PARAMS);
            assert!(data.message.contains("unknown tool"));
        }
        other => panic!("unexpected error {other:?}"),
    }
    let error = client
        .call_tool(
            CallToolRequestParams::new("things_list")
                .with_arguments(arguments(&[("response_format", json!("verbose"))])),
        )
        .await
        .expect_err("invalid response_format");
    assert!(matches!(
        error,
        ServiceError::McpError(data) if data.code == ErrorCode::INVALID_PARAMS
    ));
    let error = client
        .call_tool(
            CallToolRequestParams::new("things_create")
                .with_arguments(arguments(&[("title", json!("Missing id"))])),
        )
        .await
        .expect_err("missing path argument");
    assert!(matches!(
        error,
        ServiceError::McpError(data) if data.code == ErrorCode::INVALID_PARAMS
    ));
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

#[tokio::test]
async fn uploads_apply_cap_mime_and_forward_multipart() {
    let executor = FakeExecutor::new();
    let requests = executor.requests.clone();
    let server = McpServer::new(
        upload_catalogue(),
        Arc::new(FakeExecutor {
            requests: requests.clone(),
        }),
        Arc::new(StaticSettings {
            value: base_settings(Effective::for_level(Level::Admin)),
        }),
    )
    .with_limits(ServerLimits {
        max_upload_bytes: 4,
        ..ServerLimits::default()
    });
    let ct = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_cancellation_token(ct.child_token());
    let service: StreamableHttpService<McpServer, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let router = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let shutdown = ct.clone();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await;
    });
    let url = format!("http://{address}/mcp");
    let client = connect_discover(&url).await;
    let data = vec![1_u8, 2, 3];
    let encoded = STANDARD.encode(&data);
    let ok = client
        .call_tool(
            CallToolRequestParams::new("things_upload").with_arguments(arguments(&[
                ("thing_id", json!("t-1")),
                ("content", json!(encoded)),
                ("filename", json!("photo.png")),
                ("content_type", json!("image/png")),
            ])),
        )
        .await
        .expect("upload succeeds");
    assert_eq!(ok.is_error, Some(false));
    let request = executor.requests().last().cloned().expect("captured");
    match request.body {
        ApiBody::Multipart(parts) => {
            assert_eq!(parts.len(), 1);
            assert_eq!(parts[0].name, "file");
            assert_eq!(parts[0].filename.as_deref(), Some("photo.png"));
            assert_eq!(parts[0].content_type.as_deref(), Some("image/png"));
            assert_eq!(parts[0].data, data);
        }
        other => panic!("unexpected body {other:?}"),
    }
    let bad_mime = client
        .call_tool(
            CallToolRequestParams::new("things_upload").with_arguments(arguments(&[
                ("thing_id", json!("t-1")),
                ("content", json!(encoded)),
                ("filename", json!("page.html")),
                ("content_type", json!("text/html")),
            ])),
        )
        .await
        .expect_err("mime rejection");
    assert!(matches!(
        bad_mime,
        ServiceError::McpError(data)
            if data.code == ErrorCode::INVALID_PARAMS && data.message.contains("not allowed")
    ));
    let too_large = client
        .call_tool(
            CallToolRequestParams::new("things_upload").with_arguments(arguments(&[
                ("thing_id", json!("t-1")),
                ("content", json!(STANDARD.encode(vec![1_u8, 2, 3, 4, 5]))),
                ("filename", json!("photo.png")),
                ("content_type", json!("image/png")),
            ])),
        )
        .await
        .expect_err("cap rejection");
    assert!(matches!(
        too_large,
        ServiceError::McpError(data)
            if data.code == ErrorCode::INVALID_PARAMS && data.message.contains("exceeds the maximum")
    ));
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

fn external_spec() -> ToolSpec {
    ToolSpec::new(
        "things_send",
        "Send thing",
        "Sends a thing to an external service.",
        Toolset::Org,
        Method::POST,
        "/admin/v1/orgs/{org_id}/things/{thing_id}",
        Effect::External,
    )
    .with_args(
        ArgMapping::new()
            .with_path(["org_id", "thing_id"])
            .with_body(["title"]),
    )
}

#[tokio::test]
async fn expired_confirmation_state_is_rejected_without_executing() {
    let catalogue = Catalogue::from_specs(
        vec![external_spec()],
        &openapi(),
        CatalogueSettings::default(),
    )
    .expect("catalogue");
    let executor = FakeExecutor::new();
    let codec = RequestStateCodec::try_new(vec![7_u8; 32]).expect("codec");
    let server = McpServer::new(
        catalogue,
        Arc::new(executor.clone()),
        Arc::new(StaticSettings {
            value: base_settings(
                Effective::for_level(Level::Admin)
                    .with_external_actions(ExternalActions::ConfirmWhenSupported),
            ),
        }),
    )
    .with_limits(ServerLimits {
        confirmation_ttl: Duration::from_millis(60),
        ..ServerLimits::default()
    })
    .with_request_state_codec(Arc::new(codec));
    let ct = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_cancellation_token(ct.child_token());
    let service: StreamableHttpService<McpServer, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let router = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let shutdown = ct.clone();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await;
    });
    let url = format!("http://{address}/mcp");
    let capabilities = ClientCapabilities::builder().enable_elicitation().build();
    let client_config =
        ClientConfig::new(capabilities, Implementation::new("expiry-client", "1.0.0"))
            .with_protocol_version(ProtocolVersion::V_2026_07_28);
    let client = client_config
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(
                StreamableHttpClientTransportConfig::with_uri(url),
            ),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("expiry client");
    let args = arguments(&[("thing_id", json!("t-1")), ("title", json!("send"))]);
    let first = client
        .call_tool_once(CallToolRequestParams::new("things_send").with_arguments(args.clone()))
        .await
        .expect("input required");
    let CallToolResponse::InputRequired(required) = first else {
        panic!("expected input_required");
    };
    let state = required.request_state.expect("request state");
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut responses = BTreeMap::new();
    responses.insert(
        "confirm".to_string(),
        json!({"action": "accept", "content": {"confirm": true}}),
    );
    let retry = client
        .call_tool_once(
            CallToolRequestParams::new("things_send")
                .with_arguments(args)
                .with_request_state(state)
                .with_input_responses(responses),
        )
        .await
        .expect("expired retry");
    let CallToolResponse::Complete(result) = retry else {
        panic!("expected tool error");
    };
    assert_eq!(result.is_error, Some(true));
    assert!(
        text_of(&result).contains("invalid, tampered or expired"),
        "{}",
        text_of(&result)
    );
    assert!(executor.requests().is_empty());
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}

async fn connect_eliciting(
    url: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let capabilities = ClientCapabilities::builder().enable_elicitation().build();
    let config = ClientConfig::new(
        capabilities,
        Implementation::new("capacity-client", "1.0.0"),
    )
    .with_protocol_version(ProtocolVersion::V_2026_07_28);
    config
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(
                StreamableHttpClientTransportConfig::with_uri(url.to_string()),
            ),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("eliciting client")
}

async fn issue_challenge(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ClientConfig>,
    title: &str,
) -> Result<String, String> {
    let args = arguments(&[("thing_id", json!("t-1")), ("title", json!(title))]);
    let response = client
        .call_tool_once(CallToolRequestParams::new("things_send").with_arguments(args))
        .await
        .expect("challenge response");
    match response {
        CallToolResponse::InputRequired(required) => required
            .request_state
            .ok_or_else(|| "missing request state".to_owned()),
        CallToolResponse::Complete(result) => Err(text_of(&result)),
        _ => Err("unexpected response".to_owned()),
    }
}

#[tokio::test]
async fn challenge_capacity_fails_closed_and_expiry_frees_capacity() {
    let catalogue = Catalogue::from_specs(
        vec![external_spec()],
        &openapi(),
        CatalogueSettings::default(),
    )
    .expect("catalogue");
    let executor = FakeExecutor::new();
    let codec = RequestStateCodec::try_new(vec![9_u8; 32]).expect("codec");
    let server = McpServer::new(
        catalogue,
        Arc::new(executor.clone()),
        Arc::new(StaticSettings {
            value: base_settings(
                Effective::for_level(Level::Admin)
                    .with_external_actions(ExternalActions::ConfirmWhenSupported),
            ),
        }),
    )
    .with_limits(ServerLimits {
        confirmation_ttl: Duration::from_millis(400),
        confirmation_capacity: 2,
        ..ServerLimits::default()
    })
    .with_request_state_codec(Arc::new(codec));
    let ct = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_cancellation_token(ct.child_token());
    let service: StreamableHttpService<McpServer, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(server.clone()), Default::default(), config);
    let router = axum::Router::new().route_service("/mcp", service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("listener");
    let address = listener.local_addr().expect("address");
    let shutdown = ct.clone();
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move { shutdown.cancelled_owned().await })
            .await;
    });
    let url = format!("http://{address}/mcp");
    let client = connect_eliciting(&url).await;

    let first = issue_challenge(&client, "one")
        .await
        .expect("first challenge");
    let second = issue_challenge(&client, "two")
        .await
        .expect("second challenge");
    let capacity = issue_challenge(&client, "three")
        .await
        .expect_err("capacity must fail closed");
    assert!(capacity.contains("capacity"), "{capacity}");

    let mut decline = BTreeMap::new();
    decline.insert("confirm".to_string(), json!({"action": "decline"}));
    let mut accept = BTreeMap::new();
    accept.insert(
        "confirm".to_string(),
        json!({"action": "accept", "content": {"confirm": true}}),
    );
    let args = |title: &str| arguments(&[("thing_id", json!("t-1")), ("title", json!(title))]);

    let declined = client
        .call_tool_once(
            CallToolRequestParams::new("things_send")
                .with_arguments(args("one"))
                .with_request_state(first.clone())
                .with_input_responses(decline),
        )
        .await
        .expect("decline response");
    let CallToolResponse::Complete(declined) = declined else {
        panic!("expected tool error");
    };
    assert_eq!(declined.is_error, Some(true));
    assert!(
        text_of(&declined).contains("declined"),
        "{}",
        text_of(&declined)
    );

    let replay = client
        .call_tool_once(
            CallToolRequestParams::new("things_send")
                .with_arguments(args("one"))
                .with_request_state(first)
                .with_input_responses(accept.clone()),
        )
        .await
        .expect("replay response");
    let CallToolResponse::Complete(replay) = replay else {
        panic!("expected tool error");
    };
    assert_eq!(replay.is_error, Some(true));
    assert!(
        text_of(&replay).contains("unavailable"),
        "{}",
        text_of(&replay)
    );
    assert!(executor.requests().is_empty());

    let third = issue_challenge(&client, "three")
        .await
        .expect("capacity freed by consumption");

    tokio::time::sleep(Duration::from_millis(500)).await;
    let fourth = issue_challenge(&client, "four")
        .await
        .expect("capacity freed by expiry");

    let expired = client
        .call_tool_once(
            CallToolRequestParams::new("things_send")
                .with_arguments(args("two"))
                .with_request_state(second)
                .with_input_responses(accept.clone()),
        )
        .await
        .expect("expired response");
    let CallToolResponse::Complete(expired) = expired else {
        panic!("expected tool error");
    };
    assert_eq!(expired.is_error, Some(true));
    assert!(
        text_of(&expired).contains("invalid, tampered or expired"),
        "{}",
        text_of(&expired)
    );
    assert!(executor.requests().is_empty());

    let accepted = client
        .call_tool_once(
            CallToolRequestParams::new("things_send")
                .with_arguments(args("four"))
                .with_request_state(fourth)
                .with_input_responses(accept),
        )
        .await
        .expect("accepted response");
    let CallToolResponse::Complete(accepted) = accepted else {
        panic!("expected tool result");
    };
    assert_eq!(accepted.is_error, Some(false), "{}", text_of(&accepted));
    assert_eq!(executor.requests().len(), 1);
    let _ = third;
    client.cancel().await.expect("cancel");
    ct.cancel();
    let _ = handle.await;
}
