mod common;

use common::mcp::{GLOBAL_TOKEN, Scenario, tool_call_body};
use poph_store::{Audience, ExternalActions, Level};
use poph_types::OrgId;
use reqwest::Method;
use reqwest::StatusCode;
use serde_json::{Value, json};

const TOOLSETS: &str = "[\"knowledge\",\"catalog\"]";
const GROUP_SENTINEL: &str = "group-sentinel-text";
const ITEM_SENTINEL: &str = "item-sentinel-text";
const PRODUCT_SENTINEL: &str = "product-sentinel-text";
const CATEGORY_SENTINEL: &str = "category-sentinel-text";

async fn setup(label: &str) -> (Scenario, OrgId, String, String) {
    let scenario = Scenario::spawn(label, None, |_, _| {}).await;
    let org = scenario.org(label);
    scenario.enable_org(org, true, TOOLSETS, ExternalActions::default());
    let read = scenario.token(Some(org), "kc-read", Some(Level::Read), Audience::Mcp);
    let write = scenario.token(Some(org), "kc-write", Some(Level::Write), Audience::Mcp);
    (scenario, org, read, write)
}

async fn call_tool(
    scenario: &Scenario,
    token: &str,
    id: i64,
    name: &str,
    args: Value,
) -> (StatusCode, Value) {
    let response = scenario
        .raw_mcp(
            Method::POST,
            Some(token),
            None,
            Some(tool_call_body(id, name, args)),
            None,
        )
        .await;
    let status = response.status();
    let body: Value = response.json().await.expect("MCP JSON response");
    (status, body)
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

async fn list_tools(scenario: &Scenario, token: &str) -> Vec<Value> {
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
    let body: Value = response.json().await.expect("tools/list JSON");
    body["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone()
}

fn tool_entry<'a>(tools: &'a [Value], name: &str) -> &'a Value {
    tools
        .iter()
        .find(|tool| tool["name"] == json!(name))
        .unwrap_or_else(|| panic!("tool {name} missing from tools/list"))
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

async fn must_succeed(scenario: &Scenario, token: &str, id: i64, name: &str, args: Value) -> Value {
    let (status, body) = call_tool(scenario, token, id, name, args).await;
    assert_eq!(status, StatusCode::OK, "{name}: {body}");
    assert!(!is_error(&body), "{name}: {body}");
    body
}

async fn must_tool_error(
    scenario: &Scenario,
    token: &str,
    id: i64,
    name: &str,
    args: Value,
) -> String {
    let (status, body) = call_tool(scenario, token, id, name, args).await;
    assert_eq!(status, StatusCode::OK, "{name}: {body}");
    assert!(is_error(&body), "{name}: {body}");
    result_text(&body)
}

#[tokio::test]
async fn knowledge_crud_parity_levels_and_fencing() {
    let (scenario, org, read, write) = setup("kc-knowledge").await;
    let org_id = org.to_string();

    let (status, denied) = call_tool(
        &scenario,
        &read,
        1,
        "knowledge_group_create",
        json!({"name": "Nope"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied}");
    assert_eq!(
        denied["error"]["data"]["error"],
        json!("insufficient_scope")
    );
    assert_eq!(
        denied["error"]["data"]["required_scope"],
        json!("mcp:write")
    );

    let read_tools = list_tools(&scenario, &read).await;
    assert!(
        tool_entry(&read_tools, "knowledge_groups_list")["annotations"]["readOnlyHint"]
            == json!(true)
    );
    assert!(
        read_tools
            .iter()
            .all(|tool| tool["name"] != json!("knowledge_group_create"))
    );
    let write_tools = list_tools(&scenario, &write).await;
    for destructive in [
        "knowledge_group_delete",
        "knowledge_item_delete",
        "product_delete",
        "category_delete",
    ] {
        assert!(
            tool_entry(&write_tools, destructive)["annotations"]["destructiveHint"] == json!(true),
            "{destructive} must be destructive"
        );
    }
    assert!(
        tool_entry(&write_tools, "knowledge_group_create")["annotations"]["readOnlyHint"]
            == json!(false)
    );

    let invalid = must_tool_error(
        &scenario,
        &write,
        2,
        "knowledge_group_create",
        json!({"description": "nameless group"}),
    )
    .await;
    assert!(invalid.contains("HTTP 400"), "{invalid}");
    assert!(invalid.contains("name is required"), "{invalid}");
    assert!(!invalid.contains("nameless group"), "{invalid}");

    let status_at_create = must_tool_error(
        &scenario,
        &write,
        3,
        "knowledge_group_create",
        json!({"name": "With Status", "status": "inactive"}),
    )
    .await;
    assert!(
        status_at_create.contains("status is not accepted at creation"),
        "{status_at_create}"
    );

    let created = must_succeed(
        &scenario,
        &write,
        4,
        "knowledge_group_create",
        json!({"name": format!("Policies {GROUP_SENTINEL}"), "description": "How things work"}),
    )
    .await;
    let group_id = structured(&created)["id"]
        .as_str()
        .expect("group id")
        .to_owned();
    assert_eq!(
        structured(&created)["name"],
        json!(format!("Policies {GROUP_SENTINEL}"))
    );
    let created_text = result_text(&created);
    assert!(
        created_text.contains(&format!("<untrusted-data field=\\\"name\\\">")),
        "{created_text}"
    );
    assert!(created_text.contains(GROUP_SENTINEL), "{created_text}");

    let (rest_status, rest_group) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_id}/knowledge/{group_id}"),
            GLOBAL_TOKEN,
        )
        .await;
    assert_eq!(rest_status, StatusCode::OK, "{rest_group}");
    assert_eq!(
        rest_group["name"],
        json!(format!("Policies {GROUP_SENTINEL}"))
    );

    let listed = must_succeed(
        &scenario,
        &read,
        5,
        "knowledge_groups_list",
        json!({"response_format": "detailed"}),
    )
    .await;
    let items = structured(&listed)["items"]
        .as_array()
        .expect("group items");
    assert!(
        items.iter().any(|item| item["id"] == json!(group_id)),
        "{listed}"
    );
    assert!(structured(&listed)["items"][0]["created_at"].is_number());
    let listed_text = result_text(&listed);
    assert!(
        listed_text.contains(&format!("<untrusted-data field=\\\"description\\\">")),
        "{listed_text}"
    );

    let concise = must_succeed(
        &scenario,
        &read,
        6,
        "knowledge_group_get",
        json!({"group_id": group_id, "response_format": "concise"}),
    )
    .await;
    assert_eq!(
        structured(&concise)["name"],
        json!(format!("Policies {GROUP_SENTINEL}"))
    );
    assert!(
        structured(&concise).get("created_at").is_none(),
        "{concise}"
    );
    assert!(
        result_text(&concise).contains(&format!("<untrusted-data field=\\\"name\\\">")),
        "{}",
        result_text(&concise)
    );
    let version = structured(&concise)["version"].as_u64().expect("version");

    let stale = must_tool_error(
        &scenario,
        &write,
        7,
        "knowledge_group_update",
        json!({"group_id": group_id, "if_match": version + 5, "name": "Stale"}),
    )
    .await;
    assert!(stale.contains("HTTP 412"), "{stale}");

    let updated = must_succeed(
        &scenario,
        &write,
        8,
        "knowledge_group_update",
        json!({"group_id": group_id, "if_match": version, "name": "Renamed Group"}),
    )
    .await;
    assert_eq!(structured(&updated)["name"], json!("Renamed Group"));
    assert_eq!(structured(&updated)["version"], json!(version + 1));

    let item_created = must_succeed(
        &scenario,
        &write,
        9,
        "knowledge_item_create",
        json!({
            "group_id": group_id,
            "title": format!("Leave rules {ITEM_SENTINEL}"),
            "content": format!("Twenty days per year. {ITEM_SENTINEL}"),
            "tags": ["hr", "leave"]
        }),
    )
    .await;
    let item_id = structured(&item_created)["id"]
        .as_str()
        .expect("item id")
        .to_owned();
    assert_eq!(
        structured(&item_created)["content"],
        json!(format!("Twenty days per year. {ITEM_SENTINEL}"))
    );
    let item_text = result_text(&item_created);
    assert!(
        item_text.contains(&format!("<untrusted-data field=\\\"content\\\">")),
        "{item_text}"
    );
    assert!(
        item_text.contains(&format!("<untrusted-data field=\\\"title\\\">")),
        "{item_text}"
    );

    let missing_title = must_tool_error(
        &scenario,
        &write,
        10,
        "knowledge_item_create",
        json!({"group_id": group_id, "content": "No title body"}),
    )
    .await;
    assert!(
        missing_title.contains("title is required"),
        "{missing_title}"
    );
    assert!(!missing_title.contains("No title body"), "{missing_title}");

    let items = must_succeed(
        &scenario,
        &read,
        11,
        "knowledge_items_list",
        json!({"group_id": group_id}),
    )
    .await;
    assert_eq!(
        structured(&items)["items"][0]["title"],
        json!(format!("Leave rules {ITEM_SENTINEL}"))
    );

    let item_concise = must_succeed(
        &scenario,
        &read,
        12,
        "knowledge_item_get",
        json!({"group_id": group_id, "item_id": item_id, "response_format": "concise"}),
    )
    .await;
    assert!(structured(&item_concise).get("updated_at").is_none());
    let concise_text = result_text(&item_concise);
    assert!(
        concise_text.contains(&format!("<untrusted-data field=\\\"content\\\">")),
        "{concise_text}"
    );
    assert!(concise_text.contains(ITEM_SENTINEL), "{concise_text}");
    let item_version = structured(&item_concise)["version"]
        .as_u64()
        .expect("item version");

    let other_group = must_succeed(
        &scenario,
        &write,
        13,
        "knowledge_group_create",
        json!({"name": "Second Group"}),
    )
    .await;
    let other_group_id = structured(&other_group)["id"]
        .as_str()
        .expect("other group id")
        .to_owned();

    let moved = must_succeed(
        &scenario,
        &write,
        14,
        "knowledge_item_update",
        json!({
            "group_id": group_id,
            "item_id": item_id,
            "if_match": item_version,
            "target_group_id": other_group_id,
            "content": "Moved content"
        }),
    )
    .await;
    assert_eq!(structured(&moved)["group_id"], json!(other_group_id));
    assert_eq!(structured(&moved)["content"], json!("Moved content"));

    let wrong_group = must_tool_error(
        &scenario,
        &read,
        15,
        "knowledge_item_get",
        json!({"group_id": group_id, "item_id": item_id}),
    )
    .await;
    assert!(wrong_group.contains("HTTP 404"), "{wrong_group}");
    assert!(
        wrong_group.contains("item does not belong to the group"),
        "{wrong_group}"
    );

    let deleted_item = must_succeed(
        &scenario,
        &write,
        16,
        "knowledge_item_delete",
        json!({"group_id": other_group_id, "item_id": item_id}),
    )
    .await;
    assert_eq!(structured(&deleted_item)["removed"], json!(true));

    let gone_item = must_tool_error(
        &scenario,
        &read,
        17,
        "knowledge_item_get",
        json!({"group_id": other_group_id, "item_id": item_id}),
    )
    .await;
    assert!(gone_item.contains("HTTP 404"), "{gone_item}");

    let unforced = must_tool_error(
        &scenario,
        &write,
        18,
        "knowledge_group_delete",
        json!({"group_id": other_group_id}),
    )
    .await;
    assert!(unforced.contains("HTTP 409"), "{unforced}");
    assert!(unforced.contains("force=true"), "{unforced}");

    let deleted_group = must_succeed(
        &scenario,
        &write,
        19,
        "knowledge_group_delete",
        json!({"group_id": other_group_id, "force": true}),
    )
    .await;
    assert_eq!(structured(&deleted_group)["removed"], json!(true));

    let gone_group = must_tool_error(
        &scenario,
        &read,
        20,
        "knowledge_group_get",
        json!({"group_id": other_group_id}),
    )
    .await;
    assert!(gone_group.contains("HTTP 404"), "{gone_group}");

    let foreign = must_tool_error(
        &scenario,
        &read,
        21,
        "knowledge_groups_list",
        json!({"org_id": OrgId::generate().to_string()}),
    )
    .await;
    assert!(foreign.contains("HTTP 403"), "{foreign}");
}

#[tokio::test]
async fn catalog_crud_parity_levels_and_fencing() {
    let (scenario, org, read, write) = setup("kc-catalog").await;
    let org_id = org.to_string();

    let (status, denied) = call_tool(
        &scenario,
        &read,
        1,
        "category_create",
        json!({"name": "Nope"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied}");
    assert_eq!(
        denied["error"]["data"]["required_scope"],
        json!("mcp:write")
    );

    let empty_name = must_tool_error(
        &scenario,
        &write,
        2,
        "category_create",
        json!({"name": "   "}),
    )
    .await;
    assert!(empty_name.contains("HTTP 400"), "{empty_name}");

    let category = must_succeed(
        &scenario,
        &write,
        3,
        "category_create",
        json!({"name": format!("Services {CATEGORY_SENTINEL}"), "description": "Offered work"}),
    )
    .await;
    let category_id = structured(&category)["id"]
        .as_str()
        .expect("category id")
        .to_owned();
    let category_text = result_text(&category);
    assert!(
        category_text.contains(&format!("<untrusted-data field=\\\"name\\\">")),
        "{category_text}"
    );
    assert!(structured(&category)["name"] == json!(format!("Services {CATEGORY_SENTINEL}")));

    let duplicate = must_tool_error(
        &scenario,
        &write,
        4,
        "category_create",
        json!({"name": format!("services {CATEGORY_SENTINEL}")}),
    )
    .await;
    assert!(duplicate.contains("HTTP 400"), "{duplicate}");
    assert!(duplicate.contains("field `name` is invalid"), "{duplicate}");

    let (rest_status, rest_category) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_id}/categories/{category_id}"),
            GLOBAL_TOKEN,
        )
        .await;
    assert_eq!(rest_status, StatusCode::OK, "{rest_category}");
    assert_eq!(
        rest_category["name"],
        json!(format!("Services {CATEGORY_SENTINEL}"))
    );

    let categories = must_succeed(&scenario, &read, 5, "categories_list", json!({})).await;
    assert!(
        structured(&categories)["items"]
            .as_array()
            .expect("categories")
            .iter()
            .any(|item| item["id"] == json!(category_id)),
        "{categories}"
    );

    let category_concise = must_succeed(
        &scenario,
        &read,
        6,
        "category_get",
        json!({"category_id": category_id, "response_format": "concise"}),
    )
    .await;
    assert!(structured(&category_concise).get("created_at").is_none());
    assert!(
        result_text(&category_concise)
            .contains(&format!("<untrusted-data field=\\\"description\\\">")),
        "{}",
        result_text(&category_concise)
    );
    let category_version = structured(&category_concise)["version"]
        .as_u64()
        .expect("category version");

    let category_stale = must_tool_error(
        &scenario,
        &write,
        7,
        "category_update",
        json!({"category_id": category_id, "if_match": category_version + 9, "name": "Stale"}),
    )
    .await;
    assert!(category_stale.contains("HTTP 412"), "{category_stale}");

    let category_updated = must_succeed(
        &scenario,
        &write,
        8,
        "category_update",
        json!({"category_id": category_id, "if_match": category_version, "description": "Updated services"}),
    )
    .await;
    assert_eq!(
        structured(&category_updated)["description"],
        json!("Updated services")
    );

    let nameless_product = must_tool_error(
        &scenario,
        &write,
        9,
        "product_create",
        json!({"category_id": category_id, "price_cents": 1500}),
    )
    .await;
    assert!(nameless_product.contains("HTTP 400"), "{nameless_product}");
    assert!(
        nameless_product.contains("field `name` is invalid"),
        "{nameless_product}"
    );
    assert!(!nameless_product.contains("1500"), "{nameless_product}");

    let status_product = must_tool_error(
        &scenario,
        &write,
        10,
        "product_create",
        json!({"name": "Timed", "status": "inactive"}),
    )
    .await;
    assert!(
        status_product.contains("field `status` is invalid"),
        "{status_product}"
    );

    let product = must_succeed(
        &scenario,
        &write,
        11,
        "product_create",
        json!({
            "category_id": category_id,
            "name": format!("Deep clean {PRODUCT_SENTINEL}"),
            "description": "Whole home",
            "price_cents": 19900,
            "unit": "visit",
            "includes": "kitchen and baths",
            "excludes": "windows"
        }),
    )
    .await;
    let product_id = structured(&product)["id"]
        .as_str()
        .expect("product id")
        .to_owned();
    assert_eq!(structured(&product)["price_cents"], json!(19900));
    let product_text = result_text(&product);
    assert!(
        product_text.contains(&format!("<untrusted-data field=\\\"name\\\">")),
        "{product_text}"
    );
    assert!(
        product_text.contains(&format!("<untrusted-data field=\\\"includes\\\">")),
        "{product_text}"
    );
    assert!(structured(&product)["name"] == json!(format!("Deep clean {PRODUCT_SENTINEL}")));

    let (rest_status, rest_product) = scenario
        .rest(
            Method::GET,
            &format!("/admin/v1/orgs/{org_id}/products/{product_id}"),
            GLOBAL_TOKEN,
        )
        .await;
    assert_eq!(rest_status, StatusCode::OK, "{rest_product}");
    assert_eq!(rest_product["price_cents"], json!(19900));

    let products = must_succeed(&scenario, &read, 12, "products_list", json!({})).await;
    assert!(
        structured(&products)["items"]
            .as_array()
            .expect("products")
            .iter()
            .any(|item| item["id"] == json!(product_id)),
        "{products}"
    );

    let product_get = must_succeed(
        &scenario,
        &read,
        13,
        "product_get",
        json!({"product_id": product_id, "response_format": "concise"}),
    )
    .await;
    assert!(structured(&product_get).get("updated_at").is_none());
    assert!(
        result_text(&product_get).contains(&format!("<untrusted-data field=\\\"description\\\">")),
        "{}",
        result_text(&product_get)
    );
    let product_version = structured(&product_get)["version"]
        .as_u64()
        .expect("product version");

    let product_stale = must_tool_error(
        &scenario,
        &write,
        14,
        "product_update",
        json!({"product_id": product_id, "if_match": product_version + 9, "price_cents": 1}),
    )
    .await;
    assert!(product_stale.contains("HTTP 412"), "{product_stale}");

    let product_updated = must_succeed(
        &scenario,
        &write,
        15,
        "product_update",
        json!({"product_id": product_id, "if_match": product_version, "price_cents": 17900}),
    )
    .await;
    assert_eq!(structured(&product_updated)["price_cents"], json!(17900));

    let unforced_category = must_tool_error(
        &scenario,
        &write,
        16,
        "category_delete",
        json!({"category_id": category_id}),
    )
    .await;
    assert!(
        unforced_category.contains("HTTP 409"),
        "{unforced_category}"
    );
    assert!(
        unforced_category.contains("force=true"),
        "{unforced_category}"
    );

    let deleted_product = must_succeed(
        &scenario,
        &write,
        17,
        "product_delete",
        json!({"product_id": product_id}),
    )
    .await;
    assert_eq!(structured(&deleted_product)["deleted"], json!(true));

    let gone_product = must_tool_error(
        &scenario,
        &read,
        18,
        "product_get",
        json!({"product_id": product_id}),
    )
    .await;
    assert!(gone_product.contains("HTTP 404"), "{gone_product}");

    let forced_category = must_succeed(
        &scenario,
        &write,
        19,
        "category_create",
        json!({"name": "Temporary"}),
    )
    .await;
    let temp_category_id = structured(&forced_category)["id"]
        .as_str()
        .expect("temp category id")
        .to_owned();
    let temp_product = must_succeed(
        &scenario,
        &write,
        20,
        "product_create",
        json!({"category_id": temp_category_id, "name": "Temp product"}),
    )
    .await;
    let temp_product_id = structured(&temp_product)["id"]
        .as_str()
        .expect("temp product id")
        .to_owned();

    let deleted_category = must_succeed(
        &scenario,
        &write,
        21,
        "category_delete",
        json!({"category_id": temp_category_id, "force": true}),
    )
    .await;
    assert!(!is_error(&deleted_category), "{deleted_category}");

    let gone_temp_product = must_tool_error(
        &scenario,
        &read,
        22,
        "product_get",
        json!({"product_id": temp_product_id}),
    )
    .await;
    assert!(
        gone_temp_product.contains("HTTP 404"),
        "{gone_temp_product}"
    );

    let gone_category = must_tool_error(
        &scenario,
        &read,
        23,
        "category_get",
        json!({"category_id": temp_category_id}),
    )
    .await;
    assert!(gone_category.contains("HTTP 404"), "{gone_category}");

    let deleted_main_category = must_succeed(
        &scenario,
        &write,
        24,
        "category_delete",
        json!({"category_id": category_id}),
    )
    .await;
    assert!(!is_error(&deleted_main_category), "{deleted_main_category}");
}
