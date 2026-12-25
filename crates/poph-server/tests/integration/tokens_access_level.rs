use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use poph_server::ServerState;
use poph_store::{Audience, Level, Store};
use poph_types::config::GlobalTokenConfig;
use poph_types::{HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_mcp02-global";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn cheap_hash(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(8, 1, 1, None).expect("cheap argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(value.as_bytes(), &salt)
        .expect("cheap argon2 hash")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    directory: PathBuf,
    store: Arc<Store>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-mcp-tokens-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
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
            directory,
            store,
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

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value, String) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let parsed = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text.clone()))
        };
        (status, parsed, text)
    }

    async fn request_raw(
        &self,
        method: Method,
        path: &str,
        token: &str,
        content_type: &str,
        body: &str,
    ) -> (StatusCode, Value, String) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if !content_type.is_empty() {
            request = request.header(reqwest::header::CONTENT_TYPE, content_type);
        }
        let response = request
            .body(body.to_owned())
            .send()
            .await
            .expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let parsed = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text.clone()))
        };
        (status, parsed, text)
    }

    async fn create_org(&self, slug: &str) -> String {
        let (status, body, _) = self
            .request(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({"name": format!("Org {slug}"), "slug": slug})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    async fn create_token(&self, org: &str, body: Value) -> (StatusCode, Value) {
        let (status, response, _) = self
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                Some(body),
            )
            .await;
        (status, response)
    }

    async fn token_value(&self, org: &str, body: Value) -> (String, Value) {
        let (status, response) = self.create_token(org, body).await;
        assert_eq!(status, StatusCode::CREATED, "create token: {response}");
        let value = response["value"].as_str().expect("token value").to_owned();
        (value, response)
    }

    fn store_token(
        &self,
        org: &str,
        label: &str,
        level: Option<Level>,
        audience: Audience,
        secret: &str,
    ) -> (String, String) {
        let org_id = org.parse::<OrgId>().expect("org id");
        let record = self
            .store
            .tokens()
            .create_with_access(Some(org_id), label, &cheap_hash(secret), level, audience)
            .expect("store token");
        (
            record.id.to_string(),
            format!("poph_{}_{secret}", record.id),
        )
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn secret_of(value: &str) -> String {
    value
        .rsplit_once('_')
        .map(|(_, secret)| secret.to_owned())
        .expect("secret in token value")
}

#[tokio::test]
async fn token_api_exposes_level_and_audience_and_filters_by_audience() {
    let scenario = Scenario::new("api").await;
    let org = scenario.create_org("api-org").await;

    let (mcp_value, created_mcp) = scenario
        .token_value(
            &org,
            json!({"label": "mcp read", "access_level": "read", "audience": "mcp"}),
        )
        .await;
    assert!(mcp_value.starts_with("poph_"));
    assert_eq!(created_mcp["token"]["access_level"], "read");
    assert_eq!(created_mcp["token"]["audience"], "mcp");
    assert_eq!(created_mcp["token"]["label"], "mcp read");
    let mcp_secret = secret_of(&mcp_value);

    let (_, created_default) = scenario
        .token_value(&org, json!({"label": "default"}))
        .await;
    assert!(created_default["token"]["access_level"].is_null());
    assert_eq!(created_default["token"]["audience"], "api");

    let (status, all, all_text) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{all}");
    let items = all["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    for item in items {
        assert!(item.get("value").is_none(), "list leaked value: {item}");
        assert!(item.get("access_level").is_some());
        assert!(item.get("audience").is_some());
    }
    assert!(
        !all_text.contains(&mcp_secret),
        "list leaked secret: {all_text}"
    );
    assert!(
        !all_text.contains(&mcp_value),
        "list leaked value: {all_text}"
    );

    let (status, filtered, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens?audience=mcp"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{filtered}");
    let mcp_items = filtered["items"].as_array().expect("mcp items");
    assert_eq!(mcp_items.len(), 1);
    assert_eq!(mcp_items[0]["audience"], "mcp");
    assert_eq!(mcp_items[0]["access_level"], "read");

    let (status, filtered, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens?audience=api"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{filtered}");
    let api_items = filtered["items"].as_array().expect("api items");
    assert_eq!(api_items.len(), 1);
    assert_eq!(api_items[0]["audience"], "api");
    assert!(api_items[0]["access_level"].is_null());

    let (status, invalid, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens?audience=rest"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid}");
    assert_eq!(code(&invalid), "validation_error");
    assert_eq!(invalid["details"]["field"], "audience");

    let token_id = created_mcp["token"]["id"].as_str().expect("token id");
    let (status, shown, shown_text) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens/{token_id}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["access_level"], "read");
    assert_eq!(shown["audience"], "mcp");
    assert!(shown.get("value").is_none());
    assert!(!shown_text.contains(&mcp_secret));
}

#[tokio::test]
async fn token_creation_validates_access_level_and_audience() {
    let scenario = Scenario::new("validation").await;
    let org = scenario.create_org("validation-org").await;

    for (field, body) in [
        (
            "access_level",
            json!({"label": "bad level", "access_level": "owner"}),
        ),
        (
            "access_level",
            json!({"label": "empty level", "access_level": ""}),
        ),
        (
            "audience",
            json!({"label": "bad audience", "audience": "rest"}),
        ),
        (
            "audience",
            json!({"label": "empty audience", "audience": ""}),
        ),
        ("label", json!({"label": " "})),
    ] {
        let (status, response) = scenario.create_token(&org, body).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{field}: expected 400, got {response}"
        );
        assert_eq!(code(&response), "validation_error", "{field}: {response}");
        assert_eq!(response["details"]["field"], field, "{field}: {response}");
    }

    for (field, payload) in [
        ("access_level", r#"{"label":"typed","access_level":1}"#),
        ("audience", r#"{"label":"typed","audience":false}"#),
        ("label", r#"{"access_level":"read"}"#),
    ] {
        let (status, response, text) = scenario
            .request_raw(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                TOKEN_GLOBAL,
                "application/json",
                payload,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {text}");
        assert_eq!(code(&response), "invalid_request", "{field}: {response}");
        assert!(
            response["message"]
                .as_str()
                .is_some_and(|message| message.contains(field)),
            "{field}: message should name the field: {response}"
        );
    }

    let (status, response, text) = scenario
        .request_raw(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/tokens"),
            TOKEN_GLOBAL,
            "application/json",
            r#"{"label":"broken""#,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "malformed body: {text}");
    assert_eq!(code(&response), "invalid_request", "{response}");
    assert!(
        response["message"]
            .as_str()
            .is_some_and(|message| message.contains("invalid token JSON body")),
        "malformed body: {response}"
    );

    let (status, list, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list["items"].as_array().expect("items").len(), 0);
}

#[tokio::test]
async fn org_admin_creates_and_revokes_own_org_mcp_keys() {
    let scenario = Scenario::new("org-admin").await;
    let org = scenario.create_org("org-admin").await;
    let other = scenario.create_org("org-admin-other").await;

    let (default_admin, _) = scenario
        .token_value(&org, json!({"label": "org admin"}))
        .await;
    let (explicit_admin, _) = scenario
        .token_value(
            &org,
            json!({"label": "explicit org admin", "access_level": "admin"}),
        )
        .await;

    let mut created_ids = Vec::new();
    for level in ["read", "write", "admin"] {
        let (status, body, _) = scenario
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                &default_admin,
                Some(json!({
                    "label": format!("mcp {level}"),
                    "access_level": level,
                    "audience": "mcp"
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{level}: {body}");
        assert_eq!(body["token"]["access_level"], level);
        assert_eq!(body["token"]["audience"], "mcp");
        created_ids.push(body["token"]["id"].as_str().expect("token id").to_owned());
    }

    let (status, created, _) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/tokens"),
            &explicit_admin,
            Some(json!({
                "label": "explicit mcp",
                "access_level": "read",
                "audience": "mcp"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let explicit_id = created["token"]["id"].as_str().expect("token id");

    let (status, body, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/tokens/{explicit_id}"),
            &explicit_admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "explicit revoke: {body}");

    let revoked_id = &created_ids[0];
    let (status, body, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/tokens/{revoked_id}"),
            &default_admin,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "default admin revoke: {body}"
    );
    let (status, shown, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens/{revoked_id}"),
            &default_admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["status"], "revoked");

    for body in [
        json!({"label": "api by admin"}),
        json!({"label": "api explicit", "access_level": "read", "audience": "api"}),
    ] {
        let (status, response, _) = scenario
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                &default_admin,
                Some(body),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "api audience: {response}");
        assert_eq!(code(&response), "forbidden");
    }

    let (_, api_created) = scenario
        .token_value(&org, json!({"label": "api key"}))
        .await;
    let api_id = api_created["token"]["id"].as_str().expect("token id");
    let (status, response, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/tokens/{api_id}"),
            &default_admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "api revoke: {response}");
    assert_eq!(code(&response), "forbidden");

    let (status, response, _) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{other}/tokens"),
            &default_admin,
            Some(json!({"label": "foreign", "audience": "mcp", "access_level": "read"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "foreign create: {response}");

    let (_, other_created) = scenario
        .token_value(
            &other,
            json!({"label": "other mcp", "audience": "mcp", "access_level": "read"}),
        )
        .await;
    let other_id = other_created["token"]["id"].as_str().expect("token id");
    let (status, response, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{other}/tokens/{other_id}"),
            &default_admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "foreign revoke: {response}");

    let (status, response, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/tokens/{other_id}"),
            &default_admin,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "cross-org id: {response}");

    let (status, response, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{org}/tokens/{other_id}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "global cross-org id: {response}"
    );

    let (status, global_mcp, _) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{other}/tokens"),
            TOKEN_GLOBAL,
            Some(json!({"label": "global mcp", "audience": "mcp", "access_level": "admin"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "global create: {global_mcp}");
    assert_eq!(global_mcp["token"]["audience"], "mcp");
    let global_mcp_id = global_mcp["token"]["id"].as_str().expect("token id");
    let (status, body, _) = scenario
        .request(
            Method::DELETE,
            &format!("/admin/v1/orgs/{other}/tokens/{global_mcp_id}"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "global revoke: {body}");

    for (level, secret) in [
        (Level::Read, "reader-secret"),
        (Level::Write, "writer-secret"),
    ] {
        let (_, token) = scenario.store_token(&org, "limited", Some(level), Audience::Api, secret);
        let (status, response, _) = scenario
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/tokens"),
                &token,
                Some(json!({"label": "limited mcp", "audience": "mcp", "access_level": "read"})),
            )
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{level:?} create: {response}"
        );
        let (status, response, _) = scenario
            .request(
                Method::DELETE,
                &format!("/admin/v1/orgs/{org}/tokens/{revoked_id}"),
                &token,
                None,
            )
            .await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{level:?} revoke: {response}"
        );
    }
}

#[tokio::test]
async fn read_level_org_token_reads_but_cannot_write() {
    let scenario = Scenario::new("read").await;
    let org = scenario.create_org("read-org").await;
    let (token, _) = scenario
        .token_value(&org, json!({"label": "reader", "access_level": "read"}))
        .await;

    let (status, body, _) = scenario
        .request(Method::GET, &format!("/admin/v1/orgs/{org}"), &token, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/agents"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    for (method, path, body) in [
        (
            Method::POST,
            format!("/admin/v1/orgs/{org}/agents"),
            Some(json!({"name": "Ana", "slug": "ana"})),
        ),
        (
            Method::POST,
            format!("/admin/v1/orgs/{org}/categories"),
            Some(json!({"name": "Plan"})),
        ),
        (
            Method::PATCH,
            format!("/admin/v1/orgs/{org}"),
            Some(json!({"name": "Changed"})),
        ),
        (
            Method::DELETE,
            format!("/admin/v1/orgs/{org}/agents/00000000-0000-7000-8000-000000000000"),
            None,
        ),
        (
            Method::POST,
            "/admin/v1/orgs".to_owned(),
            Some(json!({"name": "No", "slug": "no"})),
        ),
    ] {
        let (status, response, _) = scenario.request(method.clone(), &path, &token, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {response}");
        assert_eq!(code(&response), "forbidden", "{method} {path}: {response}");
    }

    let (status, response, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{response}");

    let (status, response, _) = scenario
        .request(
            Method::POST,
            &format!(
                "/admin/v1/orgs/{org}/conversations/00000000-0000-7000-8000-000000000000/read"
            ),
            &token,
            None,
        )
        .await;
    assert_ne!(
        status,
        StatusCode::FORBIDDEN,
        "personal read route must admit a read token: {response}"
    );
}

#[tokio::test]
async fn write_level_org_token_writes_but_cannot_manage_tokens_or_org() {
    let scenario = Scenario::new("write").await;
    let org = scenario.create_org("write-org").await;
    let (token, created) = scenario
        .token_value(&org, json!({"label": "writer", "access_level": "write"}))
        .await;
    let token_id = created["token"]["id"].as_str().expect("token id");

    let (status, body, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/agents"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body, _) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/categories"),
            &token,
            Some(json!({"name": "Plan"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    for (method, path) in [
        (Method::GET, format!("/admin/v1/orgs/{org}/tokens")),
        (Method::POST, format!("/admin/v1/orgs/{org}/tokens")),
        (
            Method::GET,
            format!("/admin/v1/orgs/{org}/tokens/{token_id}"),
        ),
        (
            Method::DELETE,
            format!("/admin/v1/orgs/{org}/tokens/{token_id}"),
        ),
        (Method::GET, format!("/admin/v1/orgs/{org}/backup")),
        (Method::DELETE, format!("/admin/v1/orgs/{org}")),
    ] {
        let body = (method == Method::POST).then(|| json!({"label": "forbidden"}));
        let (status, response, _) = scenario.request(method.clone(), &path, &token, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {response}");
        assert_eq!(code(&response), "forbidden", "{method} {path}: {response}");
    }
}

#[tokio::test]
async fn null_and_admin_level_org_tokens_keep_admin_behaviour() {
    let scenario = Scenario::new("admin").await;
    let org = scenario.create_org("admin-org").await;
    let (default_token, created) = scenario
        .token_value(&org, json!({"label": "legacy admin"}))
        .await;
    assert!(created["token"]["access_level"].is_null());
    let (explicit_token, created_explicit) = scenario
        .token_value(
            &org,
            json!({"label": "explicit admin", "access_level": "admin"}),
        )
        .await;
    assert_eq!(created_explicit["token"]["access_level"], "admin");

    for (index, token) in [&default_token, &explicit_token].into_iter().enumerate() {
        let (status, body, _) = scenario
            .request(
                Method::GET,
                &format!("/admin/v1/orgs/{org}/tokens"),
                token,
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "GET tokens: {body}");

        let (status, body, _) = scenario
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org}/categories"),
                token,
                Some(json!({"name": format!("Plan {index}")})),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "POST categories: {body}");

        let (status, body, _) = scenario
            .request(
                Method::POST,
                "/admin/v1/orgs",
                token,
                Some(json!({"name": "Platform", "slug": "platform"})),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "POST orgs: {body}");
    }
}

fn concrete_path(path: &str, value: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let end = rest[start..]
            .find('}')
            .map(|offset| start + offset + 1)
            .expect("closing brace");
        out.push_str(value);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

#[tokio::test]
async fn mcp_audience_token_is_rejected_on_every_rest_route() {
    let scenario = Scenario::new("mcp-gate").await;
    let org = scenario.create_org("gate-org").await;
    let (api_token, _) = scenario
        .token_value(&org, json!({"label": "api admin", "access_level": "admin"}))
        .await;
    let org_id = org.parse::<OrgId>().expect("org id");
    let secret = "mcp-gate-secret";
    let record = scenario
        .store
        .tokens()
        .create_with_access(
            Some(org_id),
            "mcp admin",
            &cheap_hash(secret),
            Some(Level::Admin),
            Audience::Mcp,
        )
        .expect("mcp token");
    let mcp_token = format!("poph_{}_{secret}", record.id);

    let (status, body, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/tokens"),
            &api_token,
            None,
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "api token must keep working: {body}"
    );

    let doc = serde_json::to_value(poph_server::openapi()).expect("openapi json");
    let paths = doc["paths"].as_object().expect("openapi paths");
    let mut checked = 0;
    for (path, item) in paths {
        for method in ["get", "post", "put", "patch", "delete"] {
            if item.get(method).is_none() {
                continue;
            }
            let method = Method::from_bytes(method.to_uppercase().as_bytes()).expect("method");
            let path = concrete_path(path, &org);
            let (status, response, _) = scenario
                .request(method.clone(), &path, &mcp_token, None)
                .await;
            assert_eq!(
                status,
                StatusCode::UNAUTHORIZED,
                "{method} {path}: {response}"
            );
            assert_eq!(
                code(&response),
                "unauthorized",
                "{method} {path}: {response}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 100, "too few operations checked: {checked}");

    for path in [
        "/healthz".to_owned(),
        "/metrics".to_owned(),
        "/admin/v1/openapi.json".to_owned(),
        "/admin/v1/ui-config".to_owned(),
        format!("/admin/v1/orgs/{org}/events"),
        format!("/admin/v1/orgs/{org}/tokens"),
    ] {
        let (status, response, _) = scenario.request(Method::GET, &path, &mcp_token, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}: {response}");
        assert_eq!(code(&response), "unauthorized", "{path}: {response}");
    }
}
