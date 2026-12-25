use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_agent::products::ProductParameters;
use poph_agent::{KnowledgeBase, KnowledgeSearcher, ProductCatalog, ProductSearcher};
use poph_rag::{Embedder, Index, IndexConfig, ModelConfig, OrtEmbedder};
use poph_server::ServerState;
use poph_store::Store;
use poph_types::config::GlobalTokenConfig;
use poph_types::{AgentId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-lhn14";
const EXAMPLE_SLUG: &str = "aurora-bikes";
const EXAMPLE_TENANT: &str = "pop-harness-example-store";
const EXAMPLE_ASSET: &str = include_str!("../../assets/example-org.json");

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn repo_models_folder() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/models"))
}

fn model_installed() -> bool {
    let models = repo_models_folder();
    models.join("model_int8.onnx").is_file() && models.join("tokenizer.json").is_file()
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::with_model(label, false).await
    }

    async fn with_model(label: &str, with_model: bool) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-example-org-{label}-{}-{timestamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        if with_model {
            config.data.models = Some(repo_models_folder());
        }
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client");
        let scenario = Self {
            base: format!("http://{address}"),
            client,
            folder,
            store,
            disable: Some(disable),
        };
        scenario.wait_boot().await;
        scenario
    }

    async fn wait_boot(&self) {
        let start = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(20) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value, String) {
        let mut request = self.client.request(method, self.url(path));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text.clone()))
        };
        (status, json, text)
    }

    async fn create_example(&self, token: &str) -> (StatusCode, Value) {
        let (status, body, _) = self
            .send(Method::POST, "/admin/v1/orgs/example", token, None)
            .await;
        (status, body)
    }

    async fn create_org(&self, name: &str, slug: &str) -> Value {
        let (status, body, _) = self
            .send(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": name, "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body
    }

    async fn create_token(&self, org_id: &str, label: &str) -> String {
        let (status, body, _) = self
            .send(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": label })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn get(&self, path: &str, token: &str) -> Value {
        let (status, body, _) = self.send(Method::GET, path, token, None).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
        body
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn asset_document() -> Value {
    serde_json::from_str(EXAMPLE_ASSET).expect("asset is JSON")
}

fn collect_text(value: &Value, output: &mut Vec<String>) {
    match value {
        Value::String(text) => output.push(text.clone()),
        Value::Array(items) => {
            for item in items {
                collect_text(item, output);
            }
        }
        Value::Object(object) => {
            for item in object.values() {
                collect_text(item, output);
            }
        }
        _ => {}
    }
}

#[test]
fn asset_is_english_with_dollar_prices_and_no_personal_data() {
    let document = asset_document();
    assert_eq!(document["format"], "poph-backup-org");
    assert_eq!(document["format_version"], 2);
    assert_eq!(document["with_conversations"], false);
    assert_eq!(
        document["blobs"].as_array().map(Vec::len),
        Some(0),
        "the example asset carries no blob"
    );
    assert_eq!(document["org"]["name"], "Aurora Bikes Store");
    assert_eq!(document["org"]["slug"], EXAMPLE_SLUG);
    assert_eq!(document["org"]["external_tenant_id"], EXAMPLE_TENANT);
    assert_eq!(document["org"]["status"], "active");

    let tables = document["tables"].as_object().expect("tables");
    let rows = |name: &str| {
        tables
            .get(name)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    };
    assert_eq!(rows("departments").len(), 1);
    assert_eq!(rows("agents").len(), 1);
    assert_eq!(rows("agent_instructions").len(), 1);
    assert_eq!(rows("knowledge_groups").len(), 1);
    assert_eq!(rows("knowledge_items").len(), 6);
    assert_eq!(rows("products").len(), 6);
    assert_eq!(rows("agent_knowledge_groups").len(), 1);
    assert!(rows("file_library").is_empty());

    let questions: Vec<&str> = document["suggested_questions"]
        .as_array()
        .expect("suggested_questions")
        .iter()
        .map(|value| value.as_str().expect("question text"))
        .collect();
    assert_eq!(questions.len(), 3, "{questions:?}");
    assert!(questions[0].contains("warranty"), "{questions:?}");
    assert!(questions[1].contains("Trail Helmet"), "{questions:?}");
    assert!(
        questions[2].to_lowercase().contains("human")
            && questions[2].to_lowercase().contains("transfer"),
        "{questions:?}"
    );

    let department = &rows("departments")[0];
    let agent = &rows("agents")[0];
    assert_eq!(
        agent["id"],
        agent_knowledge_agent(&rows("agent_knowledge_groups")[0])
    );
    assert_eq!(agent["status"], "active");
    assert_eq!(agent["human_handoff_enabled"], 1);
    assert_eq!(agent["default_department_id"], department["id"]);
    assert_eq!(agent["human_handoff_department_id"], department["id"]);
    assert_eq!(agent["provider"], "");
    assert_eq!(agent["model"], "");
    let jev: Value =
        serde_json::from_str(agent["jev_json"].as_str().expect("jev JSON")).expect("jev parses");
    assert!(
        !jev["handoff_situations"]
            .as_array()
            .expect("situations")
            .is_empty(),
        "{jev}"
    );

    let instructions = &rows("agent_instructions")[0];
    let structured: Value = serde_json::from_str(
        instructions["structured_json"]
            .as_str()
            .expect("structured JSON"),
    )
    .expect("structured parses");
    assert_eq!(structured["tone"]["language"], "en-US");
    let tools: Vec<&str> = structured["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    for required in ["consultar_base", "buscar_produto", "transferir"] {
        assert!(
            tools.contains(&required),
            "missing tool {required}: {tools:?}"
        );
    }

    for product in rows("products") {
        let price_text = product["price_text"].as_str().expect("price text");
        assert!(
            price_text.starts_with("US$ "),
            "price text in dollars: {} {price_text}",
            product["name"]
        );
        assert!(!price_text.contains("R$"), "{price_text}");
        let cents = product["price_cents"].as_i64().expect("price cents");
        assert!(cents > 0, "{}: {cents}", product["name"]);
        let numeric: String = price_text
            .chars()
            .filter(|character| character.is_ascii_digit() || *character == '.')
            .collect();
        let parsed = (numeric.parse::<f64>().expect("numeric price") * 100.0).round() as i64;
        assert_eq!(
            parsed, cents,
            "{}: {price_text} vs {cents}",
            product["name"]
        );
        for field in ["name", "slug", "description", "category_id", "unit"] {
            assert!(
                product[field]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty()),
                "{} without {field}: {product}",
                product["name"]
            );
        }
    }

    for item in rows("knowledge_items") {
        let content = item["content"].as_str().expect("content");
        assert!(
            (1..=1000).contains(&content.chars().count()),
            "{} has {} characters",
            item["title"],
            content.chars().count()
        );
        assert!(!item["title"].as_str().unwrap_or("").trim().is_empty());
    }

    let mut texts = Vec::new();
    collect_text(
        &json!({
            "org": {
                "name": document["org"]["name"],
                "slug": document["org"]["slug"],
                "status": document["org"]["status"],
                "external_tenant_id": document["org"]["external_tenant_id"],
            },
            "departments": rows("departments").iter().map(|row| {
                json!({
                    "name": row["name"],
                    "description": row["description"],
                })
            }).collect::<Vec<_>>(),
            "agents": rows("agents").iter().map(|row| {
                json!({
                    "name": row["name"],
                    "slug": row["slug"],
                    "description": row["description"],
                })
            }).collect::<Vec<_>>(),
            "categories": rows("product_categories").iter().map(|row| {
                json!({
                    "name": row["name"],
                    "description": row["description"],
                })
            }).collect::<Vec<_>>(),
            "products": rows("products").iter().map(|row| {
                json!({
                    "name": row["name"],
                    "slug": row["slug"],
                    "description": row["description"],
                    "price_text": row["price_text"],
                    "includes": row["includes"],
                    "conditions": row["conditions"],
                })
            }).collect::<Vec<_>>(),
            "knowledge": rows("knowledge_items").iter().map(|row| {
                json!({"title": row["title"], "content": row["content"]})
            }).collect::<Vec<_>>(),
            "questions": document["suggested_questions"],
            "instructions": {
                "structured": instructions["structured_json"],
                "markdown": instructions["markdown"],
            },
        }),
        &mut texts,
    );

    let mut titles: Vec<&str> = rows("knowledge_items")
        .iter()
        .map(|item| item["title"].as_str().expect("title"))
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        vec![
            "Bicycle assembly and fitting",
            "Frame and component warranty",
            "Payment methods",
            "Returns and exchanges",
            "Shipping and delivery",
            "Workshop hours",
        ]
    );

    for text in &texts {
        assert!(
            text.chars()
                .all(|character| character.is_ascii() || character == '—'),
            "the example text must be English without accented letters: {text:?}"
        );
        assert!(
            !text.contains("R$"),
            "Brazilian price format found: {text:?}"
        );
        assert!(!text.contains('@'), "e-mail-like text found: {text:?}");
        assert!(!text.contains("http://") && !text.contains("https://"));
        for digits in text.split(|character: char| !character.is_ascii_digit()) {
            assert!(
                digits.len() < 7,
                "phone-like digit sequence `{digits}` in the example text: {text:?}"
            );
        }
    }
}

fn agent_knowledge_agent(row: &Value) -> &str {
    row["agent_id"].as_str().unwrap_or("")
}

#[tokio::test]
async fn create_example_is_global_only_and_audited() {
    let c = Scenario::new("auth").await;
    let other = c.create_org("Other Org", "other-org").await;
    let other_id = other["id"].as_str().unwrap().to_owned();
    let org_token = c.create_token(&other_id, "other").await;

    let (status, body, _) = c
        .send(Method::POST, "/admin/v1/orgs/example", "", None)
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(code(&body), "unauthorized");

    let (status, body) = c.create_example(&org_token).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(code(&body), "forbidden");

    let orgs = c.get("/admin/v1/orgs", TOKEN_GLOBAL).await;
    assert_eq!(orgs["items"].as_array().map(Vec::len), Some(1), "{orgs}");
    assert_eq!(orgs["items"][0]["id"], other_id);

    let (status, body) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["created"], true);
    assert_eq!(body["org"]["name"], "Aurora Bikes Store");
    assert_eq!(body["org"]["slug"], EXAMPLE_SLUG);
    assert_eq!(body["org"]["external_tenant_id"], EXAMPLE_TENANT);
    assert_eq!(body["org"]["status"], "active");
    assert_eq!(body["org"]["agents_active_count"], 1);
    assert_eq!(
        body["suggested_questions"].as_array().map(Vec::len),
        Some(3),
        "{body}"
    );
    let org_id = body["org"]["id"].as_str().expect("org id").to_owned();
    assert_ne!(org_id, other_id);

    assert!(
        body["notice"]
            .as_str()
            .is_some_and(|notice| notice.contains("embedding model")),
        "without the model the notice says the index is pending: {body}"
    );
    assert_eq!(body["index"]["knowledge_base"]["passages"], 0, "{body}");
    assert_eq!(body["index"]["products"]["passages"], 0, "{body}");

    let parsed: OrgId = org_id.parse().expect("org id");
    let audit = c
        .store
        .audit()
        .list(parsed, poph_store::Page::default())
        .expect("audit list");
    let record = audit
        .iter()
        .find(|entry| entry.action == "create_example")
        .unwrap_or_else(|| panic!("example creation is audited: {audit:?}"));
    assert_eq!(record.entity, "org");
    assert_eq!(record.entity_id.as_deref(), Some(org_id.as_str()));
    assert_eq!(record.actor_kind, "admin_token");
    assert_eq!(record.actor_id.as_deref(), Some("global:teste"));
    assert!(!format!("{record:?}").contains(TOKEN_GLOBAL));

    let (_, _, raw) = c
        .send(Method::POST, "/admin/v1/orgs/example", TOKEN_GLOBAL, None)
        .await;
    assert!(!raw.contains(TOKEN_GLOBAL), "token leaked in the response");
}

#[tokio::test]
async fn create_example_builds_the_store_and_repeat_does_not_duplicate() {
    let c = Scenario::new("content").await;
    let (status, created) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let org_id = created["org"]["id"].as_str().expect("org id").to_owned();
    let token = c.create_token(&org_id, "example-read").await;

    let department = c
        .get(&format!("/admin/v1/orgs/{org_id}/departments"), &token)
        .await;
    let departments = department["items"].as_array().expect("departments");
    assert_eq!(departments.len(), 1, "{department}");
    assert_eq!(departments[0]["name"], "Human Support");
    let department_id = departments[0]["id"].as_str().expect("department id");

    let agent_list = c
        .get(&format!("/admin/v1/orgs/{org_id}/agents"), &token)
        .await;
    let agents = agent_list["items"].as_array().expect("agents");
    assert_eq!(agents.len(), 1, "{agent_list}");
    let agent = &agents[0];
    let agent_id = agent["id"].as_str().expect("agent id");
    assert_eq!(agent["name"], "Ava");
    assert_eq!(agent["slug"], "ava");
    assert_eq!(agent["status"], "active");
    assert_eq!(agent["human_handoff_enabled"], true);
    assert_eq!(agent["human_handoff_department_id"], department_id);
    assert_eq!(agent["default_department_id"], department_id);
    assert_eq!(agent["provider"], "");
    assert_eq!(agent["model"], "");
    assert_eq!(agent["rag_top_k"], 3);

    let instructions = c
        .get(
            &format!("/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current"),
            &token,
        )
        .await;
    assert_eq!(instructions["derived_from_json"], true, "{instructions}");
    assert_eq!(
        instructions["structured"]["tone"]["language"], "en-US",
        "{instructions}"
    );
    let markdown = instructions["markdown"].as_str().expect("markdown");
    assert!(markdown.contains("Aurora Bikes Store"), "{markdown}");
    assert!(markdown.contains("Security contract"), "{markdown}");
    let tool_names: Vec<&str> = instructions["structured"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().expect("tool name"))
        .collect();
    for required in ["consultar_base", "buscar_produto", "transferir"] {
        assert!(tool_names.contains(&required), "{tool_names:?}");
    }

    let category_list = c
        .get(&format!("/admin/v1/orgs/{org_id}/categories"), &token)
        .await;
    assert_eq!(
        category_list["items"].as_array().map(Vec::len),
        Some(2),
        "{category_list}"
    );

    let product_list = c
        .get(&format!("/admin/v1/orgs/{org_id}/products"), &token)
        .await;
    let products = product_list["items"].as_array().expect("products");
    assert_eq!(products.len(), 6, "{product_list}");
    let mut names: Vec<&str> = products
        .iter()
        .map(|product| product["name"].as_str().expect("product name"))
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            "Carbon Bottle Cage",
            "Commuter Light Set",
            "Commuter Pannier",
            "Riverside Handlebar Bag",
            "Trail Helmet",
            "Trailhead Repair Kit",
        ]
    );
    for product in products {
        let price_text = product["price_text"].as_str().expect("price text");
        assert!(price_text.starts_with("US$ "), "{product}");
        assert!(!price_text.contains("R$"), "{product}");
    }
    let helmet = products
        .iter()
        .find(|product| product["name"] == "Trail Helmet")
        .expect("Trail Helmet");
    assert_eq!(helmet["price_text"], "US$ 89.00");
    assert_eq!(helmet["price_cents"], 8900);
    assert_eq!(helmet["status"], "active");

    let group_list = c
        .get(&format!("/admin/v1/orgs/{org_id}/knowledge"), &token)
        .await;
    let groups = group_list["items"].as_array().expect("groups");
    assert_eq!(groups.len(), 1, "{group_list}");
    assert_eq!(groups[0]["name"], "Store policies");
    let group_id = groups[0]["id"].as_str().expect("group id");
    let group = c
        .get(
            &format!("/admin/v1/orgs/{org_id}/knowledge/{group_id}"),
            &token,
        )
        .await;
    let linked: Vec<&str> = group["agents"]
        .as_array()
        .expect("linked agents")
        .iter()
        .map(|value| value.as_str().expect("agent id"))
        .collect();
    assert!(linked.contains(&agent_id), "{group}");
    let item_list = c
        .get(
            &format!("/admin/v1/orgs/{org_id}/knowledge/{group_id}/items"),
            &token,
        )
        .await;
    let items = item_list["items"].as_array().expect("items");
    assert_eq!(items.len(), 6, "{item_list}");
    for item in items {
        assert!(!item["title"].as_str().unwrap_or("").trim().is_empty());
        assert!(
            (1..=1000).contains(&item["content"].as_str().unwrap_or("").chars().count()),
            "{item}"
        );
    }

    let shown = c.get(&format!("/admin/v1/orgs/{org_id}"), &token).await;
    assert_eq!(shown["id"], org_id);
    assert_eq!(shown["agents_active_count"], 1);
    let version = shown["version"].as_u64().expect("org version");
    let (status, renamed, _) = c
        .send(
            Method::PATCH,
            &format!("/admin/v1/orgs/{org_id}"),
            TOKEN_GLOBAL,
            Some(json!({ "name": "Aurora Bikes Store Custom" })),
        )
        .await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED, "{renamed}");
    let response = c
        .client
        .patch(c.url(&format!("/admin/v1/orgs/{org_id}")))
        .bearer_auth(TOKEN_GLOBAL)
        .header("if-match", version.to_string())
        .json(&json!({ "name": "Aurora Bikes Store Custom" }))
        .send()
        .await
        .expect("rename org");
    assert_eq!(response.status(), StatusCode::OK);

    let (status, repeated) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["created"], false);
    assert_eq!(repeated["org"]["id"], org_id);
    assert_eq!(repeated["org"]["name"], "Aurora Bikes Store Custom");
    assert_eq!(
        repeated["suggested_questions"], created["suggested_questions"],
        "the suggested questions come back on the repeated call"
    );

    let orgs = c.get("/admin/v1/orgs", TOKEN_GLOBAL).await;
    assert_eq!(orgs["items"].as_array().map(Vec::len), Some(1), "{orgs}");

    let agents_after = c
        .get(&format!("/admin/v1/orgs/{org_id}/agents"), &token)
        .await;
    assert_eq!(agents_after["items"].as_array().map(Vec::len), Some(1));
    let products_after = c
        .get(&format!("/admin/v1/orgs/{org_id}/products"), &token)
        .await;
    assert_eq!(products_after["items"].as_array().map(Vec::len), Some(6));
    let items_after = c
        .get(
            &format!("/admin/v1/orgs/{org_id}/knowledge/{group_id}/items"),
            &token,
        )
        .await;
    assert_eq!(items_after["items"].as_array().map(Vec::len), Some(6));
    let departments_after = c
        .get(&format!("/admin/v1/orgs/{org_id}/departments"), &token)
        .await;
    assert_eq!(departments_after["items"].as_array().map(Vec::len), Some(1));
    let categories_after = c
        .get(&format!("/admin/v1/orgs/{org_id}/categories"), &token)
        .await;
    assert_eq!(categories_after["items"].as_array().map(Vec::len), Some(2));
    let groups_after = c
        .get(&format!("/admin/v1/orgs/{org_id}/knowledge"), &token)
        .await;
    assert_eq!(groups_after["items"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn delete_example_and_create_again_builds_a_fresh_org() {
    let c = Scenario::new("delete").await;
    let (status, first) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let first_id = first["org"]["id"].as_str().expect("org id").to_owned();
    let first_token = c.create_token(&first_id, "first").await;
    let first_agent = c
        .get(&format!("/admin/v1/orgs/{first_id}/agents"), &first_token)
        .await["items"][0]["id"]
        .as_str()
        .expect("agent id")
        .to_owned();

    let (status, refused, _) = c
        .send(
            Method::DELETE,
            &format!("/admin/v1/orgs/{first_id}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert!(
        refused["message"]
            .as_str()
            .unwrap_or("")
            .contains("--force"),
        "{refused}"
    );
    assert_eq!(
        c.get(&format!("/admin/v1/orgs/{first_id}"), TOKEN_GLOBAL)
            .await["id"],
        first_id
    );

    let (status, _, _) = c
        .send(
            Method::DELETE,
            &format!("/admin/v1/orgs/{first_id}?force=true"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, gone, _) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{first_id}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
    let (status, _, _) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{first_id}/agents"),
            &first_token,
            None,
        )
        .await;
    assert!(
        matches!(
            status,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ),
        "old token or old org still answers: {status}"
    );

    let (status, second) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    assert_eq!(second["created"], true);
    let second_id = second["org"]["id"].as_str().expect("org id").to_owned();
    assert_ne!(
        second_id, first_id,
        "a new org is created after the deletion"
    );
    assert_eq!(second["org"]["slug"], EXAMPLE_SLUG);
    assert_eq!(second["org"]["external_tenant_id"], EXAMPLE_TENANT);

    let second_token = c.create_token(&second_id, "second").await;
    let second_agent = c
        .get(&format!("/admin/v1/orgs/{second_id}/agents"), &second_token)
        .await["items"][0]["id"]
        .as_str()
        .expect("agent id")
        .to_owned();
    let first_org: OrgId = first_id.parse().expect("first org id");
    let second_org: OrgId = second_id.parse().expect("second org id");
    let first_agent_id: AgentId = first_agent.parse().expect("first agent id");
    let second_agent_id: AgentId = second_agent.parse().expect("second agent id");
    assert_eq!(
        c.store
            .agents()
            .get(second_org, second_agent_id)
            .expect("new agent")
            .org_id,
        second_org
    );
    assert!(
        c.store.agents().get(first_org, first_agent_id).is_err(),
        "the previous org assistant row is gone"
    );
    assert!(
        c.store
            .products()
            .list(first_org, poph_store::Page::default())
            .expect("products of the old org")
            .is_empty(),
        "the previous org products are gone"
    );
    let products = c
        .get(
            &format!("/admin/v1/orgs/{second_id}/products"),
            &second_token,
        )
        .await;
    assert_eq!(products["items"].as_array().map(Vec::len), Some(6));
    let groups = c
        .get(
            &format!("/admin/v1/orgs/{second_id}/knowledge"),
            &second_token,
        )
        .await;
    let group_id = groups["items"][0]["id"].as_str().expect("group id");
    let items = c
        .get(
            &format!("/admin/v1/orgs/{second_id}/knowledge/{group_id}/items"),
            &second_token,
        )
        .await;
    assert_eq!(items["items"].as_array().map(Vec::len), Some(6));
    let departments = c
        .get(
            &format!("/admin/v1/orgs/{second_id}/departments"),
            &second_token,
        )
        .await;
    assert_eq!(departments["items"].as_array().map(Vec::len), Some(1));

    let orgs = c.get("/admin/v1/orgs", TOKEN_GLOBAL).await;
    assert_eq!(orgs["items"].as_array().map(Vec::len), Some(1), "{orgs}");
    assert_eq!(orgs["items"][0]["id"], second_id);
}

#[tokio::test]
async fn with_model_installed_the_index_is_ready_and_search_finds_article_and_product() {
    if !model_installed() {
        return;
    }
    let c = Scenario::with_model("index", true).await;
    let (status, created) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(created["notice"].is_null(), "{created}");
    assert_eq!(created["index"]["knowledge_base"]["agents"], 1, "{created}");
    assert!(
        created["index"]["knowledge_base"]["passages"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "the knowledge base index must be ready on return: {created}"
    );
    assert!(
        created["index"]["products"]["passages"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "the product index must be ready on return: {created}"
    );

    let org_id: OrgId = created["org"]["id"].as_str().unwrap().parse().unwrap();
    let token = c
        .create_token(created["org"]["id"].as_str().unwrap(), "index")
        .await;
    let agents = c
        .get(&format!("/admin/v1/orgs/{org_id}/agents"), &token)
        .await;
    let agent_id: AgentId = agents["items"][0]["id"].as_str().unwrap().parse().unwrap();

    let model = OrtEmbedder::open_model(
        &ModelConfig {
            directory: repo_models_folder(),
            ..ModelConfig::default()
        },
        None,
    )
    .expect("embedding model opens");
    let embedder: Arc<dyn Embedder> = Arc::new(model);
    let (index, _) =
        Index::open(c.store.rag_path(), embedder, IndexConfig::default()).expect("index opens");
    let index = Arc::new(index);

    let base = KnowledgeBase::new(Arc::clone(&c.store), Arc::clone(&index));
    let passages = base
        .search(
            org_id,
            agent_id,
            "How long is the frame warranty on a bicycle from Aurora Bikes Store?".to_owned(),
            poph_agent::SearchParameters {
                top_k: 3,
                cutoff: 0.0,
            },
        )
        .await
        .expect("knowledge search");
    let warranty = passages
        .iter()
        .find(|passage| passage.title == "Frame and component warranty")
        .unwrap_or_else(|| panic!("the warranty article must be found: {passages:?}"));
    assert!(
        warranty.text.contains("36-month"),
        "the retrieved article carries the answer: {warranty:?}"
    );

    let catalog = ProductCatalog::new(Arc::clone(&c.store), Arc::clone(&index));
    let found = catalog
        .search(
            org_id,
            agent_id,
            "Trail Helmet".to_owned(),
            None,
            ProductParameters {
                top_k: 3,
                cutoff: 0.0,
            },
        )
        .await
        .expect("product search");
    let helmet = found
        .iter()
        .find(|product| product.name == "Trail Helmet")
        .unwrap_or_else(|| panic!("the Trail Helmet must be found: {found:?}"));
    assert_eq!(helmet.price_text, "US$ 89.00");

    let (status, repeated) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert!(repeated["notice"].is_null(), "{repeated}");
    assert!(
        repeated["index"]["knowledge_base"]["passages"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "{repeated}"
    );

    let (status, _, _) = c
        .send(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org_id}?force=true"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, fresh) = c.create_example(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::CREATED, "{fresh}");
    assert!(fresh["notice"].is_null(), "{fresh}");
    assert_ne!(
        fresh["org"]["id"].as_str().expect("fresh org id"),
        org_id.to_string()
    );
    assert!(
        fresh["index"]["knowledge_base"]["passages"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "{fresh}"
    );
    let fresh_id: OrgId = fresh["org"]["id"].as_str().unwrap().parse().unwrap();
    let fresh_token = c
        .create_token(fresh["org"]["id"].as_str().unwrap(), "fresh")
        .await;
    let fresh_agents = c
        .get(&format!("/admin/v1/orgs/{fresh_id}/agents"), &fresh_token)
        .await;
    let fresh_agent: AgentId = fresh_agents["items"][0]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    let base = KnowledgeBase::new(Arc::clone(&c.store), index);
    let passages = base
        .search(
            fresh_id,
            fresh_agent,
            "How long is the frame warranty on a bicycle from Aurora Bikes Store?".to_owned(),
            poph_agent::SearchParameters {
                top_k: 3,
                cutoff: 0.0,
            },
        )
        .await
        .expect("knowledge search in the recreated org");
    assert!(
        passages
            .iter()
            .any(|passage| passage.title == "Frame and component warranty"),
        "{passages:?}"
    );
}
