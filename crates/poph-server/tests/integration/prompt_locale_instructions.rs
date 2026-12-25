use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_agent::compose_secure_instructions;
use poph_server::ServerState;
use poph_store::Store;
use poph_types::config::GlobalTokenConfig;
use poph_types::{HarnessConfig, OrgId, StructuredInstructions};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_locale-test-global";

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash password")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    directory: PathBuf,
    store: std::sync::Arc<Store>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("data");
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = std::sync::Arc::new(Store::open(&config).expect("opens the database"));
        let server_state =
            ServerState::new(std::sync::Arc::clone(&store), config).expect("server state");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, server_state, async {
                let _ = signal.await;
            })
            .await;
        });

        let base = format!("http://{address}");
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("HTTP client");

        let scenario = Self {
            base,
            client,
            directory,
            store,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    async fn wait_until_ready(&self) {
        let started_at = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if started_at.elapsed() < Duration::from_secs(10) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn store(&self) -> &Store {
        &self.store
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
        if_match: Option<u64>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(version) = if_match {
            request = request.header("If-Match", version.to_string());
        }
        if let Some(value) = body {
            request = request.json(&value);
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let parsed = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, parsed)
    }

    async fn create_org(&self, display_name: &str, slug: &str) -> Value {
        let (status, body) = self
            .request(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": display_name, "slug": slug })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body
    }

    async fn create_token(&self, org_id: &str, label: &str) -> String {
        let (status, body) = self
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": label })),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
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

fn structured(language: &str) -> Value {
    json!({
        "identity": {"name": "Marina", "role": "attendant", "company": "Aurora Store", "company_description": "Home goods store."},
        "principles": [{"rule": "Confirm the address before finishing the order.", "fallback_action": "say_dont_know"}],
        "scope": {"does": "Answers questions about products and orders.", "does_not": "Does not take payments."},
        "tone": {"language": language, "style": "professional", "emoji_policy": "moderate", "format": "simple_lists", "extra_restrictions": "Do not use slang."},
        "tools": [{"name": "buscar_produto", "enabled": true, "when_to_use": "product questions"}],
        "extra_instructions": "Greet by name when given."
    })
}

fn composed(value: &Value) -> String {
    compose_secure_instructions(
        &StructuredInstructions::from_tolerant_json(&value.to_string())
            .expect("structured JSON parses"),
    )
}

fn row_bytes(store: &Store, org: OrgId, agent: poph_types::AgentId) -> (String, String, u64, bool) {
    let row = store.instructions().get(org, agent).expect("row exists");
    (
        row.structured_json,
        row.markdown,
        row.version,
        row.derived_from_json,
    )
}

#[tokio::test]
async fn stale_derived_row_reads_in_its_locale_without_a_write() {
    let scenario = Scenario::new("locale-stale").await;
    let org_body = scenario.create_org("Locale Org", "locale-org").await;
    let org_id_text = org_body["id"].as_str().unwrap();
    let org: OrgId = org_id_text.parse().unwrap();
    let token = scenario.create_token(org_id_text, "main").await;
    let agent = scenario
        .store()
        .agents()
        .create(
            org,
            poph_store::NewAgent {
                name: "Locale Agent".into(),
                slug: "locale-agent".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;

    let portuguese = structured("pt-BR");
    let stale = composed(&structured("en"));
    scenario
        .store()
        .instructions()
        .save(org, agent, 0, &portuguese.to_string(), &stale, true)
        .unwrap();
    let before = row_bytes(scenario.store(), org, agent);

    let collection = format!("/admin/v1/orgs/{org_id_text}/agents/{agent}/instructions");
    let current = format!("{collection}/current");
    let expected = composed(&portuguese);

    let (status, shown) = scenario
        .request(Method::GET, &current, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["markdown"], expected);
    assert_ne!(shown["markdown"], stale);
    assert_eq!(shown["version"], before.2);
    assert_eq!(shown["derived_from_json"], true);

    let (status, listed) = scenario
        .request(Method::GET, &collection, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["items"][0]["markdown"], expected);

    let (status, detail) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org_id_text}/agents/{agent}"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["instructions"]["markdown"], expected);

    assert_eq!(row_bytes(scenario.store(), org, agent), before);
}

#[tokio::test]
async fn hand_written_and_legacy_rows_read_byte_for_byte() {
    let scenario = Scenario::new("locale-legacy").await;
    let org_body = scenario.create_org("Legacy Org", "legacy-org").await;
    let org_id_text = org_body["id"].as_str().unwrap();
    let org: OrgId = org_id_text.parse().unwrap();
    let token = scenario.create_token(org_id_text, "main").await;
    let make_agent = |slug: &str| {
        scenario
            .store()
            .agents()
            .create(
                org,
                poph_store::NewAgent {
                    name: "Legacy Agent".into(),
                    slug: slug.into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .id
    };

    let hand_agent = make_agent("hand-agent");
    let hand_collection = format!("/admin/v1/orgs/{org_id_text}/agents/{hand_agent}/instructions");
    let (status, created) = scenario
        .request(
            Method::POST,
            &hand_collection,
            &token,
            Some(json!({"markdown": "Hand written prompt."})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["markdown"], "Hand written prompt.");
    let (status, shown) = scenario
        .request(
            Method::GET,
            &format!("{hand_collection}/current"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["markdown"], "Hand written prompt.");
    assert_eq!(shown["derived_from_json"], false);

    let legacy_agent = make_agent("legacy-agent");
    scenario
        .store()
        .instructions()
        .save(
            org,
            legacy_agent,
            0,
            r#"{"identity":{"name":"Marina"}}"#,
            "Stored legacy text.",
            true,
        )
        .unwrap();
    let before = row_bytes(scenario.store(), org, legacy_agent);
    let (status, shown) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org_id_text}/agents/{legacy_agent}/instructions/current"),
            &token,
            None,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["markdown"], "Stored legacy text.");
    assert_eq!(row_bytes(scenario.store(), org, legacy_agent), before);
}

#[tokio::test]
async fn language_switch_save_reload_changes_preview_and_storage() {
    let scenario = Scenario::new("locale-switch").await;
    let org_body = scenario.create_org("Switch Org", "switch-org").await;
    let org_id_text = org_body["id"].as_str().unwrap();
    let org: OrgId = org_id_text.parse().unwrap();
    let token = scenario.create_token(org_id_text, "main").await;
    let agent = scenario
        .store()
        .agents()
        .create(
            org,
            poph_store::NewAgent {
                name: "Switch Agent".into(),
                slug: "switch-agent".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let collection = format!("/admin/v1/orgs/{org_id_text}/agents/{agent}/instructions");
    let current = format!("{collection}/current");

    let portuguese = structured("pt-BR");
    let (status, created) = scenario
        .request(
            Method::POST,
            &collection,
            &token,
            Some(json!({"structured": portuguese})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["markdown"], composed(&portuguese));
    assert_eq!(created["version"], 1);

    let spanish = structured("es");
    let (status, updated) = scenario
        .request(
            Method::PATCH,
            &current,
            &token,
            Some(json!({"structured": spanish})),
            Some(1),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["markdown"], composed(&spanish));
    assert_ne!(updated["markdown"], created["markdown"]);
    assert_eq!(updated["version"], 2);

    let (status, shown) = scenario
        .request(Method::GET, &current, &token, None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["markdown"], composed(&spanish));

    let stored = row_bytes(scenario.store(), org, agent);
    assert_eq!(stored.1, composed(&spanish));
    let stored_json: Value = serde_json::from_str(&stored.0).unwrap();
    assert_eq!(stored_json["tone"]["language"], "es");
}
