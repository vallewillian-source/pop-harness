use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::password_hash::{PasswordHasher, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use poph_mcp::catalogue::spec::ToolSpec;
use poph_mcp::catalogue::{Catalogue, CatalogueSettings};
use poph_server::ServerState;
use poph_store::{Audience, ExternalActions, Level, NewOrg, NewOrgMcpSettings, Store};
use poph_types::config::GlobalTokenConfig;
use poph_types::{HarnessConfig, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

pub const GLOBAL_TOKEN: &str = "pophg_mcp03-global";

pub fn cheap_hash(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(8, 1, 1, None).expect("cheap argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password(value.as_bytes(), &salt)
        .expect("cheap argon2 hash")
        .to_string()
}

pub struct Scenario {
    pub base: String,
    pub client: Client,
    pub store: Arc<Store>,
    pub state: ServerState,
    pub folder: PathBuf,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Scenario {
    pub async fn spawn(
        label: &str,
        specs: Option<Vec<ToolSpec>>,
        configure: impl FnOnce(&mut HarnessConfig, &Path),
    ) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder =
            std::env::temp_dir().join(format!("poph-mcp03-{label}-{}-{stamp}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("data")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("data");
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "mcp03".to_owned(),
            hash: cheap_hash(GLOBAL_TOKEN),
        }];
        configure(&mut config, &folder);
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(Arc::clone(&store), config).expect("server state");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let router = match specs {
            Some(specs) => {
                let openapi = serde_json::to_value(poph_server::openapi()).expect("openapi");
                let catalogue =
                    Catalogue::from_specs(specs, &openapi, CatalogueSettings::default())
                        .expect("test catalogue");
                poph_server::api::router_with_mcp_catalogue(state.clone(), catalogue)
            }
            None => poph_server::router(state.clone()),
        };
        let (shutdown, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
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
            store,
            state,
            folder,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_ready().await;
        scenario
    }

    pub async fn wait_until_ready(&self) {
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

    pub fn org(&self, slug: &str) -> OrgId {
        self.store
            .orgs()
            .create(NewOrg {
                name: format!("Org {slug}"),
                slug: slug.to_owned(),
                config_json: "{}".to_owned(),
            })
            .expect("org")
            .id
    }

    pub fn enable_org(
        &self,
        org: OrgId,
        enabled: bool,
        toolsets_json: &str,
        external_actions: ExternalActions,
    ) {
        let current = self
            .store
            .mcp_settings()
            .get(org)
            .expect("reads settings")
            .map(|row| row.version)
            .unwrap_or(0);
        self.store
            .mcp_settings()
            .upsert(
                org,
                NewOrgMcpSettings {
                    enabled,
                    toolsets_json: toolsets_json.to_owned(),
                    external_actions,
                },
                current,
            )
            .expect("writes org MCP settings");
        self.state.invalidate_mcp_settings(org);
    }

    pub fn token(
        &self,
        org: Option<OrgId>,
        label: &str,
        level: Option<Level>,
        audience: Audience,
    ) -> String {
        let secret = format!("{label}-secret-{}", OrgId::generate());
        let record = self
            .store
            .tokens()
            .create_with_access(org, label, &cheap_hash(&secret), level, audience)
            .expect("creates token");
        format!("poph_{}_{secret}", record.id)
    }

    pub fn mcp_url(&self, query: Option<&str>) -> String {
        match query {
            Some(query) if !query.is_empty() => format!("{}/mcp?{query}", self.base),
            _ => format!("{}/mcp", self.base),
        }
    }
}

#[allow(dead_code)]
pub fn discover_body() -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "server/discover",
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

#[allow(dead_code)]
pub fn tool_call_body(id: i64, name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "_meta": {
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientInfo": {
                    "name": "raw-test-client",
                    "version": "2.0.0"
                },
                "io.modelcontextprotocol/clientCapabilities": {}
            },
            "name": name,
            "arguments": arguments
        }
    })
}

impl Scenario {
    #[allow(dead_code)]
    pub async fn raw_mcp(
        &self,
        method: Method,
        token: Option<&str>,
        query: Option<&str>,
        body: Option<Value>,
        origin: Option<&str>,
    ) -> reqwest::Response {
        let mut headers: Vec<(&str, &str)> = Vec::new();
        if let Some(origin) = origin {
            headers.push(("origin", origin));
        }
        self.raw_mcp_with(method, token, query, body, &headers)
            .await
    }

    #[allow(dead_code)]
    pub async fn raw_mcp_with(
        &self,
        method: Method,
        token: Option<&str>,
        query: Option<&str>,
        body: Option<Value>,
        extra_headers: &[(&str, &str)],
    ) -> reqwest::Response {
        let mut request = self.client.request(method, self.mcp_url(query));
        request = request
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2026-07-28");
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        for (name, value) in extra_headers {
            request = request.header(*name, *value);
        }
        if let Some(body) = body {
            if let Some(method) = body.get("method").and_then(Value::as_str) {
                request = request.header("mcp-method", method);
                if method == "tools/call"
                    && let Some(name) = body
                        .get("params")
                        .and_then(|params| params.get("name"))
                        .and_then(Value::as_str)
                {
                    request = request.header("mcp-name", name);
                }
                if method == "prompts/get"
                    && let Some(name) = body
                        .get("params")
                        .and_then(|params| params.get("name"))
                        .and_then(Value::as_str)
                {
                    request = request.header("mcp-name", name);
                }
                if method == "resources/read"
                    && let Some(uri) = body
                        .get("params")
                        .and_then(|params| params.get("uri"))
                        .and_then(Value::as_str)
                {
                    request = request.header("mcp-name", uri);
                }
            }
            request = request.json(&body);
        }
        request.send().await.expect("raw MCP request")
    }

    #[allow(dead_code)]
    pub async fn rest_json(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("REST JSON request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, value)
    }

    #[allow(dead_code)]
    pub async fn rest(&self, method: Method, path: &str, token: &str) -> (StatusCode, Value) {
        let response = self
            .client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(token)
            .send()
            .await
            .expect("REST request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, value)
    }
}
