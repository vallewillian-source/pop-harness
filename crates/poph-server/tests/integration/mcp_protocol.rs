use crate::common;

use common::mcp::{Scenario, discover_body};
use poph_store::{Audience, Level};
use reqwest::Method;
use rmcp::model::ClientConfig;
use rmcp::model::{CallToolRequestParams, ProtocolVersion, ResultType};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ClientLifecycleMode, ClientServiceExt};
use serde_json::{Value, json};

fn transport_config(url: &str, token: &str) -> StreamableHttpClientTransportConfig {
    StreamableHttpClientTransportConfig::with_uri(url.to_string()).auth_header(token.to_string())
}

async fn connect_discover(
    url: &str,
    token: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    ClientConfig::default()
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(transport_config(url, token)),
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .expect("discover connection")
}

async fn connect_legacy(
    url: &str,
    token: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let mut config = ClientConfig::default();
    config.protocol_version = ProtocolVersion::V_2025_11_25;
    config
        .serve_with_lifecycle(
            StreamableHttpClientTransport::from_config(transport_config(url, token)),
            ClientLifecycleMode::Initialize,
        )
        .await
        .expect("legacy connection")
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
async fn discover_list_and_call_work_in_both_protocol_versions() {
    let scenario = Scenario::spawn("protocol-both", None, |_, _| {}).await;
    let org = scenario.org("protocol-org");
    scenario.enable_org(
        org,
        true,
        "[\"org\"]",
        poph_store::ExternalActions::default(),
    );
    let token = scenario.token(Some(org), "protocol-read", Some(Level::Read), Audience::Mcp);
    let url = scenario.mcp_url(None);

    let client = connect_discover(&url, &token).await;
    assert_eq!(
        client.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2026_07_28
    );
    let tools = client.list_tools(None).await.expect("tools/list");
    assert_eq!(tools.result_type, Some(ResultType::COMPLETE));
    assert_eq!(tools.ttl_ms, Some(60_000));
    let names: Vec<&str> = tools.tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(
        names,
        vec![
            "channel_manifest_get",
            "channel_manifests_list",
            "instance_status",
            "org_get",
        ]
    );
    assert_eq!(
        tools.tools[0].input_schema["$schema"],
        json!("https://json-schema.org/draft/2020-12/schema")
    );

    let status = client
        .call_tool(CallToolRequestParams::new("instance_status"))
        .await
        .expect("instance_status");
    assert_eq!(status.is_error, Some(false));
    let structured = status
        .structured_content
        .clone()
        .expect("structured content");
    assert_eq!(structured["status"], json!("ok"));
    assert_eq!(structured["version"], json!(poph_server::VERSION));
    assert!(structured["databases"]["harness"].is_number());
    assert!(text_of(&status).contains("status"));

    let org_result = client
        .call_tool(CallToolRequestParams::new("org_get"))
        .await
        .expect("org_get");
    assert_eq!(org_result.is_error, Some(false));
    let org_json = org_result
        .structured_content
        .clone()
        .expect("structured org");
    assert_eq!(org_json["id"], json!(org.to_string()));
    assert_eq!(org_json["slug"], json!("protocol-org"));
    client.cancel().await.expect("cancel");

    let legacy = connect_legacy(&url, &token).await;
    assert_eq!(
        legacy.peer_info().expect("peer info").protocol_version,
        ProtocolVersion::V_2025_11_25
    );
    let legacy_tools = legacy.list_tools(None).await.expect("legacy tools/list");
    assert_eq!(legacy_tools.tools.len(), 4);
    let legacy_status = legacy
        .call_tool(CallToolRequestParams::new("instance_status"))
        .await
        .expect("legacy instance_status");
    assert_eq!(legacy_status.is_error, Some(false));
    assert_eq!(
        legacy_status.structured_content.expect("legacy structured")["status"],
        json!("ok")
    );
    legacy.cancel().await.expect("cancel");
}

#[tokio::test]
async fn disabled_org_query_filters_and_unknown_tool() {
    let scenario = Scenario::spawn("protocol-filters", None, |_, _| {}).await;
    let org = scenario.org("filters-org");
    let token = scenario.token(Some(org), "filters-read", Some(Level::Read), Audience::Mcp);
    let url = scenario.mcp_url(None);

    let client = connect_discover(&url, &token).await;
    let tools = client.list_tools(None).await.expect("disabled tools/list");
    assert!(tools.tools.is_empty());
    let denied = client
        .call_tool(CallToolRequestParams::new("org_get"))
        .await
        .expect("disabled org call is a tool error");
    assert_eq!(denied.is_error, Some(true));
    assert_eq!(
        denied.structured_content,
        Some(json!({"error": "org_disabled"}))
    );
    assert!(text_of(&denied).contains("MCP is disabled for this organization"));
    client.cancel().await.expect("cancel");

    scenario.enable_org(org, true, "[]", poph_store::ExternalActions::default());

    let filtered = connect_discover(&scenario.mcp_url(Some("toolsets=access")), &token).await;
    let tools = filtered.list_tools(None).await.expect("toolset filter");
    assert!(tools.tools.is_empty());
    filtered.cancel().await.expect("cancel");

    let read_only = connect_discover(
        &scenario.mcp_url(Some("toolsets=org&read_only=true")),
        &token,
    )
    .await;
    let tools = read_only.list_tools(None).await.expect("read only list");
    assert_eq!(tools.tools.len(), 4);
    let unknown = read_only
        .call_tool(CallToolRequestParams::new("missing_tool"))
        .await
        .expect_err("unknown tool");
    assert!(matches!(
        unknown,
        rmcp::service::ServiceError::McpError(data)
            if data.code == rmcp::model::ErrorCode::INVALID_PARAMS
                && data.message.contains("unknown tool")
    ));
    read_only.cancel().await.expect("cancel");
}

#[tokio::test]
async fn protected_resource_metadata_on_both_well_known_paths() {
    let scenario = Scenario::spawn("protocol-prm", None, |_, _| {}).await;
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let response = scenario
            .client
            .get(format!("{}{path}", scenario.base))
            .send()
            .await
            .expect("PRM request");
        assert_eq!(response.status(), 200, "{path}");
        let body: Value = response.json().await.expect("PRM JSON");
        assert_eq!(
            body,
            json!({
                "resource": format!("{}/mcp", scenario.base),
                "bearer_methods_supported": ["header"],
                "scopes_supported": ["mcp:read"],
                "resource_name": "POP Harness MCP",
            })
        );
    }
}

#[tokio::test]
async fn public_base_url_drives_prm_and_instance_disabled_answers_404_and_405() {
    let scenario = Scenario::spawn("protocol-disabled", None, |config, _| {
        config.mcp.enabled = false;
        config.mcp.public_base_url = "https://mcp.example.test/".to_owned();
    })
    .await;
    let prm = scenario
        .client
        .get(format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            scenario.base
        ))
        .send()
        .await
        .expect("PRM");
    assert_eq!(prm.status(), 200);
    let body: Value = prm.json().await.expect("PRM JSON");
    assert_eq!(body["resource"], json!("https://mcp.example.test/mcp"));

    let post = scenario
        .raw_mcp(Method::POST, None, None, Some(discover_body()), None)
        .await;
    assert_eq!(post.status(), 404);
    for method in [Method::GET, Method::DELETE] {
        let response = scenario.raw_mcp(method, None, None, None, None).await;
        assert_eq!(response.status(), 405);
        assert_eq!(response.headers()["allow"], "POST");
    }
}
