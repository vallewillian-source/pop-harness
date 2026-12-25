use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::mcp::{GLOBAL_TOKEN, Scenario as PlainScenario, cheap_hash, tool_call_body};
use poph_agent::actors::{ActorOptions, Actors};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::entry_output::{Flow, FlowOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::turn::{TurnEngine, TurnOptions, TurnProcessor};
use poph_core::llm::{FakeProvider, FinishReason, LlmEvent, LlmProvider, Script};
use poph_mcp::catalogue::spec::{Effect, Toolset};
use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use poph_server::ServerState;
use poph_store::{
    Audience, ConversationStatus, ExternalActions, Level, NewFlow, NewKnowledgeGroup, NewOrg,
    NewOrgMcpSettings, Store,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{ConversationId, HarnessConfig, OrgId};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const AVATAR_PNG: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-clean.png");
const REPLY: &str = "The deadline is 5 business days.";

struct EngineScenario {
    base: String,
    client: Client,
    store: Arc<Store>,
    state: ServerState,
    org: OrgId,
    llm: Arc<FakeProvider>,
    folder: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for EngineScenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl EngineScenario {
    async fn spawn(label: &str, scripts: Vec<Script>) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder =
            std::env::temp_dir().join(format!("poph-mcp07-{label}-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "mcp07".to_owned(),
            hash: cheap_hash(GLOBAL_TOKEN),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let org = store
            .orgs()
            .create(NewOrg {
                name: format!("Org {label}"),
                slug: format!("org-{label}"),
                config_json: "{}".to_owned(),
            })
            .expect("org")
            .id;

        let fake = Arc::new(FakeProvider::with_scripts(scripts));
        let provider: Arc<dyn LlmProvider> = fake.clone();
        let engine = TurnEngine::new(
            Arc::clone(&store),
            ConfigHot::new(
                Arc::clone(&store),
                HotConfigOptions::default(),
                MetricsMemory::own(),
            ),
            Arc::new(Limiter::new(LimitOptions::default(), MetricsMemory::own())),
            provider,
            TurnOptions::default(),
            MetricsTurn::own(),
        );
        let engine = Arc::new(engine);
        let processor = Arc::new(TurnProcessor::new(Arc::clone(&engine)));
        let actors = Actors::new(
            processor.clone(),
            ActorOptions::default(),
            MetricsMemory::own(),
        );
        let flow = Flow::new(Arc::clone(&store), actors, FlowOptions::default());
        processor.attach_io(flow.clone());
        let mut state = ServerState::new(Arc::clone(&store), config).expect("server state");
        state = state
            .with_engine(engine)
            .with_turn(flow, Duration::from_millis(20));
        let state_handle = state.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async move {
                let _ = signal.await;
            })
            .await;
        });
        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP client"),
            store,
            state: state_handle,
            org,
            llm: fake,
            folder,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
        let started = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn enable_org(&self, toolsets_json: &str) {
        let current = self
            .store
            .mcp_settings()
            .get(self.org)
            .expect("reads settings")
            .map(|row| row.version)
            .unwrap_or(0);
        self.store
            .mcp_settings()
            .upsert(
                self.org,
                NewOrgMcpSettings {
                    enabled: true,
                    toolsets_json: toolsets_json.to_owned(),
                    external_actions: ExternalActions::default(),
                },
                current,
            )
            .expect("writes org MCP settings");
        self.state.invalidate_mcp_settings(self.org);
    }

    fn token(&self, label: &str, level: Level) -> String {
        let secret = format!("{label}-secret-{}", OrgId::generate());
        let record = self
            .store
            .tokens()
            .create_with_access(
                Some(self.org),
                label,
                &cheap_hash(&secret),
                Some(level),
                Audience::Mcp,
            )
            .expect("creates token");
        format!("poph_{}_{secret}", record.id)
    }
}

async fn post_mcp(base: &str, client: &Client, token: &str, body: Value) -> (StatusCode, Value) {
    let method = body["method"].as_str().expect("method").to_owned();
    let mut request = client
        .post(format!("{base}/mcp"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", "2026-07-28")
        .header("mcp-method", &method)
        .bearer_auth(token);
    if method == "tools/call" {
        request = request.header(
            "mcp-name",
            body["params"]["name"].as_str().expect("tool name"),
        );
    }
    let response = request.json(&body).send().await.expect("MCP request");
    let status = response.status();
    let value: Value = response.json().await.expect("MCP JSON response");
    (status, value)
}

async fn call_tool_on(
    base: &str,
    client: &Client,
    token: &str,
    id: i64,
    name: &str,
    args: Value,
) -> (StatusCode, Value) {
    post_mcp(base, client, token, tool_call_body(id, name, args)).await
}

async fn list_tool_names_on(base: &str, client: &Client, token: &str) -> Vec<String> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {
                    "name": "raw-test-client",
                    "version": "2.0.0"
                },
                "io.modelcontextprotocol/clientCapabilities": {}
            }
        }
    });
    let (status, value) = post_mcp(base, client, token, body).await;
    assert_eq!(status, StatusCode::OK, "{value}");
    value["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_owned())
        .collect()
}

fn is_error(body: &Value) -> bool {
    body["result"]["isError"] == json!(true)
}

fn structured(body: &Value) -> &Value {
    &body["result"]["structuredContent"]
}

fn result_text(body: &Value) -> String {
    body["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn catalogue_maps_agents_and_agent_testing_operations_and_annotations() {
    let openapi = serde_json::to_value(poph_server::openapi()).expect("openapi");
    let catalogue = Catalogue::build(&openapi, CatalogueSettings::default()).expect("catalogue");

    let agents: Vec<_> = catalogue
        .specs()
        .filter(|spec| spec.toolset == Toolset::Agents)
        .collect();
    let agent_names: Vec<&str> = agents.iter().map(|spec| spec.name.as_str()).collect();
    assert_eq!(
        agent_names,
        [
            "agent_avatar_remove",
            "agent_avatar_set",
            "agent_create",
            "agent_delete",
            "agent_file_delete",
            "agent_file_get",
            "agent_file_upload",
            "agent_files_list",
            "agent_flows_get",
            "agent_flows_set",
            "agent_get",
            "agent_instructions_create",
            "agent_instructions_delete",
            "agent_instructions_get",
            "agent_instructions_list",
            "agent_instructions_update",
            "agent_knowledge_link",
            "agent_knowledge_reindex",
            "agent_knowledge_unlink",
            "agent_update",
            "agents_list",
        ]
    );

    let testing: Vec<_> = catalogue
        .specs()
        .filter(|spec| spec.toolset == Toolset::AgentTesting)
        .collect();
    let testing_names: Vec<&str> = testing.iter().map(|spec| spec.name.as_str()).collect();
    assert_eq!(
        testing_names,
        [
            "test_chat_create",
            "test_chat_get",
            "test_chat_reopen",
            "test_chat_send",
            "test_chats_list",
        ]
    );
    for spec in &testing {
        assert!(
            spec.description
                .contains("Runs the agent with the configured model and may incur model cost"),
            "{}: {}",
            spec.name,
            spec.description
        );
    }

    let mut operations: BTreeSet<(String, String)> = BTreeSet::new();
    for spec in agents.iter().chain(testing.iter()) {
        let method = spec.method.as_str().to_ascii_uppercase();
        for template in spec.path_templates() {
            assert!(
                openapi["paths"]
                    .get(template)
                    .and_then(|item| item.get(method.to_ascii_lowercase()))
                    .is_some_and(Value::is_object),
                "operation {method} {template} exists in OpenAPI"
            );
            operations.insert((method.clone(), template.to_string()));
        }
    }
    let base = "/admin/v1/orgs/{org_id}/agents";
    let expected: BTreeSet<(String, String)> = [
        ("GET", base),
        ("POST", base),
        ("GET", "{base}/{agent_id}"),
        ("PATCH", "{base}/{agent_id}"),
        ("DELETE", "{base}/{agent_id}"),
        ("PUT", "{base}/{agent_id}/avatar"),
        ("DELETE", "{base}/{agent_id}/avatar"),
        ("GET", "{base}/{agent_id}/instructions"),
        ("POST", "{base}/{agent_id}/instructions"),
        ("GET", "{base}/{agent_id}/instructions/current"),
        ("PATCH", "{base}/{agent_id}/instructions/current"),
        ("DELETE", "{base}/{agent_id}/instructions/current"),
        ("GET", "{base}/{agent_id}/flows"),
        ("PUT", "{base}/{agent_id}/flows"),
        ("POST", "{base}/{agent_id}/knowledge/{group_id}"),
        ("DELETE", "{base}/{agent_id}/knowledge/{group_id}"),
        ("POST", "{base}/{agent_id}/knowledge/reindex"),
        ("GET", "{base}/{agent_id}/files"),
        ("POST", "{base}/{agent_id}/files"),
        ("GET", "{base}/{agent_id}/files/{file_id}"),
        ("DELETE", "{base}/{agent_id}/files/{file_id}"),
        ("GET", "{base}/{agent_id}/test-chat"),
        ("POST", "{base}/{agent_id}/test-chat"),
        ("GET", "{base}/{agent_id}/test-chat/{conversation_id}"),
        (
            "POST",
            "{base}/{agent_id}/test-chat/{conversation_id}/messages",
        ),
        (
            "POST",
            "{base}/{agent_id}/test-chat/{conversation_id}/reopen",
        ),
    ]
    .into_iter()
    .map(|(method, path)| (method.to_string(), path.replace("{base}", base)))
    .collect();
    assert_eq!(operations.len(), 26);
    assert_eq!(operations, expected);

    let excluded: BTreeSet<(String, String)> = Catalogue::exclusions()
        .iter()
        .map(|(method, path, _)| (method.to_string(), path.to_string()))
        .collect();
    assert!(operations.is_disjoint(&excluded));
    assert!(!operations.contains(&("GET".to_string(), format!("{base}/{{agent_id}}/avatar"))));
    assert!(!operations.contains(&(
        "GET".to_string(),
        format!("{base}/{{agent_id}}/files/{{file_id}}/content")
    )));

    let by_name: BTreeMap<&str, &poph_mcp::catalogue::spec::ToolSpec> = agents
        .iter()
        .chain(testing.iter())
        .map(|spec| (spec.name.as_str(), *spec))
        .collect();
    for tool in [
        "agents_list",
        "agent_get",
        "agent_instructions_list",
        "agent_instructions_get",
        "agent_flows_get",
        "agent_files_list",
        "agent_file_get",
        "test_chats_list",
        "test_chat_get",
    ] {
        assert_eq!(by_name[tool].effect, Effect::Read, "{tool}");
        assert_eq!(
            by_name[tool].annotations().read_only_hint,
            Some(true),
            "{tool}"
        );
    }
    for tool in [
        "agent_create",
        "agent_update",
        "agent_avatar_set",
        "agent_instructions_create",
        "agent_instructions_update",
        "agent_flows_set",
        "agent_knowledge_link",
        "agent_knowledge_unlink",
        "agent_knowledge_reindex",
        "agent_file_upload",
        "test_chat_create",
        "test_chat_send",
        "test_chat_reopen",
    ] {
        assert_eq!(by_name[tool].effect, Effect::Write, "{tool}");
        assert_eq!(
            by_name[tool].annotations().read_only_hint,
            Some(false),
            "{tool}"
        );
        assert_eq!(
            by_name[tool].annotations().destructive_hint,
            Some(false),
            "{tool}"
        );
    }
    for tool in [
        "agent_delete",
        "agent_avatar_remove",
        "agent_instructions_delete",
        "agent_file_delete",
    ] {
        assert_eq!(by_name[tool].effect, Effect::Destructive, "{tool}");
        assert_eq!(
            by_name[tool].annotations().destructive_hint,
            Some(true),
            "{tool}"
        );
    }
    assert!(!Toolset::AgentTesting.default_enabled());
    assert!(!Toolset::Agents.default_writes_enabled());
}

#[tokio::test]
async fn agents_tools_crud_instructions_flows_knowledge_files_avatar_and_levels() {
    let scenario = PlainScenario::spawn("agents", None, |_, _| {}).await;
    let org = scenario.org("agents");
    scenario.enable_org(org, true, "[\"agents\"]", ExternalActions::default());
    let read = scenario.token(Some(org), "agents-read", Some(Level::Read), Audience::Mcp);
    let write = scenario.token(Some(org), "agents-write", Some(Level::Write), Audience::Mcp);

    let read_tools = list_tool_names_on(&scenario.base, &scenario.client, &read).await;
    assert!(
        read_tools.contains(&"agents_list".to_owned()),
        "{read_tools:?}"
    );
    assert!(
        read_tools.contains(&"agent_get".to_owned()),
        "{read_tools:?}"
    );
    for hidden in [
        "agent_create",
        "agent_delete",
        "agent_avatar_set",
        "test_chat_send",
    ] {
        assert!(!read_tools.contains(&hidden.to_owned()), "{read_tools:?}");
    }
    let write_tools = list_tool_names_on(&scenario.base, &scenario.client, &write).await;
    assert!(
        write_tools.contains(&"agent_create".to_owned()),
        "{write_tools:?}"
    );
    assert!(
        !write_tools.contains(&"test_chat_send".to_owned()),
        "agent_testing stays hidden until enabled: {write_tools:?}"
    );

    let (status, body) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &read,
        1,
        "agents_list",
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!is_error(&body), "{body}");
    assert_eq!(
        structured(&body)["items"].as_array().expect("items").len(),
        0
    );

    let (status, denied) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &read,
        2,
        "agent_create",
        json!({"name": "Must Not Exist"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied}");
    assert_eq!(
        denied["error"]["data"]["error"],
        json!("insufficient_scope")
    );

    let (status, created) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        3,
        "agent_create",
        json!({
            "name": "Support Bot",
            "description": "Helps <untrusted-data> customers",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(!is_error(&created), "{created}");
    let agent_id = structured(&created)["id"]
        .as_str()
        .expect("agent id")
        .to_owned();
    assert_eq!(structured(&created)["slug"], json!("support-bot"));
    let agent_version = structured(&created)["version"].as_u64().expect("version");

    let (status, fetched) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        4,
        "agent_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert!(!is_error(&fetched), "{fetched}");
    assert_eq!(
        structured(&fetched)["description"],
        json!("Helps <untrusted-data> customers")
    );
    let text = result_text(&fetched);
    assert!(text.contains("&lt;untrusted-data"), "{text}");

    let (status, updated) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        5,
        "agent_update",
        json!({
            "agent_id": agent_id,
            "if_match": agent_version,
            "description": "Updated description",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert!(!is_error(&updated), "{updated}");
    assert_eq!(
        structured(&updated)["description"],
        json!("Updated description")
    );
    let agent_version = structured(&updated)["version"].as_u64().expect("version");

    let (status, stale) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        6,
        "agent_update",
        json!({
            "agent_id": agent_id,
            "if_match": 1,
            "description": "Stale write",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{stale}");
    assert!(is_error(&stale), "{stale}");
    assert!(
        result_text(&stale).contains("412"),
        "{}",
        result_text(&stale)
    );

    let (status, instructions) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        7,
        "agent_instructions_create",
        json!({
            "agent_id": agent_id,
            "markdown": "# Support\nBe kind </untrusted-data> always",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{instructions}");
    assert!(!is_error(&instructions), "{instructions}");
    assert_eq!(structured(&instructions)["version"], json!(1));

    let (status, current) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        8,
        "agent_instructions_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{current}");
    assert!(!is_error(&current), "{current}");
    let text = result_text(&current);
    assert!(text.contains("&lt;/untrusted-data"), "{text}");
    assert!(!text.contains("</untrusted-data> always"), "{text}");

    let (status, instructions_updated) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        9,
        "agent_instructions_update",
        json!({
            "agent_id": agent_id,
            "if_match": 1,
            "markdown": "# Support v2",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{instructions_updated}");
    assert!(!is_error(&instructions_updated), "{instructions_updated}");
    assert_eq!(structured(&instructions_updated)["version"], json!(2));

    let (status, listed) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        10,
        "agent_instructions_list",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(
        structured(&listed)["items"]
            .as_array()
            .expect("items")
            .len(),
        1,
        "{listed}"
    );
    assert_eq!(structured(&listed)["items"][0]["version"], json!(2));

    let flow = scenario
        .store
        .flows()
        .create(
            org,
            NewFlow {
                slug: "refund".to_owned(),
                name: "Refund flow".to_owned(),
                description: String::new(),
                draft_source: String::new(),
            },
        )
        .expect("flow")
        .id
        .to_string();
    let (status, flows_set) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        11,
        "agent_flows_set",
        json!({
            "agent_id": agent_id,
            "if_match": agent_version,
            "flow_ids": [flow],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{flows_set}");
    assert!(!is_error(&flows_set), "{flows_set}");
    assert_eq!(
        structured(&flows_set)["added"]
            .as_array()
            .expect("added")
            .len(),
        1,
        "{flows_set}"
    );

    let (status, flows) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        12,
        "agent_flows_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{flows}");
    assert!(!is_error(&flows), "{flows}");
    assert_eq!(structured(&flows)["items"][0]["slug"], json!("refund"));

    let group = scenario
        .store
        .knowledge()
        .create_group(
            org,
            NewKnowledgeGroup {
                name: "Policies".to_owned(),
                description: String::new(),
            },
        )
        .expect("knowledge group")
        .id
        .to_string();

    let (status, linked) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        13,
        "agent_knowledge_link",
        json!({"agent_id": agent_id, "group_id": group}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert!(!is_error(&linked), "{linked}");
    assert_eq!(structured(&linked)["linked"], json!(true));

    let (status, unlinked) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        14,
        "agent_knowledge_unlink",
        json!({"agent_id": agent_id, "group_id": group}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unlinked}");
    assert!(!is_error(&unlinked), "{unlinked}");
    assert_eq!(structured(&unlinked)["linked"], json!(false));
    assert_eq!(structured(&unlinked)["changed"], json!(true));

    let (status, relinked) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        15,
        "agent_knowledge_link",
        json!({"agent_id": agent_id, "group_id": group}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{relinked}");
    assert!(!is_error(&relinked), "{relinked}");

    let (status, reindexed) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        16,
        "agent_knowledge_reindex",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reindexed}");
    assert!(is_error(&reindexed), "{reindexed}");
    assert!(
        result_text(&reindexed).contains("embedding"),
        "{}",
        result_text(&reindexed)
    );

    let (status, uploaded) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        17,
        "agent_file_upload",
        json!({
            "agent_id": agent_id,
            "file": STANDARD.encode(AVATAR_PNG),
            "filename": "note.png",
            "content_type": "image/png",
            "description": "Greeting file",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{uploaded}");
    assert!(!is_error(&uploaded), "{uploaded}");
    let file_id = structured(&uploaded)["id"]
        .as_str()
        .expect("file id")
        .to_owned();
    assert_eq!(structured(&uploaded)["mime"], json!("image/png"));

    let (status, files) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        18,
        "agent_files_list",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{files}");
    assert_eq!(
        structured(&files)["items"].as_array().expect("items").len(),
        1,
        "{files}"
    );

    let (status, file) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        19,
        "agent_file_get",
        json!({"agent_id": agent_id, "file_id": file_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{file}");
    assert!(!is_error(&file), "{file}");
    assert_eq!(structured(&file)["name"], json!("note.png"));

    let (status, avatar_set) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        20,
        "agent_avatar_set",
        json!({
            "agent_id": agent_id,
            "file": STANDARD.encode(AVATAR_PNG),
            "filename": "avatar.png",
            "content_type": "image/png",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{avatar_set}");
    assert!(!is_error(&avatar_set), "{avatar_set}");
    let avatar_version = structured(&avatar_set)["avatar_version"]
        .as_str()
        .expect("avatar version")
        .to_owned();
    assert!(!avatar_version.is_empty(), "{avatar_set}");

    let avatar_response = scenario
        .client
        .get(format!(
            "{}/admin/v1/orgs/{}/agents/{}/avatar",
            scenario.base, org, agent_id
        ))
        .bearer_auth(GLOBAL_TOKEN)
        .send()
        .await
        .expect("REST avatar");
    assert_eq!(avatar_response.status(), StatusCode::OK);
    assert_eq!(
        avatar_response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("image/png")
    );

    let (status, bad_avatar) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        21,
        "agent_avatar_set",
        json!({
            "agent_id": agent_id,
            "file": STANDARD.encode(b"not an image"),
            "filename": "avatar.png",
            "content_type": "image/png",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bad_avatar}");
    assert!(is_error(&bad_avatar), "{bad_avatar}");

    let oversized = STANDARD.encode(vec![0_u8; 2_097_153]);
    let (status, huge_avatar) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        22,
        "agent_avatar_set",
        json!({
            "agent_id": agent_id,
            "file": oversized,
            "filename": "big.png",
            "content_type": "image/png",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{huge_avatar}");
    assert!(is_error(&huge_avatar), "{huge_avatar}");

    let (status, bad_mime) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        23,
        "agent_avatar_set",
        json!({
            "agent_id": agent_id,
            "file": STANDARD.encode(AVATAR_PNG),
            "filename": "page.html",
            "content_type": "text/html",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bad_mime}");
    assert!(
        is_error(&bad_mime) || bad_mime.get("error").is_some(),
        "{bad_mime}"
    );
    assert!(bad_mime.to_string().contains("not allowed"), "{bad_mime}");

    let (status, current_agent) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        24,
        "agent_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{current_agent}");
    assert_eq!(
        structured(&current_agent)["avatar_version"],
        json!(avatar_version),
        "{current_agent}"
    );

    let (status, avatar_removed) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        25,
        "agent_avatar_remove",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{avatar_removed}");
    assert!(!is_error(&avatar_removed), "{avatar_removed}");
    assert_eq!(structured(&avatar_removed)["avatar_version"], Value::Null);

    let (status, file_deleted) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        26,
        "agent_file_delete",
        json!({"agent_id": agent_id, "file_id": file_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{file_deleted}");
    assert!(!is_error(&file_deleted), "{file_deleted}");
    assert_eq!(structured(&file_deleted)["deleted"], json!(true));

    let (status, files_after) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        27,
        "agent_files_list",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{files_after}");
    assert_eq!(
        structured(&files_after)["items"]
            .as_array()
            .expect("items")
            .len(),
        0,
        "{files_after}"
    );

    let (status, instructions_deleted) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        28,
        "agent_instructions_delete",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{instructions_deleted}");
    assert!(!is_error(&instructions_deleted), "{instructions_deleted}");
    assert_eq!(structured(&instructions_deleted)["removed"], json!(true));

    let (status, gone_instructions) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        29,
        "agent_instructions_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{gone_instructions}");
    assert!(is_error(&gone_instructions), "{gone_instructions}");

    let (status, deleted) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        30,
        "agent_delete",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert!(!is_error(&deleted), "{deleted}");
    assert_eq!(structured(&deleted)["removed"], json!(true));

    let (status, gone) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        31,
        "agent_get",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{gone}");
    assert!(is_error(&gone), "{gone}");
    assert!(result_text(&gone).contains("404"), "{}", result_text(&gone));
}

#[tokio::test]
async fn agent_testing_hidden_until_enabled_then_create_send_reopen_with_fake_llm() {
    let script = Script::Events(vec![
        LlmEvent::Text("The deadline is ".into()),
        LlmEvent::Text("5 business days.".into()),
        LlmEvent::End(FinishReason::Completed),
    ]);
    let scenario = EngineScenario::spawn("testing", vec![script]).await;
    scenario.enable_org("[\"agents\"]");
    let read = scenario.token("testing-read", Level::Read);
    let write = scenario.token("testing-write", Level::Write);

    let (status, created_agent) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        1,
        "agent_create",
        json!({"name": "Test Bot"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created_agent}");
    assert!(!is_error(&created_agent), "{created_agent}");
    let agent_id = structured(&created_agent)["id"]
        .as_str()
        .expect("agent id")
        .to_owned();

    let hidden_tools = list_tool_names_on(&scenario.base, &scenario.client, &write).await;
    assert!(
        !hidden_tools.contains(&"test_chat_send".to_owned()),
        "agent_testing must stay hidden until enabled: {hidden_tools:?}"
    );
    assert!(
        !hidden_tools.contains(&"test_chats_list".to_owned()),
        "{hidden_tools:?}"
    );

    let (status, hidden_call) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        2,
        "test_chat_create",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert!(
        status != StatusCode::OK || is_error(&hidden_call),
        "{hidden_call}"
    );

    scenario.enable_org("[\"agents\",\"agent_testing\"]");
    let visible_tools = list_tool_names_on(&scenario.base, &scenario.client, &write).await;
    for visible in [
        "test_chats_list",
        "test_chat_create",
        "test_chat_get",
        "test_chat_send",
        "test_chat_reopen",
    ] {
        assert!(
            visible_tools.contains(&visible.to_owned()),
            "{visible_tools:?}"
        );
    }

    let (status, denied_send) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &read,
        3,
        "test_chat_send",
        json!({"agent_id": agent_id, "conversation_id": "x", "text": "hi"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied_send}");
    assert_eq!(
        denied_send["error"]["data"]["error"],
        json!("insufficient_scope")
    );

    let (status, empty_list) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        4,
        "test_chats_list",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{empty_list}");
    assert!(!is_error(&empty_list), "{empty_list}");
    assert_eq!(
        structured(&empty_list)["items"]
            .as_array()
            .expect("items")
            .len(),
        0
    );

    let (status, created) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        5,
        "test_chat_create",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert!(!is_error(&created), "{created}");
    assert_eq!(structured(&created)["channel"], json!("test"));
    let conversation_id = structured(&created)["id"]
        .as_str()
        .expect("conversation id")
        .to_owned();

    let (status, sent) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        6,
        "test_chat_send",
        json!({
            "agent_id": agent_id,
            "conversation_id": conversation_id,
            "text": "what is the deadline?",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert!(!is_error(&sent), "{sent}");
    let sent_text = result_text(&sent);
    assert!(sent_text.contains(REPLY), "{sent_text}");
    assert!(sent_text.contains("<untrusted-data"), "{sent_text}");
    assert_eq!(scenario.llm.received().len(), 1);

    let (status, history) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        7,
        "test_chat_get",
        json!({"agent_id": agent_id, "conversation_id": conversation_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{history}");
    assert!(!is_error(&history), "{history}");
    let messages = structured(&history)["messages"]
        .as_array()
        .expect("messages");
    assert_eq!(messages.len(), 2, "{history}");
    assert_eq!(messages[1]["text"], json!(REPLY));
    let version = structured(&history)["conversation"]["version"]
        .as_u64()
        .expect("conversation version");

    let parsed: ConversationId = conversation_id.parse().expect("conversation id");
    let transferred = scenario
        .store
        .conversations()
        .change_status(
            scenario.org,
            parsed,
            version,
            ConversationStatus::Transferred,
            None,
        )
        .expect("transfer test conversation");
    assert_eq!(transferred.status.as_text(), "transferred");

    let (status, reopened) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        8,
        "test_chat_reopen",
        json!({
            "agent_id": agent_id,
            "conversation_id": conversation_id,
            "if_match": transferred.version,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reopened}");
    assert!(!is_error(&reopened), "{reopened}");
    assert_eq!(structured(&reopened)["status"], json!("open"));

    let (status, listed) = call_tool_on(
        &scenario.base,
        &scenario.client,
        &write,
        9,
        "test_chats_list",
        json!({"agent_id": agent_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert!(!is_error(&listed), "{listed}");
    assert_eq!(
        structured(&listed)["items"]
            .as_array()
            .expect("items")
            .len(),
        1,
        "{listed}"
    );
    assert_eq!(scenario.llm.received().len(), 1);
}
