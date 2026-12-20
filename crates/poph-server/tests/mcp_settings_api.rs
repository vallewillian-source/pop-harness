mod common;

use std::collections::BTreeMap;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::mcp::{Scenario, tool_call_body};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use poph_store::{
    Audience, ExternalActions, Level, NewAgent, NewConversation, NewDepartment, NewOrg,
    NewOrgEvent, Page,
};
use poph_types::config::{AuthLevel, AuthMode, ExternalAuthConfig};
use reqwest::Method;
use reqwest::StatusCode;
use ring::signature::KeyPair as _;
use serde_json::{Value, json};

const ISSUER: &str = "https://auth.example.test";
const AUDIENCE: &str = "test-harness";
const TENANT: &str = "tenant-events-page";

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

    fn token(&self, subject: &str, tenant: &str, roles: &[&str]) -> String {
        let issued_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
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
            "iat": issued_at,
            "nbf": issued_at - 30,
            "exp": issued_at + 320,
        });
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, &claims, &self.key).expect("token")
    }
}

fn toolset<'a>(body: &'a Value, id: &str) -> &'a Value {
    body["toolsets"]
        .as_array()
        .expect("toolsets array")
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("toolset {id} missing: {body}"))
}

fn list_tools_body(id: i64) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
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
    })
}

async fn mcp_tools(scenario: &Scenario, token: &str) -> Vec<String> {
    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(token),
            None,
            Some(list_tools_body(1)),
            None,
        )
        .await;
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.expect("tools/list json");
    body["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name").to_owned())
        .collect()
}

#[tokio::test]
async fn settings_defaults_use_the_live_catalogue_and_instance_flags() {
    let scenario = Scenario::spawn("settings-defaults", None, |config, _| {
        config.mcp.enabled = false;
        config.mcp.public_base_url = "https://mcp.example.test/".to_owned();
    })
    .await;
    let org = scenario.org("settings-defaults-org");
    let read = scenario.token(Some(org), "settings-read", Some(Level::Read), Audience::Api);
    let (status, body) = scenario
        .rest(Method::GET, &format!("/admin/v1/orgs/{org}/mcp"), &read)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], json!(false));
    assert_eq!(body["version"], json!(0));
    assert_eq!(body["instance_enabled"], json!(false));
    assert_eq!(body["external_actions"], json!("confirm_when_supported"));
    assert_eq!(body["endpoint_url"], json!("https://mcp.example.test/mcp"));
    assert_eq!(
        body["protocol_versions"],
        json!(["2026-07-28", "2025-11-25"])
    );
    assert_eq!(body["server_version"], json!(poph_server::VERSION));
    assert_eq!(
        body["limits"],
        json!({
            "rate_per_minute": 120,
            "write_rate_per_minute": 30,
            "max_upload_bytes": 10_485_760,
        })
    );
    assert_eq!(body["toolsets"].as_array().expect("toolsets").len(), 15);

    let org_toolset = toolset(&body, "org");
    assert_eq!(org_toolset["enabled"], json!(true));
    assert_eq!(org_toolset["tools"], json!(5));
    assert_eq!(org_toolset["read_tools"], json!(4));
    assert_eq!(org_toolset["write_tools"], json!(1));
    assert_eq!(org_toolset["flags"], json!([]));

    let platform = toolset(&body, "platform");
    assert_eq!(platform["enabled"], json!(true));
    assert_eq!(platform["tools"], json!(4));
    assert_eq!(platform["read_tools"], json!(1));
    assert_eq!(platform["write_tools"], json!(3));
    assert_eq!(platform["flags"], json!(["destructive"]));

    let agent_testing = toolset(&body, "agent_testing");
    assert_eq!(agent_testing["enabled"], json!(false));
    assert_eq!(agent_testing["flags"], json!(["ai_cost"]));

    let analytics = toolset(&body, "analytics");
    assert_eq!(analytics["enabled"], json!(true));
    assert_eq!(analytics["tools"], json!(4));
    assert_eq!(analytics["read_tools"], json!(4));
    assert_eq!(analytics["write_tools"], json!(0));
    assert_eq!(analytics["flags"], json!([]));

    let events = toolset(&body, "events");
    assert_eq!(events["enabled"], json!(true));
    assert_eq!(events["tools"], json!(1));
    assert_eq!(events["read_tools"], json!(1));
    assert_eq!(events["write_tools"], json!(0));
    assert_eq!(events["flags"], json!([]));

    let access = toolset(&body, "access");
    assert_eq!(access["enabled"], json!(true));
    assert_eq!(access["tools"], json!(3));
    assert_eq!(access["read_tools"], json!(2));
    assert_eq!(access["write_tools"], json!(1));
    assert_eq!(access["flags"], json!(["destructive"]));

    let default_scenario = Scenario::spawn("settings-defaults-host", None, |_, _| {}).await;
    let default_org = default_scenario.org("settings-host-org");
    let default_read = default_scenario.token(
        Some(default_org),
        "settings-host-read",
        Some(Level::Read),
        Audience::Api,
    );
    let (status, default_body) = default_scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{default_org}/mcp"),
            &default_read,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{default_body}");
    assert_eq!(default_body["instance_enabled"], json!(true));
    assert_eq!(
        default_body["endpoint_url"],
        json!(format!("{}/mcp", default_scenario.base))
    );
}

#[tokio::test]
async fn settings_update_enforces_levels_validation_and_version() {
    let scenario = Scenario::spawn("settings-update", None, |_, _| {}).await;
    let org = scenario.org("settings-update-org");
    let path = format!("/admin/v1/orgs/{org}/mcp");
    let read = scenario.token(Some(org), "update-read", Some(Level::Read), Audience::Api);
    let write = scenario.token(Some(org), "update-write", Some(Level::Write), Audience::Api);
    let admin = scenario.token(Some(org), "update-admin", Some(Level::Admin), Audience::Api);

    let body = json!({
        "enabled": true,
        "toolsets": ["org", "analytics"],
        "external_actions": "always_confirm",
        "version": 0,
    });
    let (status, denied_read) = scenario
        .rest_json(Method::PUT, &path, &read, Some(body.clone()))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied_read}");
    let (status, denied_write) = scenario
        .rest_json(Method::PUT, &path, &write, Some(body))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied_write}");

    let (status, stale) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org"],
                "external_actions": "off",
                "version": 1,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale}");
    assert_eq!(stale["code"], json!("version_conflict"));
    assert_eq!(stale["details"]["expected_version"], json!(1));
    assert_eq!(stale["details"]["current_version"], json!(0));

    let (status, unknown_toolset) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org", "missing"],
                "external_actions": "off",
                "version": 0,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown_toolset}");
    assert_eq!(unknown_toolset["code"], json!("validation_error"));
    assert_eq!(unknown_toolset["details"]["field"], json!("toolsets"));

    let (status, unknown_policy) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org"],
                "external_actions": "sometimes",
                "version": 0,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown_policy}");
    assert_eq!(unknown_policy["code"], json!("validation_error"));
    assert_eq!(
        unknown_policy["details"]["field"],
        json!("external_actions")
    );

    let (status, saved) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org", "analytics"],
                "external_actions": "always_confirm",
                "version": 0,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["enabled"], json!(true));
    assert_eq!(saved["version"], json!(1));
    assert_eq!(saved["external_actions"], json!("always_confirm"));
    assert_eq!(toolset(&saved, "org")["enabled"], json!(true));
    assert_eq!(toolset(&saved, "analytics")["enabled"], json!(true));
    assert_eq!(toolset(&saved, "platform")["enabled"], json!(false));
    assert_eq!(toolset(&saved, "events")["enabled"], json!(false));
    assert_eq!(saved["toolsets"].as_array().expect("toolsets").len(), 15);

    let (status, fetched) = scenario.rest(Method::GET, &path, &read).await;
    assert_eq!(status, StatusCode::OK, "{fetched}");
    assert_eq!(fetched["version"], json!(1));
    assert_eq!(fetched["enabled"], json!(true));

    let (status, stale_again) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org"],
                "external_actions": "off",
                "version": 0,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{stale_again}");
    assert_eq!(stale_again["details"]["current_version"], json!(1));

    let (status, second) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": [
                    {"id": "org", "enabled": true},
                    {"id": "analytics", "enabled": false}
                ],
                "external_actions": "confirm_when_supported",
                "version": 1,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["version"], json!(2));
    assert_eq!(toolset(&second, "org")["enabled"], json!(true));
    assert_eq!(toolset(&second, "analytics")["enabled"], json!(false));

    let (status, empty) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": [],
                "external_actions": "off",
                "version": 2,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(empty["version"], json!(3));
    for item in empty["toolsets"].as_array().expect("toolsets") {
        assert_eq!(item["enabled"], json!(false), "{item}");
    }
    let (status, fetched_empty) = scenario.rest(Method::GET, &path, &read).await;
    assert_eq!(status, StatusCode::OK, "{fetched_empty}");
    for item in fetched_empty["toolsets"].as_array().expect("toolsets") {
        assert_eq!(item["enabled"], json!(false), "{item}");
    }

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
        rows.iter().any(|row| row.action == "update"
            && row.entity == "mcp_settings"
            && row.entity_id.as_deref() == Some(org.to_string().as_str())),
        "audit update mcp_settings missing: {rows:?}"
    );
}

#[tokio::test]
async fn settings_update_invalidates_the_cache_for_mcp_immediately() {
    let scenario = Scenario::spawn("settings-cache", None, |_, _| {}).await;
    let org = scenario.org("settings-cache-org");
    let path = format!("/admin/v1/orgs/{org}/mcp");
    let admin = scenario.token(Some(org), "cache-admin", Some(Level::Admin), Audience::Api);
    let key = scenario.token(Some(org), "cache-read", Some(Level::Read), Audience::Mcp);

    assert!(mcp_tools(&scenario, &key).await.is_empty());

    let (status, saved) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["org"],
                "external_actions": "confirm_when_supported",
                "version": 0,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        mcp_tools(&scenario, &key).await,
        vec![
            "channel_manifest_get",
            "channel_manifests_list",
            "instance_status",
            "org_get",
        ]
    );

    let (status, saved) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": true,
                "toolsets": ["analytics"],
                "external_actions": "confirm_when_supported",
                "version": 1,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        mcp_tools(&scenario, &key).await,
        vec![
            "analytics_conversations",
            "analytics_sla",
            "operational_summary",
            "usage_tokens",
        ]
    );

    let (status, saved) = scenario
        .rest_json(
            Method::PUT,
            &path,
            &admin,
            Some(json!({
                "enabled": false,
                "toolsets": ["analytics"],
                "external_actions": "confirm_when_supported",
                "version": 2,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert!(mcp_tools(&scenario, &key).await.is_empty());
    let denied = scenario
        .raw_mcp(
            Method::POST,
            Some(&key),
            None,
            Some(tool_call_body(9, "org_get", json!({}))),
            None,
        )
        .await;
    assert_eq!(denied.status(), 200);
    let denied_body: Value = denied.json().await.expect("denied json");
    assert_eq!(
        denied_body["result"]["structuredContent"],
        json!({"error": "org_disabled"})
    );
}

#[tokio::test]
async fn activity_lists_only_mcp_rows_of_own_org_with_key_label_and_pagination() {
    let scenario = Scenario::spawn("activity", None, |_, _| {}).await;
    let org_a = scenario.org("activity-a");
    let org_b = scenario.org("activity-b");
    scenario.enable_org(org_a, true, "[\"org\"]", ExternalActions::default());
    scenario.enable_org(org_b, true, "[\"org\"]", ExternalActions::default());
    let admin_a = scenario.token(
        Some(org_a),
        "activity-admin-a",
        Some(Level::Admin),
        Audience::Api,
    );
    let write_a = scenario.token(
        Some(org_a),
        "activity-writer",
        Some(Level::Write),
        Audience::Mcp,
    );
    let read_b = scenario.token(
        Some(org_b),
        "activity-reader-b",
        Some(Level::Read),
        Audience::Mcp,
    );
    let admin_b = scenario.token(
        Some(org_b),
        "activity-admin-b",
        Some(Level::Admin),
        Audience::Api,
    );
    let write_a_id = write_a.split('_').nth(1).expect("token id").to_owned();

    let get_response = scenario
        .raw_mcp(
            Method::POST,
            Some(&write_a),
            None,
            Some(tool_call_body(1, "org_get", json!({}))),
            None,
        )
        .await;
    assert_eq!(get_response.status(), 200);
    let get_body: Value = get_response.json().await.expect("org_get json");
    assert_eq!(get_body["result"]["isError"], json!(false));
    let version = get_body["result"]["structuredContent"]["version"]
        .as_u64()
        .expect("org version");

    let update_response = scenario
        .raw_mcp(
            Method::POST,
            Some(&write_a),
            None,
            Some(tool_call_body(
                2,
                "org_update",
                json!({"name": "Activity Renamed", "version": version}),
            )),
            None,
        )
        .await;
    assert_eq!(update_response.status(), 200);
    let update_body: Value = update_response.json().await.expect("org_update json");
    assert_eq!(update_body["result"]["isError"], json!(false));

    let (status, _) = scenario
        .rest_json(
            Method::POST,
            &format!("/admin/v1/orgs/{org_a}/departments"),
            &admin_a,
            Some(json!({"name": "Rest Only"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let other_response = scenario
        .raw_mcp(
            Method::POST,
            Some(&read_b),
            None,
            Some(tool_call_body(3, "org_get", json!({}))),
            None,
        )
        .await;
    assert_eq!(other_response.status(), 200);

    let (status, activity) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_a}/mcp/activity"),
            &admin_a,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{activity}");
    let items = activity["items"].as_array().expect("activity items");
    assert_eq!(items.len(), 3, "{activity}");
    assert_eq!(activity["next_cursor"], Value::Null);

    let tool_row = items
        .iter()
        .find(|item| item["action"] == "mcp.tool_call" && item["tool"] == "org_get")
        .unwrap_or_else(|| panic!("org_get activity row missing: {activity}"));
    assert_eq!(tool_row["entity"], json!("mcp_tool"));
    assert_eq!(tool_row["entity_id"], json!("org_get"));
    assert_eq!(tool_row["actor_id"], json!(write_a_id));
    assert_eq!(tool_row["actor_kind"], json!("admin_token"));
    assert_eq!(tool_row["key_label"], json!("activity-writer"));
    assert_eq!(tool_row["outcome"], json!("success"));
    assert_eq!(tool_row["http_status"], json!(200));
    assert!(tool_row["duration_ms"].is_u64());
    assert!(tool_row["created_at"].is_i64());

    let update_tool = items
        .iter()
        .find(|item| item["action"] == "mcp.tool_call" && item["tool"] == "org_update")
        .unwrap_or_else(|| panic!("org_update activity row missing: {activity}"));
    assert_eq!(update_tool["outcome"], json!("success"));
    assert_eq!(update_tool["http_status"], json!(200));

    let handler_row = items
        .iter()
        .find(|item| item["action"] == "update" && item["entity"] == "org")
        .unwrap_or_else(|| panic!("handler audit row via mcp missing: {activity}"));
    assert_eq!(handler_row["entity_id"], json!(org_a.to_string()));
    assert_eq!(handler_row["key_label"], json!("activity-writer"));

    assert!(
        !items
            .iter()
            .any(|item| item["entity_id"] == json!(org_b.to_string())),
        "another org leaked into the activity: {activity}"
    );
    assert!(
        !items
            .iter()
            .any(|item| item["entity"] == json!("department")),
        "a non-mcp row leaked into the activity: {activity}"
    );
    let text = activity.to_string();
    let secret = write_a.rsplit('_').next().expect("secret");
    assert!(!text.contains(&write_a), "token value in activity");
    assert!(!text.contains(secret), "token secret in activity");
    assert!(!text.contains("token_hash"), "hash in activity");

    let (status, _) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_a}/mcp/activity"),
            &admin_b,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let writer_api = scenario.token(
        Some(org_a),
        "activity-write-api",
        Some(Level::Write),
        Audience::Api,
    );
    let (status, _) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_a}/mcp/activity"),
            &writer_api,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let reader_api = scenario.token(
        Some(org_a),
        "activity-read-api",
        Some(Level::Read),
        Audience::Api,
    );
    let (status, _) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_a}/mcp/activity"),
            &reader_api,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..4 {
        let suffix = match cursor.as_deref() {
            Some(cursor) => format!("?limit=1&cursor={cursor}"),
            None => "?limit=1".to_owned(),
        };
        let (status, page) = scenario
            .rest(
                Method::GET,
                &format!("/admin/v1/orgs/{org_a}/mcp/activity{suffix}"),
                &admin_a,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{page}");
        let page_items = page["items"].as_array().expect("page items");
        assert!(page_items.len() <= 1, "{page}");
        for item in page_items {
            seen.push(item["id"].as_str().expect("audit id").to_owned());
        }
        cursor = page["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 3, "pages must cover the three rows: {seen:?}");
    let unique: std::collections::BTreeSet<_> = seen.iter().collect();
    assert_eq!(unique.len(), 3, "pages repeated rows: {seen:?}");
}

#[tokio::test]
async fn events_page_filters_visibility_paginates_and_validates() {
    let signer = Signer::new("key-events-page");
    let jwks = signer.jwks_document();
    let scenario = Scenario::spawn("events-page", None, move |config, folder| {
        let jwks_path = folder.join("jwks.json");
        fs::write(&jwks_path, jwks).expect("jwks file");
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.external = ExternalAuthConfig {
            issuer: ISSUER.to_owned(),
            audience: AUDIENCE.to_owned(),
            jwks_file: Some(jwks_path),
            clock_skew_seconds: 60,
            levels: BTreeMap::from([
                ("viewer".to_owned(), AuthLevel::Read),
                ("operator".to_owned(), AuthLevel::Write),
                ("manager".to_owned(), AuthLevel::Write),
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
                name: "Events Page".to_owned(),
                slug: "events-page-org".to_owned(),
                config_json: "{}".to_owned(),
            },
            Some(TENANT.to_owned()),
        )
        .expect("org")
        .id;
    let agent = scenario
        .store
        .agents()
        .create(
            org,
            NewAgent {
                name: "Agent".to_owned(),
                slug: "agent".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("agent")
        .id;
    let first = scenario
        .store
        .departments()
        .create(
            org,
            NewDepartment {
                name: "First".to_owned(),
                description: String::new(),
            },
        )
        .expect("first")
        .id;
    let second = scenario
        .store
        .departments()
        .create(
            org,
            NewDepartment {
                name: "Second".to_owned(),
                description: String::new(),
            },
        )
        .expect("second")
        .id;
    let conv_first = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5501".to_owned()),
                target_department: Some(first),
            },
        )
        .expect("conv first")
        .id;
    let conv_second = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5502".to_owned()),
                target_department: Some(second),
            },
        )
        .expect("conv second")
        .id;
    let conv_third = scenario
        .store
        .conversations()
        .create(
            org,
            NewConversation {
                agent_id: agent,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5503".to_owned()),
                target_department: Some(second),
            },
        )
        .expect("conv third")
        .id;
    let conn = rusqlite::Connection::open(scenario.store.harness_path()).expect("sqlite");
    conn.execute(
        "INSERT INTO department_memberships (org_id, department_id, actor_id)
         VALUES (?1, ?2, ?3)",
        rusqlite::params![org.to_string(), first.to_string(), "user:ana"],
    )
    .expect("membership");
    let events = scenario.store.org_events();
    events
        .record(
            org,
            NewOrgEvent {
                conversation_id: Some(conv_first),
                kind: "read.updated",
                payload: json!({"conversation_id": conv_first.to_string()}).to_string(),
            },
        )
        .expect("event 1");
    events
        .record(
            org,
            NewOrgEvent {
                conversation_id: None,
                kind: "agent.avatar",
                payload: json!({"version": "v1"}).to_string(),
            },
        )
        .expect("event 2");
    events
        .record(
            org,
            NewOrgEvent {
                conversation_id: Some(conv_second),
                kind: "read.updated",
                payload: json!({"conversation_id": conv_second.to_string()}).to_string(),
            },
        )
        .expect("event 3");
    let event_four = events
        .record(
            org,
            NewOrgEvent {
                conversation_id: Some(conv_third),
                kind: "read.updated",
                payload: json!({"conversation_id": conv_third.to_string()}).to_string(),
            },
        )
        .expect("event 4");
    let head = event_four.seq;
    let base = format!("/admin/v1/orgs/{org}/events/page");
    let operator = signer.token("ana", TENANT, &["operator"]);
    let manager = signer.token("bia", TENANT, &["manager"]);

    let (status, page) = scenario
        .rest(Method::GET, &format!("{base}?limit=2"), &manager)
        .await;
    assert_eq!(status, StatusCode::OK, "{page}");
    let manager_events = page["events"].as_array().expect("events");
    assert_eq!(manager_events.len(), 2, "{page}");
    assert_eq!(
        page["next_cursor"],
        json!(manager_events[1]["seq"].to_string())
    );
    assert_eq!(page["head"], json!(head));
    let seqs: Vec<u64> = manager_events
        .iter()
        .map(|event| event["seq"].as_u64().expect("seq"))
        .collect();
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "{seqs:?}");
    assert_eq!(manager_events[0]["org_id"], json!(org.to_string()));
    assert_eq!(manager_events[1]["kind"], json!("agent.avatar"));
    assert!(manager_events[0]["created_at"].is_i64());
    assert!(manager_events[0]["payload"].is_object());

    let cursor = page["next_cursor"].as_str().expect("cursor");
    let (status, second_page) = scenario
        .rest(
            Method::GET,
            &format!("{base}?limit=2&after={cursor}"),
            &manager,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{second_page}");
    assert_eq!(
        second_page["events"].as_array().expect("events").len(),
        2,
        "{second_page}"
    );
    assert_eq!(second_page["next_cursor"], Value::Null);
    assert_eq!(second_page["head"], json!(head));

    let (status, operator_page) = scenario
        .rest(Method::GET, &format!("{base}?limit=10"), &operator)
        .await;
    assert_eq!(status, StatusCode::OK, "{operator_page}");
    let operator_events = operator_page["events"].as_array().expect("events");
    assert_eq!(operator_events.len(), 2, "{operator_page}");
    assert_eq!(operator_events[0]["seq"], json!(1));
    assert_eq!(operator_events[1]["seq"], json!(2));
    assert_eq!(operator_page["head"], json!(head));
    assert_eq!(operator_page["next_cursor"], Value::Null);

    let (status, operator_first) = scenario
        .rest(Method::GET, &format!("{base}?limit=1"), &operator)
        .await;
    assert_eq!(status, StatusCode::OK, "{operator_first}");
    assert_eq!(
        operator_first["events"].as_array().expect("events").len(),
        1
    );
    assert_eq!(operator_first["next_cursor"], json!("1"));
    let (status, operator_second) = scenario
        .rest(Method::GET, &format!("{base}?limit=1&after=1"), &operator)
        .await;
    assert_eq!(status, StatusCode::OK, "{operator_second}");
    assert_eq!(
        operator_second["events"].as_array().expect("events").len(),
        1
    );
    assert_eq!(operator_second["events"][0]["seq"], json!(2));
    assert_eq!(operator_second["next_cursor"], Value::Null);

    for suffix in ["?limit=201", "?limit=0", "?limit=abc", "?after=abc"] {
        let (status, body) = scenario
            .rest(Method::GET, &format!("{base}{suffix}"), &manager)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{suffix}: {body}");
        assert_eq!(body["code"], json!("validation_error"), "{suffix}: {body}");
    }
    let (status, empty) = scenario
        .rest(Method::GET, &format!("{base}?after=999"), &manager)
        .await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert!(empty["events"].as_array().expect("events").is_empty());
    assert_eq!(empty["next_cursor"], Value::Null);
    assert_eq!(empty["head"], json!(head));

    let other_org = scenario.org("events-other");
    let other_token = scenario.token(Some(other_org), "events-other-token", None, Audience::Api);
    let (status, _) = scenario.rest(Method::GET, &base, &other_token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let response = scenario
        .client
        .get(format!("{}{base}", scenario.base))
        .send()
        .await
        .expect("no token request");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
