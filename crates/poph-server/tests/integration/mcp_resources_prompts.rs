use crate::common;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::mcp::{GLOBAL_TOKEN, Scenario};
use poph_files::{avatar, blob};
use poph_store::{
    Audience, AvatarAges, AvatarImage, AvatarKey, AvatarSource, Direction, ExternalActions, Level,
    NewChannelAttachment, NewConversation, NewMessage, Origin, Role,
};
use poph_types::{AgentId, ConversationId, OrgId};
use reqwest::Method;
use serde_json::{Value, json};

const TOOLSETS: &str = "[\"inbox\",\"agents\",\"knowledge\",\"flows\",\"agent_testing\"]";
const AVATAR_PNG: &[u8] = include_bytes!("../../../poph-files/tests/fixtures/avatar-clean.png");
const SCRIPT: &str = r#"flow(
    id = "schedule_visit",
    name = "Schedule visit",
    description = "Schedules a technical visit at the client address.",
    start = "collect",
    trigger = trigger(
        when = "The client wants to schedule a technical visit.",
        not_when = "They only want to know the price.",
        examples = ["I wanted to schedule a visit"],
    ),
)

step(
    id = "collect",
    name = "Collect data",
    instruction = "Ask for the address and the preferred period.",
    fields = [
        field("address", "Full address", kind = "text", required = True),
    ],
    actions = [
        action("confirm", "Complete data", requires = ["address"], goes_to = end("completed", result = "Done")),
    ],
)
"#;

async fn setup(label: &str) -> (Scenario, OrgId, OrgId, String) {
    let scenario = Scenario::spawn(label, None, |_, _| {}).await;
    let org = scenario.org(label);
    let other = scenario.org(&format!("{label}-other"));
    scenario.enable_org(org, true, TOOLSETS, ExternalActions::default());
    scenario.enable_org(other, true, TOOLSETS, ExternalActions::default());
    let read = scenario.token(Some(org), "rp-read", Some(Level::Read), Audience::Mcp);
    (scenario, org, other, read)
}

async fn rpc(scenario: &Scenario, token: &str, id: i64, method: &str, params: Value) -> Value {
    let mut params = params;
    if let Value::Object(map) = &mut params {
        map.insert(
            "_meta".to_string(),
            json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": { "name": "raw-test-client", "version": "2.0.0" },
                "io.modelcontextprotocol/clientCapabilities": {}
            }),
        );
    }
    let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    let response = scenario
        .raw_mcp(Method::POST, Some(token), None, Some(body), None)
        .await;
    response.json().await.expect("MCP JSON response")
}

fn result(body: &Value) -> &Value {
    body.get("result")
        .unwrap_or_else(|| panic!("result present: {body}"))
}

fn first_text(body: &Value) -> String {
    result(body)["contents"][0]["text"]
        .as_str()
        .expect("text contents")
        .to_string()
}

async fn create_agent(scenario: &Scenario, org: OrgId) -> AgentId {
    let (status, body) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents"),
            GLOBAL_TOKEN,
            Some(json!({ "name": "Resource agent", "slug": "resource-agent" })),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{body}");
    body["id"]
        .as_str()
        .expect("agent id")
        .parse()
        .expect("agent id")
}

fn create_conversation(
    scenario: &Scenario,
    org: OrgId,
    agent: AgentId,
    channel: &str,
    integration: Option<poph_types::IntegrationId>,
    peer: Option<&str>,
) -> ConversationId {
    scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: integration,
                channel: channel.to_owned(),
                external_peer: peer.map(str::to_owned),
                target_department: None,
            },
        )
        .expect("conversation")
        .id
}

fn write_message(
    scenario: &Scenario,
    org: OrgId,
    conversation: ConversationId,
    text: &str,
    attachments: &[(&[u8], &str, &str)],
) -> poph_types::MessageId {
    let folder = scenario.state.config.blobs();
    let mut records = Vec::new();
    for (bytes, mime, name) in attachments {
        let sha = blob::sha256_hex(bytes);
        blob::write(&folder, org, bytes).expect("blob written");
        records.push(NewChannelAttachment {
            name: (*name).to_owned(),
            mime: (*mime).to_owned(),
            size_bytes: bytes.len() as u64,
            sha256: sha.clone(),
            blob_path: format!("{org}/{sha}"),
            extracted_text: None,
            extraction_status: "skipped",
            stored_at: None,
        });
    }
    scenario
        .store
        .messages()
        .write_with_attachments(
            org,
            NewMessage {
                conversation_id: conversation,
                direction: Direction::Inbound,
                role: Role::User,
                text: text.to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: Origin::Agent,
                author_name: None,
            },
            &records,
        )
        .expect("message written")
        .id
}

fn seed_transcript_conversation(
    scenario: &Scenario,
    org: OrgId,
    agent: AgentId,
) -> (ConversationId, Vec<poph_types::MessageId>) {
    let conversation = create_conversation(scenario, org, agent, "whatsapp", None, None);
    let mut ids = Vec::new();
    for index in 1..=55 {
        let text = format!("message-{index}-sentinel");
        ids.push(write_message(scenario, org, conversation, &text, &[]));
    }
    (conversation, ids)
}

#[tokio::test]
async fn lists_expose_templates_static_docs_and_prompts_only() {
    let (scenario, _org, _other, token) = setup("lists").await;
    let resources = rpc(&scenario, &token, 1, "resources/list", json!({})).await;
    let uris: Vec<&str> = result(&resources)["resources"]
        .as_array()
        .expect("resources array")
        .iter()
        .filter_map(|item| item["uri"].as_str())
        .collect();
    assert_eq!(
        uris,
        vec!["poph://docs/flow-language", "poph://docs/mcp-guide"]
    );

    let templates = rpc(&scenario, &token, 2, "resources/templates/list", json!({})).await;
    let names: Vec<&str> = result(&templates)["resourceTemplates"]
        .as_array()
        .expect("templates array")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "conversation_transcript",
            "conversation_attachment",
            "contact_avatar",
            "agent_avatar",
            "agent_instructions",
            "knowledge_item",
            "flow_script",
            "agent_file",
            "test_chat_attachment",
        ]
    );

    let prompts = rpc(&scenario, &token, 3, "prompts/list", json!({})).await;
    let names: Vec<&str> = result(&prompts)["prompts"]
        .as_array()
        .expect("prompts array")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "triage_inbox",
            "summarize_conversation",
            "draft_reply",
            "author_flow",
            "review_agent_instructions",
            "knowledge_gap_report",
            "sla_report",
        ]
    );
    let summarize = &result(&prompts)["prompts"][1];
    let args: Vec<&str> = summarize["arguments"]
        .as_array()
        .expect("arguments")
        .iter()
        .filter_map(|item| item["name"].as_str())
        .collect();
    assert_eq!(args, vec!["org_id", "conversation_id"]);
}

#[tokio::test]
async fn transcript_is_fenced_and_paginates_with_before() {
    let (scenario, org, _other, token) = setup("transcript").await;
    let agent = create_agent(&scenario, org).await;
    let (conversation, ids) = seed_transcript_conversation(&scenario, org, agent);

    let uri = format!("poph://orgs/{org}/conversations/{conversation}");
    let body = rpc(
        &scenario,
        &token,
        1,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.contains("message-55-sentinel"), "{text}");
    assert!(!text.contains("message-1-sentinel"), "{text}");
    assert!(text.contains("<untrusted-data"), "{text}");
    assert!(text.contains("?before="), "{text}");

    let before_id = ids[5].to_string();
    let uri = format!("poph://orgs/{org}/conversations/{conversation}?before={before_id}");
    let body = rpc(
        &scenario,
        &token,
        2,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.contains("message-5-sentinel"), "{text}");
    assert!(text.contains("message-1-sentinel"), "{text}");
    assert!(!text.contains("message-55-sentinel"), "{text}");
}

#[tokio::test]
async fn attachment_inline_cap_and_over_cap_metadata() {
    let (scenario, org, _other, token) = setup("attachment").await;
    let agent = create_agent(&scenario, org).await;
    let conversation = create_conversation(&scenario, org, agent, "whatsapp", None, None);
    let small = write_message(
        &scenario,
        org,
        conversation,
        "with small attachment",
        &[(b"small-attachment-bytes", "text/plain", "small.txt")],
    );
    let small_id = scenario
        .store
        .messages()
        .attachments(org, small)
        .expect("attachments")[0]
        .id
        .to_string();

    let uri = format!("poph://orgs/{org}/conversations/{conversation}/attachments/{small_id}");
    let body = rpc(
        &scenario,
        &token,
        1,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert_eq!(
        contents["blob"].as_str(),
        Some(STANDARD.encode(b"small-attachment-bytes").as_str())
    );
    assert_eq!(contents["mimeType"], "application/octet-stream");

    let big_bytes = vec![b'x'; 1024 * 1024 + 1];
    let big = write_message(
        &scenario,
        org,
        conversation,
        "with big attachment",
        &[(&big_bytes, "application/octet-stream", "big.bin")],
    );
    let big_id = scenario
        .store
        .messages()
        .attachments(org, big)
        .expect("attachments")[0]
        .id
        .to_string();
    let uri = format!("poph://orgs/{org}/conversations/{conversation}/attachments/{big_id}");
    let body = rpc(
        &scenario,
        &token,
        2,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert!(contents.get("blob").is_none(), "{contents}");
    let text = contents["text"].as_str().expect("metadata text");
    assert!(text.contains("exceeds_max_inline_bytes"), "{text}");
    assert!(text.contains("conversation_messages_list"), "{text}");
    assert!(text.contains("\"inlined\": false"), "{text}");
    assert!(
        contents["_meta"]["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("exceeds_max_inline_bytes"),
        "{contents}"
    );
}

#[tokio::test]
async fn avatars_instructions_knowledge_flow_and_files_read() {
    let (scenario, org, _other, token) = setup("reads").await;
    let agent = create_agent(&scenario, org).await;

    let boundary = "mcp11-avatar-boundary";
    let mut multipart = Vec::new();
    multipart.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"avatar.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    multipart.extend_from_slice(AVATAR_PNG);
    multipart.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = scenario
        .client
        .put(format!(
            "{}/admin/v1/orgs/{org}/agents/{agent}/avatar",
            scenario.base
        ))
        .bearer_auth(GLOBAL_TOKEN)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(multipart)
        .send()
        .await
        .expect("avatar upload");
    assert_eq!(response.status(), reqwest::StatusCode::OK);

    let uri = format!("poph://orgs/{org}/agents/{agent}/avatar");
    let body = rpc(
        &scenario,
        &token,
        1,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert_eq!(contents["mimeType"].as_str(), Some("image/png"));
    assert_eq!(
        contents["blob"].as_str(),
        Some(STANDARD.encode(AVATAR_PNG).as_str())
    );

    let (status, _) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents/{agent}/instructions"),
            GLOBAL_TOKEN,
            Some(json!({ "markdown": "# Instructions\n\ninstructions-sentinel-text" })),
        )
        .await;
    assert!(status.is_success());
    let uri = format!("poph://orgs/{org}/agents/{agent}/instructions");
    let body = rpc(
        &scenario,
        &token,
        2,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.contains("instructions-sentinel-text"), "{text}");
    assert!(text.contains("<untrusted-data"), "{text}");

    let (status, group) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/knowledge"),
            GLOBAL_TOKEN,
            Some(json!({ "name": "Manual", "description": "" })),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{group}");
    let group_id = group["id"].as_str().expect("group id").to_owned();
    let (status, item) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/knowledge/{group_id}/items"),
            GLOBAL_TOKEN,
            Some(json!({ "title": "Visits", "content": "knowledge-sentinel-text", "tags": [] })),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{item}");
    let item_id = item["id"].as_str().expect("item id");
    let uri = format!("poph://orgs/{org}/knowledge/{group_id}/items/{item_id}");
    let body = rpc(
        &scenario,
        &token,
        3,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.contains("knowledge-sentinel-text"), "{text}");
    assert!(text.contains("<untrusted-data"), "{text}");

    let (status, flow) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/flows"),
            GLOBAL_TOKEN,
            Some(json!({ "source": SCRIPT, "publish": false })),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{flow}");
    let flow_id = flow["id"].as_str().expect("flow id");
    let uri = format!("poph://orgs/{org}/flows/{flow_id}/script");
    let body = rpc(
        &scenario,
        &token,
        4,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.contains("id = \"schedule_visit\""), "{text}");

    let response = scenario
        .client
        .post(format!(
            "{}/admin/v1/orgs/{org}/agents/{agent}/files?filename=note.png",
            scenario.base
        ))
        .bearer_auth(GLOBAL_TOKEN)
        .header("content-type", "application/octet-stream")
        .body(AVATAR_PNG.to_vec())
        .send()
        .await
        .expect("file upload");
    assert_eq!(response.status(), reqwest::StatusCode::CREATED);
    let uploaded: Value = response.json().await.expect("upload body");
    let file_id = uploaded["id"].as_str().expect("file id");
    let uri = format!("poph://orgs/{org}/agents/{agent}/files/{file_id}");
    let body = rpc(
        &scenario,
        &token,
        5,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert_eq!(
        contents["blob"].as_str(),
        Some(STANDARD.encode(AVATAR_PNG).as_str())
    );
}

#[tokio::test]
async fn contact_avatar_and_test_chat_attachment_read() {
    let (scenario, org, _other, token) = setup("avatars").await;
    let agent = create_agent(&scenario, org).await;

    let admin = scenario
        .store
        .create_integration_with_config(
            org,
            agent,
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "phone": "5511999999999" }),
            None,
        )
        .expect("integration");
    let integration: poph_types::IntegrationId = admin.id.parse().expect("integration id");
    scenario
        .store
        .set_integration_connection_state(org, integration, "connected")
        .expect("connected");
    let peer = "5511888888888@s.whatsapp.net";
    let conversation = create_conversation(
        &scenario,
        org,
        agent,
        "whatsapp",
        Some(integration),
        Some(peer),
    );
    let written = avatar::write(&scenario.state.config.avatars_folder(), org, AVATAR_PNG)
        .expect("avatar blob");
    let sha = written.sha256;
    let image = AvatarImage {
        sha256: &sha,
        mime: "image/png",
        size_bytes: AVATAR_PNG.len() as u64,
        width: 1,
        height: 1,
        source: AvatarSource::Stored,
    };
    scenario
        .store
        .avatars()
        .record_ready(
            org,
            &AvatarKey::contact(integration, peer.to_owned()),
            &image,
            AvatarAges::default(),
            scenario.store.now(),
        )
        .expect("avatar ready");

    let uri = format!("poph://orgs/{org}/conversations/{conversation}/avatar");
    let body = rpc(
        &scenario,
        &token,
        1,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert_eq!(contents["mimeType"].as_str(), Some("image/png"));
    assert_eq!(
        contents["blob"].as_str(),
        Some(STANDARD.encode(AVATAR_PNG).as_str())
    );

    let test_conversation = create_conversation(&scenario, org, agent, "test", None, None);
    let message = write_message(
        &scenario,
        org,
        test_conversation,
        "test attachment message",
        &[(b"test-chat-sentinel-bytes", "text/plain", "note.txt")],
    );
    let attachment_id = scenario
        .store
        .messages()
        .attachments(org, message)
        .expect("attachments")[0]
        .id
        .to_string();
    let uri = format!(
        "poph://orgs/{org}/agents/{agent}/test-chat/{test_conversation}/messages/{message}/attachments/{attachment_id}"
    );
    let body = rpc(
        &scenario,
        &token,
        2,
        "resources/read",
        json!({ "uri": uri }),
    )
    .await;
    let contents = &result(&body)["contents"][0];
    assert_eq!(
        contents["blob"].as_str(),
        Some(STANDARD.encode(b"test-chat-sentinel-bytes").as_str())
    );
    assert_eq!(contents["mimeType"], "application/octet-stream");
}

#[tokio::test]
async fn static_doc_unknown_cross_org_and_prompt_validation() {
    let (scenario, org, other, token) = setup("errors").await;
    let agent = create_agent(&scenario, org).await;
    let other_agent = create_agent_other(&scenario, other).await;
    let other_conversation =
        create_conversation(&scenario, other, other_agent, "whatsapp", None, None);
    write_message(
        &scenario,
        other,
        other_conversation,
        "foreign-org-secret-sentinel",
        &[],
    );
    let (conversation, _ids) = seed_transcript_conversation(&scenario, org, agent);

    let body = rpc(
        &scenario,
        &token,
        1,
        "resources/read",
        json!({ "uri": "poph://docs/flow-language" }),
    )
    .await;
    let text = first_text(&body);
    assert!(text.starts_with("# POP Harness flow language"), "{text}");
    assert!(text.contains("truncated"), "{text}");

    let body = rpc(
        &scenario,
        &token,
        30,
        "resources/read",
        json!({ "uri": "poph://docs/mcp-guide" }),
    )
    .await;
    let guide = first_text(&body);
    assert!(guide.starts_with("# Connecting an MCP client"), "{guide}");
    assert!(guide.contains("Claude Code"), "{guide}");
    assert!(guide.contains("bearer_token_env_var"), "{guide}");

    for (id, uri) in [
        (2, "poph://bogus/thing".to_string()),
        (3, "poph://docs/unknown-guide".to_string()),
        (
            4,
            format!("poph://orgs/{other}/conversations/{other_conversation}"),
        ),
    ] {
        let body = rpc(
            &scenario,
            &token,
            id,
            "resources/read",
            json!({ "uri": uri }),
        )
        .await;
        assert_eq!(body["error"]["code"], -32602, "{body}");
        assert!(
            !serde_json::to_string(&body)
                .expect("body")
                .contains("foreign-org-secret-sentinel"),
            "{body}"
        );
    }

    let body = rpc(
        &scenario,
        &token,
        5,
        "prompts/get",
        json!({ "name": "summarize_conversation", "arguments": {} }),
    )
    .await;
    assert_eq!(body["error"]["code"], -32602, "{body}");

    let body = rpc(
        &scenario,
        &token,
        6,
        "prompts/get",
        json!({ "name": "summarize_conversation", "arguments": { "conversation_id": conversation.to_string(), "bogus": "x" } }),
    )
    .await;
    assert_eq!(body["error"]["code"], -32602, "{body}");

    let body = rpc(
        &scenario,
        &token,
        7,
        "prompts/get",
        json!({ "name": "unknown_prompt", "arguments": {} }),
    )
    .await;
    assert_eq!(body["error"]["code"], -32602, "{body}");

    let before_count = scenario
        .store
        .messages()
        .list(org, conversation, poph_store::Page::with_limit(200))
        .expect("messages")
        .len();
    let body = rpc(
        &scenario,
        &token,
        8,
        "prompts/get",
        json!({ "name": "draft_reply", "arguments": { "conversation_id": conversation.to_string(), "tone": "formal" } }),
    )
    .await;
    let prompt_text = result(&body)["messages"][0]["content"]["text"]
        .as_str()
        .expect("prompt text");
    assert!(prompt_text.contains("never send"), "{prompt_text}");
    assert!(prompt_text.contains("never call a write"), "{prompt_text}");
    assert!(
        prompt_text.contains(&conversation.to_string()),
        "{prompt_text}"
    );

    let body = rpc(
        &scenario,
        &token,
        9,
        "prompts/get",
        json!({ "name": "author_flow", "arguments": { "request": "Schedule visits" } }),
    )
    .await;
    let prompt_text = result(&body)["messages"][0]["content"]["text"]
        .as_str()
        .expect("prompt text");
    assert!(
        prompt_text.contains("poph://docs/flow-language"),
        "{prompt_text}"
    );
    assert!(prompt_text.contains("flow_validate"), "{prompt_text}");
    assert!(prompt_text.contains("flow_simulate"), "{prompt_text}");
    assert!(prompt_text.contains("never publishes"), "{prompt_text}");

    let after_count = scenario
        .store
        .messages()
        .list(org, conversation, poph_store::Page::with_limit(200))
        .expect("messages")
        .len();
    assert_eq!(before_count, after_count);
}

async fn create_agent_other(scenario: &Scenario, org: OrgId) -> AgentId {
    let (status, body) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents"),
            GLOBAL_TOKEN,
            Some(json!({ "name": "Other agent", "slug": "other-agent" })),
        )
        .await;
    assert_eq!(status, reqwest::StatusCode::CREATED, "{body}");
    body["id"]
        .as_str()
        .expect("agent id")
        .parse()
        .expect("agent id")
}
