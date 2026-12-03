use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_server::ServerState;
use poph_store::{NewConversation, Store};
use poph_types::config::GlobalTokenConfig;
use poph_types::{AgentId, HarnessConfig, OrgId, ProductId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-hr42f";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("hash argon2")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: std::sync::Arc<Store>,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-produto-exclusao-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = std::sync::Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(std::sync::Arc::clone(&store), config).expect("server state");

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

        let scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            folder,
            store,
            disable: Some(disable),
        };
        scenario.wait_until_up().await;
        scenario
    }

    async fn wait_until_up(&self) {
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

    async fn send_request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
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
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn create_org(&self, nome: &str, slug: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": nome, "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("id da org").to_owned()
    }

    async fn create_token(&self, org_id: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": "org" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn create_product(&self, org_id: &str, nome: &str, cents: i64) -> String {
        let (status, category) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/categories"),
                TOKEN_GLOBAL,
                Some(json!({ "name": format!("Cat {nome}") })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "criar categoria: {category}");
        let category_id = category["id"].as_str().expect("category id");
        let (status, body) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/products"),
                TOKEN_GLOBAL,
                Some(json!({ "name": nome, "price_cents": cents, "category_id": category_id })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "criar produto: {body}");
        body["id"].as_str().expect("id do produto").to_owned()
    }

    async fn create_agent(&self, org_id: &str) -> String {
        let (status, body) = self
            .send_request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/agents"),
                TOKEN_GLOBAL,
                Some(json!({ "name": "Agent", "slug": "agente" })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create agent: {body}");
        body["id"].as_str().expect("agent id").to_owned()
    }

    fn add_to_cart(&self, org_id: &str, agent_id: &str, product_id: &str, quantity: u32) {
        let org: OrgId = org_id.parse().expect("org");
        let agent: AgentId = agent_id.parse().expect("agente");
        let product: ProductId = product_id.parse().expect("product");
        let conversation = self
            .store
            .conversations()
            .create(
                org,
                NewConversation {
                    agent_id: agent,
                    integration_id: None,
                    channel: "cli".to_owned(),
                    external_peer: None,
                    target_department: None,
                },
            )
            .expect("opens the conversation")
            .id;
        self.store
            .carts()
            .add(org, conversation, agent, product, quantity)
            .expect("puts the product in the cart");
    }

    fn cart_rows(&self, org_id: &str, agent_id: &str) -> Vec<(Option<String>, String, i64)> {
        let org: OrgId = org_id.parse().expect("org");
        let agent: AgentId = agent_id.parse().expect("agente");
        let mut rows = Vec::new();
        let conversations = self
            .store
            .conversations()
            .list(
                org,
                None,
                poph_store::Page {
                    after: None,
                    limit: 200,
                },
            )
            .expect("lists conversations");
        for conversation in conversations {
            if conversation.agent_id != agent {
                continue;
            }
            let summary = self
                .store
                .carts()
                .summary(org, conversation.id)
                .expect("resumo do carrinho");
            for item in summary.items {
                rows.push((
                    item.product.map(|p| p.to_string()),
                    item.nome,
                    item.price_unit_cents,
                ));
            }
        }
        rows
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

#[tokio::test]
async fn product_in_cart_without_force_answers_409_and_keeps_it() {
    let c = Scenario::new("without-force").await;
    let org = c.create_org("Org Without Force", "org-without-force").await;
    let product = c.create_product(&org, "Pest control", 18000).await;
    let agent = c.create_agent(&org).await;
    c.add_to_cart(&org, &agent, &product, 2);
    c.add_to_cart(&org, &agent, &product, 1);
    let path = format!("/admin/v1/orgs/{org}/products/{product}");

    let (status, response) = c
        .send_request(Method::DELETE, &path, TOKEN_GLOBAL, None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{response}");
    assert_eq!(code(&response), "conflict");
    assert_eq!(response["details"]["cart_items"], 2, "{response}");
    assert_eq!(response["details"]["carts"], 2, "{response}");
    assert!(
        response["message"].as_str().unwrap().contains("force=true"),
        "{response}"
    );

    let (status, _) = c.send_request(Method::GET, &path, TOKEN_GLOBAL, None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the product may not disappear without force"
    );
    let rows = c.cart_rows(&org, &agent);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter()
            .all(|(product_row, nome, _)| product_row.is_some() && nome == "Pest control")
    );
}

#[tokio::test]
async fn with_force_deletes_and_item_keeps_stored_price() {
    let c = Scenario::new("with-force").await;
    let org = c.create_org("Org With Force", "org-with-force").await;
    let product = c.create_product(&org, "Technical visit", 18000).await;
    let agent = c.create_agent(&org).await;
    c.add_to_cart(&org, &agent, &product, 1);
    let path = format!("/admin/v1/orgs/{org}/products/{product}");

    let (status, response) = c
        .send_request(
            Method::DELETE,
            &format!("{path}?force=true"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(response["deleted"], true);

    let (status, _) = c.send_request(Method::GET, &path, TOKEN_GLOBAL, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let rows = c.cart_rows(&org, &agent);
    assert_eq!(rows.len(), 1, "{rows:?}");
    let (product_row, nome, price) = &rows[0];
    assert!(product_row.is_none(), "{rows:?}");
    assert_eq!(nome, "product removed from the catalogue");
    assert_eq!(*price, 18000);
}

#[tokio::test]
async fn product_without_cart_deletes_without_force() {
    let c = Scenario::new("without-link").await;
    let org = c.create_org("Org Livre", "org-livre").await;
    let product = c.create_product(&org, "Unused", 5000).await;
    let path = format!("/admin/v1/orgs/{org}/products/{product}");

    let (status, response) = c
        .send_request(Method::DELETE, &path, TOKEN_GLOBAL, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    let (status, _) = c.send_request(Method::GET, &path, TOKEN_GLOBAL, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn token_from_other_org_does_not_delete_and_missing_product_answers_404() {
    let c = Scenario::new("isolamento").await;
    let org_a = c.create_org("Org A", "org-a-produto").await;
    let org_b = c.create_org("Org B", "org-b-produto").await;
    let token_a = c.create_token(&org_a).await;
    let product_b = c.create_product(&org_b, "Produto de B", 7000).await;
    let agent_b = c.create_agent(&org_b).await;
    c.add_to_cart(&org_b, &agent_b, &product_b, 1);

    for suffix in ["", "?force=true"] {
        let (status, _) = c
            .send_request(
                Method::DELETE,
                &format!("/admin/v1/orgs/{org_b}/products/{product_b}{suffix}"),
                &token_a,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "sufixo {suffix:?}");
    }
    let (status, _) = c
        .send_request(
            Method::GET,
            &format!("/admin/v1/orgs/{org_b}/products/{product_b}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the product of the other org may not disappear"
    );

    let missing = ProductId::generate();
    let (status, response) = c
        .send_request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org_b}/products/{missing}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
}
