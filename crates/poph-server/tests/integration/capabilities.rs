use std::collections::BTreeMap;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_agent::base_knowledge::{KnowledgeSearcher, SearchFuture, SearchParameters};
use poph_agent::config_hot::{ConfigHot, HotConfigOptions};
use poph_agent::limits::{LimitOptions, Limiter};
use poph_agent::metrics::{MetricsMemory, MetricsTurn};
use poph_agent::providers::{Providers, ResolvedProvider};
use poph_agent::turn::{TurnEngine, TurnOptions};
use poph_core::llm::{FakeProvider, LlmProvider};
use poph_server::ServerState;
use poph_store::Store;
use poph_types::config::GlobalTokenConfig;
use poph_types::{AgentId, HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-capabilities";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("hash argon2")
        .to_string()
}

struct NoSearch;

impl KnowledgeSearcher for NoSearch {
    fn search(
        &self,
        _org: OrgId,
        _agent: AgentId,
        _query: String,
        _parameters: SearchParameters,
    ) -> SearchFuture<'_> {
        let future: Pin<
            Box<
                dyn Future<
                        Output = Result<
                            Vec<poph_agent::base_knowledge::RecoveredPassage>,
                            poph_agent::error::AgentError,
                        >,
                    > + Send,
            >,
        > = Box::pin(async move { Ok(Vec::new()) });
        future
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Engine {
    Absent,
    WithoutSearch,
    WithSearch,
}

struct Scenario {
    base: String,
    client: Client,
    directory: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str, engine_kind: Engine) -> Self {
        Self::with_llm(label, engine_kind, true).await
    }

    async fn with_llm(label: &str, engine_kind: Engine, configure_llm: bool) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let directory = std::env::temp_dir().join(format!(
            "poph-server-capabilities-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(directory.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = directory.join("dados");
        config.server.port = 7480;
        if configure_llm {
            config.llm.url_base = "https://api.example.test/v1".to_owned();
            config.llm.model = "deepseek/deepseek-v4.1-flash".to_owned();
        }
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let mut state = ServerState::new(Arc::clone(&store), config).expect("server state");
        if engine_kind != Engine::Absent {
            let fake = Arc::new(FakeProvider::with_scripts(vec![]));
            let provider: Arc<dyn LlmProvider> = fake.clone();
            let providers = Arc::new(Providers::new(
                ResolvedProvider::new("antigravity2api", Arc::clone(&provider), "default-model"),
                BTreeMap::new(),
            ));
            let mut engine = TurnEngine::new(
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
            )
            .with_providers(providers)
            .with_default_model("default-model".to_owned());
            if engine_kind == Engine::WithSearch {
                engine = engine.with_search(Arc::new(NoSearch));
            }
            state = state.with_engine(Arc::new(engine));
        }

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

    async fn request(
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
        let parsed = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, parsed)
    }

    async fn create_org(&self, slug: &str) -> String {
        let (status, body) = self
            .request(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": format!("Org {slug}"), "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body["id"].as_str().expect("org id").to_owned()
    }

    async fn create_token(&self, org_id: &str) -> String {
        let (status, body) = self
            .request(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": "own org" })),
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

#[tokio::test]
async fn capabilities_without_engine_report_not_configured_and_require_a_token() {
    let scenario = Scenario::new("absent", Engine::Absent).await;
    let org = scenario.create_org("cap-org-a").await;
    let path = format!("/admin/v1/orgs/{org}/capabilities");

    let (status, _) = scenario.request(Method::GET, &path, "", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = scenario
        .request(Method::GET, &path, TOKEN_GLOBAL, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "llm": { "configured": false, "default_model": "deepseek/deepseek-v4.1-flash" },
            "search": { "ready": false },
            "handoff": { "native_tool": false },
            "contacts": { "available": true },
            "active_contact": { "available": true }
        })
    );
}

#[tokio::test]
async fn capabilities_of_unconfigured_instance_report_false_and_empty_default_model() {
    let scenario = Scenario::with_llm("unconfigured", Engine::Absent, false).await;
    let org = scenario.create_org("cap-org-unconfigured").await;
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/capabilities"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "llm": { "configured": false, "default_model": "" },
            "search": { "ready": false },
            "handoff": { "native_tool": false },
            "contacts": { "available": true },
            "active_contact": { "available": true }
        })
    );
}

#[tokio::test]
async fn capabilities_with_engine_without_search_report_configured_and_not_ready() {
    let scenario = Scenario::new("engine-no-search", Engine::WithoutSearch).await;
    let org_a = scenario.create_org("cap-org-a2").await;
    let org_b = scenario.create_org("cap-org-b2").await;
    let token_a = scenario.create_token(&org_a).await;

    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org_a}/capabilities"),
            &token_a,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "llm": { "configured": true, "default_model": "deepseek/deepseek-v4.1-flash" },
            "search": { "ready": false },
            "handoff": { "native_tool": true },
            "contacts": { "available": true },
            "active_contact": { "available": true }
        })
    );

    let (status, _) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org_b}/capabilities"),
            &token_a,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn capabilities_with_search_report_ready() {
    let scenario = Scenario::new("engine-search", Engine::WithSearch).await;
    let org = scenario.create_org("cap-org-a3").await;
    let (status, body) = scenario
        .request(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/capabilities"),
            TOKEN_GLOBAL,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["search"], json!({ "ready": true }));
    assert_eq!(body["handoff"], json!({ "native_tool": true }));
    assert_eq!(
        body["llm"],
        json!({ "configured": true, "default_model": "deepseek/deepseek-v4.1-flash" })
    );
}

#[tokio::test]
async fn creating_an_agent_without_provider_or_model_stores_empty_strings() {
    let scenario = Scenario::new("create-empty", Engine::Absent).await;
    let org = scenario.create_org("cap-org-a4").await;
    let (status, body) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents"),
            TOKEN_GLOBAL,
            Some(json!({ "name": "Inherit agent" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["provider"], json!(""));
    assert_eq!(body["model"], json!(""));

    let (status, explicit) = scenario
        .request(
            Method::POST,
            &format!("/admin/v1/orgs/{org}/agents"),
            TOKEN_GLOBAL,
            Some(json!({
                "name": "Explicit agent",
                "provider": "antigravity2api",
                "model": "some-model"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{explicit}");
    assert_eq!(explicit["provider"], json!("antigravity2api"));
    assert_eq!(explicit["model"], json!("some-model"));
}
