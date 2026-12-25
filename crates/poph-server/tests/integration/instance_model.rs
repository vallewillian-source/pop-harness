use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::net::TcpListener as StdTcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use poph_server::instance_settings::{LlmOverrides, ModelSettingsInput, OverrideSource};
use poph_server::{CipherKey, InstanceSettings, ServerState};
use poph_store::{Page, Store};
use poph_types::config::GlobalTokenConfig;
use poph_types::{HarnessConfig, Secret};
use rand_core::OsRng;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TOKEN_GLOBAL: &str = "pophg_instance-model-global";
const CIPHER: &str = "lhn13-test-cipher-key";
const PROVIDER_ERROR_BODY: &str = "PROVIDER-ERROR-BODY-SENTINEL-7f3a";
const MSG_OK_WITH_TOOL: &str = "The model answered and can use tools.";
const MSG_OK_WITHOUT_TOOL: &str = "The model answered but did not call the tool. Lookups in the knowledge base may fail. Try another model.";
const MSG_NO_CONNECTION: &str =
    "No answer from this address. From a container, 127.0.0.1 is the container itself.";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct SettingsOptions {
    url_base: Option<String>,
    model: Option<String>,
    overrides: LlmOverrides,
    environment: Vec<(String, String)>,
    managed: bool,
}

impl Default for SettingsOptions {
    fn default() -> Self {
        Self {
            url_base: None,
            model: None,
            overrides: LlmOverrides::default(),
            environment: Vec::new(),
            managed: true,
        }
    }
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    settings: InstanceSettings,
    store: Arc<Store>,
    disable: Option<oneshot::Sender<()>>,
    reloader: Option<JoinHandle<()>>,
}

struct Answer {
    status: StatusCode,
    body: Value,
    raw: String,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::with_options(label, SettingsOptions::default()).await
    }

    async fn with_options(label: &str, options: SettingsOptions) -> Self {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-instance-model-{label}-{}-{stamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        let data = folder.join("data");
        fs::create_dir_all(&data).expect("creates the data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = data.clone();
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "test".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        if let Some(url_base) = &options.url_base {
            config.llm.url_base = url_base.clone();
        }
        if let Some(model) = &options.model {
            config.llm.model = model.clone();
        }
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let environment: BTreeMap<String, String> = options.environment.into_iter().collect();
        let settings = InstanceSettings::new(
            data.clone(),
            CipherKey::derive(CIPHER).expect("cipher key"),
            config.clone(),
            options.overrides,
            environment,
        )
        .expect("instance settings");
        let mut state = ServerState::new(Arc::clone(&store), config).expect("server state");
        if options.managed {
            state = state.with_instance_settings(settings.clone());
        }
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
                .no_proxy()
                .timeout(Duration::from_secs(30))
                .build()
                .expect("HTTP client"),
            folder,
            settings,
            store,
            disable: Some(disable),
            reloader: None,
        };
        scenario.wait_boot().await;
        scenario
    }

    async fn wait_boot(&self) {
        for _ in 0..500 {
            if let Ok(response) = self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
                && response.status().is_success()
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("server did not start");
    }

    fn start_reloader(&mut self) {
        let settings = self.settings.clone();
        let handle = tokio::spawn(async move {
            let mut served = settings.generation();
            loop {
                let generation = settings.wait_for_reload(served).await;
                if generation <= served {
                    continue;
                }
                served = generation;
                let Some(pending) = settings.pending_reload() else {
                    continue;
                };
                match settings.resolve(Some(&pending.candidate)) {
                    Ok(_) => {
                        let _ = settings.confirm_reload(pending.generation);
                    }
                    Err(reason) => {
                        settings.rollback_reload(pending.generation, &reason);
                    }
                }
            }
        });
        self.reloader = Some(handle);
    }

    async fn ask_text(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<&str>,
    ) -> Answer {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        if let Some(text) = body {
            request = request
                .header(header::CONTENT_TYPE, "application/json")
                .body(text.to_owned());
        }
        let response = request.send().await.expect("HTTP request");
        let status = response.status();
        let raw = response.text().await.unwrap_or_default();
        let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
        Answer { status, body, raw }
    }

    async fn ask(&self, method: Method, path: &str, token: &str, body: Option<Value>) -> Answer {
        let text = body.map(|value| value.to_string());
        self.ask_text(method, path, token, text.as_deref()).await
    }

    async fn get_model(&self) -> Answer {
        self.ask(Method::GET, "/admin/v1/instance/model", TOKEN_GLOBAL, None)
            .await
    }

    async fn put_model(&self, body: Value) -> Answer {
        self.ask(
            Method::PUT,
            "/admin/v1/instance/model",
            TOKEN_GLOBAL,
            Some(body),
        )
        .await
    }

    async fn test_model(&self, body: Option<Value>) -> Answer {
        self.ask(
            Method::POST,
            "/admin/v1/instance/model/test",
            TOKEN_GLOBAL,
            body,
        )
        .await
    }

    async fn create_org_token(&self) -> String {
        let org = self
            .ask(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({"name": "Model Org", "slug": "model-org"})),
            )
            .await;
        assert_eq!(org.status, StatusCode::CREATED, "{}", org.raw);
        let id = org.body["id"].as_str().expect("org id");
        let token = self
            .ask(
                Method::POST,
                &format!("/admin/v1/orgs/{id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({"label": "org"})),
            )
            .await;
        assert_eq!(token.status, StatusCode::CREATED, "{}", token.raw);
        token.body["value"]
            .as_str()
            .expect("token value")
            .to_owned()
    }

    fn data_path(&self) -> PathBuf {
        self.folder.join("data")
    }

    fn managed_path(&self) -> PathBuf {
        self.data_path().join("managed.json")
    }

    fn audit_globals(&self) -> Vec<poph_store::AuditEntry> {
        self.store
            .audit()
            .list_globals(Page::with_limit(100))
            .expect("global audit")
    }

    async fn wait_for_reload_state(&self, state: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let answer = self.get_model().await;
            assert_eq!(answer.status, StatusCode::OK, "{}", answer.raw);
            if answer.body["reload"]["state"] == state {
                return answer.body;
            }
            assert!(
                Instant::now() < deadline,
                "reload did not reach `{state}`: {}",
                answer.raw
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        if let Some(reloader) = self.reloader.take() {
            reloader.abort();
        }
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

fn closed_local_port() -> u16 {
    let listener = StdTcpListener::bind("127.0.0.1:0").expect("binds a local port");
    listener.local_addr().expect("local address").port()
}

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Capture {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn capture_logs() -> (Capture, tracing::subscriber::DefaultGuard) {
    let capture = Capture::default();
    let destination = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .without_time()
        .with_writer(move || destination.clone())
        .finish();
    let guard = tracing::subscriber::set_default(subscriber);
    (capture, guard)
}

struct Recorded {
    path: &'static str,
    authorization: Option<String>,
    body: Value,
}

struct ProviderState {
    calls: Mutex<Vec<Recorded>>,
    redirect_target: String,
    redirect_hits: Arc<AtomicUsize>,
}

struct FakeProvider {
    base: String,
    state: Arc<ProviderState>,
    disable: Option<oneshot::Sender<()>>,
}

impl FakeProvider {
    async fn start() -> Self {
        let hits = Arc::new(AtomicUsize::new(0));
        let target_router = Router::new()
            .route("/chat/completions", post(handle_redirect_target))
            .with_state(Arc::clone(&hits));
        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds the redirect target");
        let target_address = target_listener.local_addr().expect("target address");
        tokio::spawn(async move {
            let _ = axum::serve(target_listener, target_router).await;
        });
        let state = Arc::new(ProviderState {
            calls: Mutex::new(Vec::new()),
            redirect_target: format!("http://{target_address}/chat/completions"),
            redirect_hits: hits,
        });
        let router = Router::new()
            .route("/ok-tool/chat/completions", post(handle_ok_tool))
            .route("/ok-plain/chat/completions", post(handle_ok_plain))
            .route("/unauthorized/chat/completions", post(handle_unauthorized))
            .route("/missing/chat/completions", post(handle_missing))
            .route("/bad-request/chat/completions", post(handle_bad_request))
            .route("/server-error/chat/completions", post(handle_server_error))
            .route("/redirect/chat/completions", post(handle_redirect))
            .route("/slow/chat/completions", post(handle_slow))
            .route("/garbage/chat/completions", post(handle_garbage))
            .with_state(Arc::clone(&state));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds the fake provider");
        let address = listener.local_addr().expect("provider address");
        let (disable, signal) = oneshot::channel();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = signal.await;
                })
                .await;
        });
        Self {
            base: format!("http://{address}"),
            state,
            disable: Some(disable),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn calls_for(&self, path: &str) -> Vec<(&'static str, Option<String>, Value)> {
        self.state
            .calls
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .iter()
            .filter(|call| call.path == path)
            .map(|call| (call.path, call.authorization.clone(), call.body.clone()))
            .collect()
    }

    fn call_count(&self, path: &str) -> usize {
        self.calls_for(path).len()
    }

    fn redirect_hits(&self) -> usize {
        self.state.redirect_hits.load(Ordering::SeqCst)
    }
}

impl Drop for FakeProvider {
    fn drop(&mut self) {
        if let Some(disable) = self.disable.take() {
            let _ = disable.send(());
        }
    }
}

fn record(state: &Arc<ProviderState>, path: &'static str, headers: &HeaderMap, body: &Value) {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    state
        .calls
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(Recorded {
            path,
            authorization,
            body: body.clone(),
        });
}

fn ok_plain_body() -> Value {
    json!({
        "choices": [{
            "message": {"role": "assistant", "content": "ok"},
            "finish_reason": "stop"
        }]
    })
}

async fn handle_ok_tool(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/ok-tool", &headers, &body);
    Json(json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "ping", "arguments": "{\"text\":\"ok\"}"}
                }]
            },
            "finish_reason": "tool_calls"
        }]
    }))
    .into_response()
}

async fn handle_ok_plain(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/ok-plain", &headers, &body);
    Json(ok_plain_body()).into_response()
}

async fn handle_unauthorized(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/unauthorized", &headers, &body);
    (StatusCode::UNAUTHORIZED, PROVIDER_ERROR_BODY).into_response()
}

async fn handle_missing(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/missing", &headers, &body);
    (StatusCode::NOT_FOUND, PROVIDER_ERROR_BODY).into_response()
}

async fn handle_bad_request(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/bad-request", &headers, &body);
    (StatusCode::BAD_REQUEST, PROVIDER_ERROR_BODY).into_response()
}

async fn handle_server_error(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/server-error", &headers, &body);
    (StatusCode::INTERNAL_SERVER_ERROR, PROVIDER_ERROR_BODY).into_response()
}

async fn handle_redirect(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/redirect", &headers, &body);
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::LOCATION,
        header::HeaderValue::from_str(&state.redirect_target).expect("location header"),
    );
    (StatusCode::FOUND, response_headers, PROVIDER_ERROR_BODY).into_response()
}

async fn handle_slow(
    State(state): State<Arc<ProviderState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    record(&state, "/slow", &headers, &body);
    tokio::time::sleep(Duration::from_secs(12)).await;
    Json(ok_plain_body()).into_response()
}

async fn handle_garbage() -> Response {
    (StatusCode::OK, "not json").into_response()
}

async fn handle_redirect_target(State(hits): State<Arc<AtomicUsize>>) -> Json<Value> {
    hits.fetch_add(1, Ordering::SeqCst);
    Json(ok_plain_body())
}

#[tokio::test]
async fn get_reports_effective_view_saved_settings_and_reload_state() {
    let c = Scenario::new("get").await;
    let initial = c.get_model().await;
    assert_eq!(initial.status, StatusCode::OK, "{}", initial.raw);
    assert_eq!(
        initial.body["effective"],
        json!({
            "url_base": "",
            "model": "",
            "has_key": false,
            "url_base_source": "default",
            "model_source": "default",
            "key_source": "default",
            "url_base_read_only": false,
            "model_read_only": false,
            "key_read_only": false
        })
    );
    assert_eq!(
        initial.body["saved"],
        json!({"url_base": "", "model": "", "has_key": false})
    );
    assert_eq!(
        initial.body["reload"],
        json!({"state": "idle", "generation": 0, "reason": null})
    );

    let key = "sk-get-SENTINEL-11aa";
    let generation = c
        .settings
        .save_model(ModelSettingsInput {
            url_base: "http://saved.example/v1".to_owned(),
            model: "saved-model".to_owned(),
            api_key: Some(Secret::new(key.to_owned())),
        })
        .expect("saves model");
    assert_eq!(generation, 1);
    let applying = c.get_model().await;
    assert_eq!(applying.status, StatusCode::OK);
    assert_eq!(applying.body["reload"]["state"], "applying");
    assert_eq!(applying.body["reload"]["generation"], 1);
    assert_eq!(
        applying.body["effective"]["url_base"],
        "http://saved.example/v1"
    );
    assert_eq!(applying.body["saved"]["has_key"], true);

    c.settings.confirm_reload(1).expect("confirms reload");
    let after = c.get_model().await;
    assert_eq!(after.status, StatusCode::OK, "{}", after.raw);
    assert_eq!(
        after.body["effective"],
        json!({
            "url_base": "http://saved.example/v1",
            "model": "saved-model",
            "has_key": true,
            "url_base_source": "saved",
            "model_source": "saved",
            "key_source": "saved",
            "url_base_read_only": false,
            "model_read_only": false,
            "key_read_only": false
        })
    );
    assert_eq!(
        after.body["saved"],
        json!({"url_base": "http://saved.example/v1", "model": "saved-model", "has_key": true})
    );
    assert_eq!(
        after.body["reload"],
        json!({"state": "applied", "generation": 1, "reason": null})
    );
    assert!(
        !after.raw.contains(key),
        "response leaked the key: {}",
        after.raw
    );
    assert!(
        !after.raw.contains("sk-get"),
        "response leaked a key prefix"
    );
    assert!(
        !after.raw.contains("\"api_key\""),
        "response has an api_key field"
    );
}

#[tokio::test]
async fn put_without_reloader_saves_pending_candidate_audits_and_reports_applying() {
    let c = Scenario::new("put-apply").await;
    let key = "sk-put-SENTINEL-22bb";
    let answer = c
        .put_model(json!({
            "url_base": "http://127.0.0.1:11434/v1",
            "model": "qwen3.5",
            "api_key": key
        }))
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.raw);
    assert_eq!(answer.body["reload"]["state"], "applying");
    assert_eq!(answer.body["reload"]["generation"], 1);
    assert_eq!(
        answer.body["effective"]["url_base"],
        "http://127.0.0.1:11434/v1"
    );
    assert_eq!(answer.body["effective"]["model"], "qwen3.5");
    assert_eq!(answer.body["effective"]["has_key"], true);
    assert_eq!(answer.body["effective"]["url_base_source"], "saved");
    assert_eq!(answer.body["effective"]["key_source"], "saved");
    assert_eq!(answer.body["saved"]["has_key"], true);
    assert!(!answer.raw.contains(key));
    assert!(!answer.raw.contains("sk-put"));
    assert!(!answer.raw.contains("\"api_key\""));

    let pending = c.settings.pending_reload().expect("pending candidate");
    assert_eq!(pending.generation, 1);
    assert!(
        pending.candidate.encrypted_key.is_some(),
        "candidate keeps the key encrypted"
    );
    assert!(
        !c.managed_path().exists(),
        "candidate must not be written before confirmation"
    );
    let resolved = c
        .settings
        .resolve(Some(&pending.candidate))
        .expect("candidate resolves");
    assert_eq!(
        resolved.environment.get("LLM_API_KEY").map(String::as_str),
        Some(key)
    );

    let read = c.get_model().await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.raw);
    assert_eq!(read.body["reload"]["state"], "applying");
    assert_eq!(read.body["effective"]["model"], "qwen3.5");

    let second = c
        .put_model(json!({
            "url_base": "http://127.0.0.1:11434/v1",
            "model": "other",
            "api_key": "sk-second-SENTINEL-33cc"
        }))
        .await;
    assert_eq!(second.status, StatusCode::CONFLICT, "{}", second.raw);
    assert_eq!(code(&second.body), "reload_in_progress");
    assert!(!second.raw.contains("sk-second"));

    let audit = c.audit_globals();
    assert_eq!(audit.len(), 1, "only the accepted PUT is audited");
    assert_eq!(audit[0].action, "update");
    assert_eq!(audit[0].entity, "instance_model");
    assert_eq!(audit[0].entity_id.as_deref(), Some("1"));
    assert_eq!(audit[0].actor_kind, "admin_token");
    assert_eq!(audit[0].actor_id.as_deref(), Some("global:test"));
    assert_eq!(audit[0].detail_json, "{}");
    assert!(!format!("{audit:?}").contains(key));
    assert!(!format!("{audit:?}").contains("sk-put"));

    c.settings.confirm_reload(1).expect("confirms reload");
    let raw = fs::read_to_string(c.managed_path()).expect("reads managed.json");
    assert!(!raw.contains(key), "plaintext key in managed.json: {raw}");
    assert!(!raw.contains("sk-put"), "key prefix in managed.json: {raw}");
    let stored: Value = serde_json::from_str(&raw).expect("valid managed.json");
    assert_eq!(stored["model"]["url_base"], "http://127.0.0.1:11434/v1");
    assert_eq!(stored["model"]["model"], "qwen3.5");
    assert!(
        stored["model"]["encrypted_key"]
            .as_str()
            .is_some_and(|value| !value.is_empty())
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(c.managed_path())
            .expect("stat managed.json")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
    let applied = c.get_model().await;
    assert_eq!(applied.body["reload"]["state"], "applied");
    assert_eq!(applied.body["reload"]["generation"], 1);
    assert_eq!(applied.body["effective"]["model"], "qwen3.5");
    assert_eq!(applied.body["saved"]["has_key"], true);
}

#[tokio::test]
async fn put_with_reloader_applies_and_reports_rolled_back_candidate() {
    let mut c = Scenario::new("put-reloader").await;
    c.start_reloader();
    let good_key = "sk-good-SENTINEL-44dd";
    let put = c
        .put_model(json!({
            "url_base": "http://127.0.0.1:11434/v1",
            "model": "good-model",
            "api_key": good_key
        }))
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.raw);
    assert!(!put.raw.contains(good_key));
    let applied = c.wait_for_reload_state("applied").await;
    assert_eq!(applied["reload"]["generation"], 1);
    assert_eq!(applied["effective"]["model"], "good-model");
    assert_eq!(applied["effective"]["has_key"], true);
    let raw = fs::read_to_string(c.managed_path()).expect("managed.json after apply");
    assert!(!raw.contains(good_key));
    assert!(raw.contains("good-model"));
    assert!(
        c.audit_globals()
            .iter()
            .any(|entry| entry.action == "update" && entry.entity == "instance_model")
    );

    let bad_key = "sk-bad-SENTINEL-55ee";
    let generation = c
        .settings
        .save_model(ModelSettingsInput {
            url_base: "ftp://bad.example/v1".to_owned(),
            model: "bad-model".to_owned(),
            api_key: Some(Secret::new(bad_key.to_owned())),
        })
        .expect("pending bad candidate");
    assert_eq!(generation, 2);
    let reverted = c.wait_for_reload_state("reverted").await;
    assert_eq!(reverted["reload"]["generation"], 2);
    let reason = reverted["reload"]["reason"]
        .as_str()
        .expect("rollback reason");
    assert!(reason.contains("llm.url_base"), "{reason}");
    assert!(!reason.contains(bad_key), "{reason}");
    assert!(!reason.contains(good_key), "{reason}");
    assert_eq!(reverted["effective"]["model"], "good-model");
    assert_eq!(reverted["effective"]["has_key"], true);
    assert_eq!(reverted["saved"]["model"], "good-model");
    let after = fs::read_to_string(c.managed_path()).expect("managed.json after rollback");
    assert_eq!(after, raw, "rollback keeps managed.json unchanged");
    assert!(!after.contains(bad_key));
    assert!(!after.contains("bad-model"));
}

#[tokio::test]
async fn put_key_contract_keeps_clears_and_replaces_the_saved_key() {
    let c = Scenario::new("put-key").await;
    let first_key = "sk-first-SENTINEL-66ff";
    let first = c
        .put_model(json!({
            "url_base": "http://one.example/v1",
            "model": "one",
            "api_key": first_key
        }))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.raw);
    let first_candidate = c.settings.pending_reload().expect("pending").candidate;
    let first_ciphertext = first_candidate
        .encrypted_key
        .clone()
        .expect("first key encrypted");
    assert_ne!(first_ciphertext, first_key);
    c.settings.confirm_reload(1).expect("confirm first");

    let omitted = c
        .put_model(json!({
            "url_base": "http://one.example/v1",
            "model": "one-renamed"
        }))
        .await;
    assert_eq!(omitted.status, StatusCode::OK, "{}", omitted.raw);
    let omitted_candidate = c.settings.pending_reload().expect("pending").candidate;
    assert_eq!(
        omitted_candidate.encrypted_key.as_deref(),
        Some(first_ciphertext.as_str()),
        "omitted api_key keeps the saved ciphertext"
    );
    c.settings.confirm_reload(2).expect("confirm omitted");
    assert_eq!(c.get_model().await.body["saved"]["has_key"], true);

    let cleared = c
        .put_model(json!({
            "url_base": "http://one.example/v1",
            "model": "one-renamed",
            "api_key": ""
        }))
        .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.raw);
    let cleared_candidate = c.settings.pending_reload().expect("pending").candidate;
    assert!(cleared_candidate.encrypted_key.is_none());
    c.settings.confirm_reload(3).expect("confirm clear");
    let after_clear = c.get_model().await;
    assert_eq!(after_clear.body["saved"]["has_key"], false);
    assert_eq!(after_clear.body["effective"]["has_key"], false);
    let raw = fs::read_to_string(c.managed_path()).expect("managed.json after clear");
    assert!(!raw.contains("encrypted_key"), "{raw}");
    assert!(!raw.contains(first_key));

    let second_key = "sk-second-SENTINEL-77aa";
    let replaced = c
        .put_model(json!({
            "url_base": "http://one.example/v1",
            "model": "one-renamed",
            "api_key": second_key
        }))
        .await;
    assert_eq!(replaced.status, StatusCode::OK, "{}", replaced.raw);
    let replaced_candidate = c.settings.pending_reload().expect("pending").candidate;
    let resolved = c
        .settings
        .resolve(Some(&replaced_candidate))
        .expect("candidate resolves");
    assert_eq!(
        resolved.environment.get("LLM_API_KEY").map(String::as_str),
        Some(second_key)
    );
    assert!(!replaced.raw.contains(second_key));
}

#[tokio::test]
async fn read_only_origins_refuse_overwrite_with_409() {
    let c = Scenario::with_options(
        "read-only",
        SettingsOptions {
            url_base: Some("http://file.example/v1".to_owned()),
            model: Some("env-model".to_owned()),
            overrides: LlmOverrides {
                url_base: Some(OverrideSource::File),
                model: Some(OverrideSource::Environment),
                key_env: None,
            },
            environment: vec![("LLM_API_KEY".to_owned(), "env-key-SENTINEL-88bb".to_owned())],
            managed: true,
        },
    )
    .await;
    let env_key = "env-key-SENTINEL-88bb";
    let view = c.get_model().await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.raw);
    assert_eq!(view.body["effective"]["url_base"], "http://file.example/v1");
    assert_eq!(view.body["effective"]["model"], "env-model");
    assert_eq!(view.body["effective"]["url_base_source"], "file");
    assert_eq!(view.body["effective"]["model_source"], "environment");
    assert_eq!(view.body["effective"]["key_source"], "environment");
    assert_eq!(view.body["effective"]["url_base_read_only"], true);
    assert_eq!(view.body["effective"]["model_read_only"], true);
    assert_eq!(view.body["effective"]["key_read_only"], true);
    assert_eq!(view.body["effective"]["has_key"], true);
    assert!(!view.raw.contains(env_key));
    assert!(!view.raw.contains("env-key"));

    let url_conflict = c
        .put_model(json!({
            "url_base": "http://other.example/v1",
            "model": "env-model"
        }))
        .await;
    assert_eq!(
        url_conflict.status,
        StatusCode::CONFLICT,
        "{}",
        url_conflict.raw
    );
    assert_eq!(code(&url_conflict.body), "read_only_field");
    assert_eq!(url_conflict.body["details"]["field"], "url_base");
    assert_eq!(url_conflict.body["details"]["source"], "file");

    let model_conflict = c
        .put_model(json!({
            "url_base": "http://file.example/v1",
            "model": "other-model"
        }))
        .await;
    assert_eq!(
        model_conflict.status,
        StatusCode::CONFLICT,
        "{}",
        model_conflict.raw
    );
    assert_eq!(code(&model_conflict.body), "read_only_field");
    assert_eq!(model_conflict.body["details"]["field"], "model");
    assert_eq!(model_conflict.body["details"]["source"], "environment");

    let key_conflict = c
        .put_model(json!({
            "url_base": "http://file.example/v1",
            "model": "env-model",
            "api_key": "candidate-key-SENTINEL-99cc"
        }))
        .await;
    assert_eq!(
        key_conflict.status,
        StatusCode::CONFLICT,
        "{}",
        key_conflict.raw
    );
    assert_eq!(code(&key_conflict.body), "read_only_field");
    assert_eq!(key_conflict.body["details"]["field"], "api_key");
    assert_eq!(key_conflict.body["details"]["source"], "environment");
    assert!(!key_conflict.raw.contains("candidate-key"));
    assert!(!key_conflict.raw.contains("env-key"));
    assert!(c.audit_globals().is_empty());
    assert!(c.settings.pending_reload().is_none());

    let accepted = c
        .put_model(json!({
            "url_base": "http://file.example/v1",
            "model": "env-model"
        }))
        .await;
    assert_eq!(accepted.status, StatusCode::OK, "{}", accepted.raw);
    assert_eq!(accepted.body["reload"]["state"], "applying");
    assert!(!accepted.raw.contains("env-key"));
    assert_eq!(c.audit_globals().len(), 1);
}

#[tokio::test]
async fn invalid_put_values_answer_400_without_secrets_and_without_audit() {
    let c = Scenario::new("put-invalid").await;
    let key = "sk-invalid-SENTINEL-aa11";

    let bad_scheme = c
        .put_model(json!({
            "url_base": "ftp://example.test/v1",
            "model": "model",
            "api_key": key
        }))
        .await;
    assert_eq!(
        bad_scheme.status,
        StatusCode::BAD_REQUEST,
        "{}",
        bad_scheme.raw
    );
    assert_eq!(code(&bad_scheme.body), "validation_error");
    assert_eq!(bad_scheme.body["details"]["field"], "url_base");
    assert!(!bad_scheme.raw.contains(key));
    assert!(!bad_scheme.raw.contains("sk-invalid"));

    let malformed_url = c
        .put_model(json!({
            "url_base": "http://bad host/v1",
            "model": "model",
            "api_key": key
        }))
        .await;
    assert_eq!(
        malformed_url.status,
        StatusCode::BAD_REQUEST,
        "{}",
        malformed_url.raw
    );
    assert_eq!(malformed_url.body["details"]["field"], "url_base");
    assert!(
        malformed_url.body["details"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("valid URL"))
    );
    assert!(!malformed_url.raw.contains(key));

    let empty_url = c
        .put_model(json!({"url_base": "", "model": "model", "api_key": key}))
        .await;
    assert_eq!(
        empty_url.status,
        StatusCode::BAD_REQUEST,
        "{}",
        empty_url.raw
    );
    assert_eq!(empty_url.body["details"]["field"], "url_base");
    assert_eq!(empty_url.body["details"]["reason"], "must not be empty");
    assert!(!empty_url.raw.contains(key));

    let empty_model = c
        .put_model(json!({"url_base": "https://example.test/v1", "model": "", "api_key": key}))
        .await;
    assert_eq!(
        empty_model.status,
        StatusCode::BAD_REQUEST,
        "{}",
        empty_model.raw
    );
    assert_eq!(empty_model.body["details"]["field"], "model");
    assert_eq!(empty_model.body["details"]["reason"], "must not be empty");
    assert!(!empty_model.raw.contains(key));

    let bad_key = c
        .put_model(json!({
            "url_base": "https://example.test/v1",
            "model": "model",
            "api_key": format!("{key}\nnext")
        }))
        .await;
    assert_eq!(bad_key.status, StatusCode::BAD_REQUEST, "{}", bad_key.raw);
    assert_eq!(bad_key.body["details"]["field"], "api_key");
    assert!(
        bad_key.body["details"]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("HTTP header"))
    );
    assert!(!bad_key.raw.contains(key));
    assert!(!bad_key.raw.contains("sk-invalid"));

    let malformed_json = c
        .ask_text(
            Method::PUT,
            "/admin/v1/instance/model",
            TOKEN_GLOBAL,
            Some(&format!(
                "{{\"url_base\":\"https://example.test/v1\",\"model\":\"model\",\"api_key\":\"{key}\""
            )),
        )
        .await;
    assert_eq!(
        malformed_json.status,
        StatusCode::BAD_REQUEST,
        "{}",
        malformed_json.raw
    );
    assert_eq!(code(&malformed_json.body), "invalid_request");
    assert!(!malformed_json.raw.contains(key));

    assert!(c.audit_globals().is_empty());
    assert!(c.settings.pending_reload().is_none());
    assert!(!c.managed_path().exists());
}

#[tokio::test]
async fn test_endpoint_reports_each_provider_state_and_never_follows_redirects() {
    let provider = FakeProvider::start().await;
    let c = Scenario::new("test-states").await;
    let key = "sk-provider-SENTINEL-bb22";

    let ok_tool = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-tool"),
            "model": "test-model",
            "api_key": key
        })))
        .await;
    assert_eq!(ok_tool.status, StatusCode::OK, "{}", ok_tool.raw);
    assert_eq!(ok_tool.body["state"], "ok_with_tool");
    assert_eq!(ok_tool.body["message"], MSG_OK_WITH_TOOL);
    assert_eq!(ok_tool.body["tool_called"], true);
    assert_eq!(ok_tool.body["http_status"], 200);
    assert!(!ok_tool.raw.contains(key));
    assert!(!ok_tool.raw.contains("sk-provider"));
    assert!(!ok_tool.raw.contains(PROVIDER_ERROR_BODY));
    let calls = provider.calls_for("/ok-tool");
    assert_eq!(calls.len(), 1);
    let (_, authorization, sent) = &calls[0];
    assert!(
        authorization.as_deref() == Some(format!("Bearer {key}").as_str()),
        "the provider must receive the candidate key as a bearer header"
    );
    assert_eq!(sent["model"], "test-model");
    assert_eq!(sent["stream"], false);
    assert_eq!(sent["messages"].as_array().map(Vec::len), Some(1));
    assert_eq!(sent["messages"][0]["role"], "user");
    assert!(
        sent["messages"][0]["content"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert_eq!(sent["tools"].as_array().map(Vec::len), Some(1));
    assert_eq!(sent["tools"][0]["type"], "function");
    assert_eq!(sent["tools"][0]["function"]["name"], "ping");
    assert!(sent["tools"][0]["function"]["parameters"].is_object());

    let ok_plain = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-plain"),
            "model": "test-model",
            "api_key": ""
        })))
        .await;
    assert_eq!(ok_plain.status, StatusCode::OK, "{}", ok_plain.raw);
    assert_eq!(ok_plain.body["state"], "ok_without_tool");
    assert_eq!(ok_plain.body["message"], MSG_OK_WITHOUT_TOOL);
    assert_eq!(ok_plain.body["tool_called"], false);
    assert_eq!(ok_plain.body["http_status"], 200);
    let plain_calls = provider.calls_for("/ok-plain");
    assert_eq!(plain_calls.len(), 1);
    assert!(
        plain_calls[0].1.is_none(),
        "a blank candidate key must not send Authorization"
    );

    let key_refused = c
        .test_model(Some(json!({
            "url_base": provider.url("/unauthorized"),
            "model": "test-model",
            "api_key": key
        })))
        .await;
    assert_eq!(key_refused.status, StatusCode::OK, "{}", key_refused.raw);
    assert_eq!(key_refused.body["state"], "key_refused");
    assert_eq!(key_refused.body["http_status"], 401);
    assert_eq!(key_refused.body["tool_called"], false);
    assert!(!key_refused.raw.contains(key));
    assert!(!key_refused.raw.contains(PROVIDER_ERROR_BODY));

    let missing = c
        .test_model(Some(json!({
            "url_base": provider.url("/missing"),
            "model": "test-model"
        })))
        .await;
    assert_eq!(missing.body["state"], "model_not_found");
    assert_eq!(missing.body["http_status"], 404);
    assert!(!missing.raw.contains(PROVIDER_ERROR_BODY));

    let bad_request = c
        .test_model(Some(json!({
            "url_base": provider.url("/bad-request"),
            "model": "test-model"
        })))
        .await;
    assert_eq!(bad_request.body["state"], "model_not_found");
    assert_eq!(bad_request.body["http_status"], 400);
    assert!(!bad_request.raw.contains(PROVIDER_ERROR_BODY));

    let server_error = c
        .test_model(Some(json!({
            "url_base": provider.url("/server-error"),
            "model": "test-model"
        })))
        .await;
    assert_eq!(server_error.body["state"], "provider_error");
    assert_eq!(server_error.body["http_status"], 500);
    assert!(!server_error.raw.contains(PROVIDER_ERROR_BODY));

    let garbage = c
        .test_model(Some(json!({
            "url_base": provider.url("/garbage"),
            "model": "test-model"
        })))
        .await;
    assert_eq!(garbage.body["state"], "invalid_response");
    assert_eq!(garbage.body["http_status"], 200);

    let redirect = c
        .test_model(Some(json!({
            "url_base": provider.url("/redirect"),
            "model": "test-model",
            "api_key": key
        })))
        .await;
    assert_eq!(redirect.status, StatusCode::OK, "{}", redirect.raw);
    assert_eq!(redirect.body["state"], "provider_error");
    assert_eq!(redirect.body["http_status"], 302);
    assert_eq!(
        provider.redirect_hits(),
        0,
        "the redirect target must not be called"
    );
    assert!(!redirect.raw.contains(PROVIDER_ERROR_BODY));
    assert!(!redirect.raw.contains(key));

    let closed = closed_local_port();
    let refused = c
        .test_model(Some(json!({
            "url_base": format!("http://127.0.0.1:{closed}/v1"),
            "model": "test-model"
        })))
        .await;
    assert_eq!(refused.status, StatusCode::OK, "{}", refused.raw);
    assert_eq!(refused.body["state"], "no_connection");
    assert_eq!(refused.body["message"], MSG_NO_CONNECTION);
    assert_eq!(refused.body["http_status"], Value::Null);
    assert_eq!(refused.body["tool_called"], false);

    let invalid_url = c
        .test_model(Some(json!({
            "url_base": "ftp://example.test/v1",
            "model": "test-model",
            "api_key": key
        })))
        .await;
    assert_eq!(invalid_url.body["state"], "invalid_configuration");
    assert!(
        invalid_url.body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("http:// or https://"))
    );
    assert!(!invalid_url.raw.contains(key));

    let invalid_key = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-tool"),
            "model": "test-model",
            "api_key": format!("{key}\nnext")
        })))
        .await;
    assert_eq!(invalid_key.body["state"], "invalid_configuration");
    assert!(
        invalid_key.body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("HTTP header"))
    );
    assert!(!invalid_key.raw.contains(key));
    assert_eq!(
        provider.call_count("/ok-tool"),
        1,
        "invalid configuration must not call the provider"
    );
}

#[tokio::test]
async fn test_endpoint_uses_effective_settings_when_body_is_absent() {
    let provider = FakeProvider::start().await;
    let env_key = "env-test-SENTINEL-cc33";
    let c = Scenario::with_options(
        "test-effective",
        SettingsOptions {
            url_base: Some(provider.url("/ok-tool")),
            model: Some("effective-model".to_owned()),
            overrides: LlmOverrides::default(),
            environment: vec![("LLM_API_KEY".to_owned(), env_key.to_owned())],
            managed: true,
        },
    )
    .await;

    let empty_object = c.test_model(Some(json!({}))).await;
    assert_eq!(empty_object.status, StatusCode::OK, "{}", empty_object.raw);
    assert_eq!(empty_object.body["state"], "ok_with_tool");
    assert!(!empty_object.raw.contains(env_key));
    let first = provider.calls_for("/ok-tool");
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].2["model"], "effective-model");
    assert!(first[0].1.as_deref() == Some(format!("Bearer {env_key}").as_str()));

    let no_body = c.test_model(None).await;
    assert_eq!(no_body.status, StatusCode::OK, "{}", no_body.raw);
    assert_eq!(no_body.body["state"], "ok_with_tool");
    assert_eq!(provider.call_count("/ok-tool"), 2);

    let candidate_plain = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-plain"),
            "model": "candidate-model",
            "api_key": ""
        })))
        .await;
    assert_eq!(
        candidate_plain.status,
        StatusCode::OK,
        "{}",
        candidate_plain.raw
    );
    assert_eq!(candidate_plain.body["state"], "ok_without_tool");
    let plain = provider.calls_for("/ok-plain");
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].2["model"], "candidate-model");
    assert!(
        plain[0].1.is_none(),
        "blank candidate key sends no Authorization"
    );

    let model_fallback = c
        .test_model(Some(json!({"url_base": provider.url("/ok-tool")})))
        .await;
    assert_eq!(model_fallback.body["state"], "ok_with_tool");
    let calls = provider.calls_for("/ok-tool");
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[2].2["model"], "effective-model");
    assert!(calls[2].1.as_deref() == Some(format!("Bearer {env_key}").as_str()));

    let candidate_key = "sk-candidate-SENTINEL-dd44";
    let replaced = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-plain"),
            "model": "candidate-model",
            "api_key": candidate_key
        })))
        .await;
    assert_eq!(replaced.body["state"], "ok_without_tool");
    assert!(!replaced.raw.contains(candidate_key));
    let plain = provider.calls_for("/ok-plain");
    assert!(plain[1].1.as_deref() == Some(format!("Bearer {candidate_key}").as_str()));
}

#[tokio::test]
async fn test_endpoint_enforces_timeout_on_a_slow_provider() {
    let provider = FakeProvider::start().await;
    let c = Scenario::new("test-timeout").await;
    let key = "sk-timeout-SENTINEL-ee55";
    let started = Instant::now();
    let answer = c
        .test_model(Some(json!({
            "url_base": provider.url("/slow"),
            "model": "test-model",
            "api_key": key
        })))
        .await;
    let elapsed = started.elapsed();
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.raw);
    assert_eq!(answer.body["state"], "no_connection");
    assert_eq!(answer.body["http_status"], Value::Null);
    assert!(
        answer.body["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("10 seconds"))
    );
    assert!(!answer.raw.contains(key));
    assert!(
        elapsed >= Duration::from_secs(9) && elapsed < Duration::from_secs(15),
        "timeout elapsed {elapsed:?}"
    );
}

#[tokio::test]
async fn only_global_access_is_accepted_and_non_managed_answers_409() {
    let c = Scenario::new("access").await;
    let org_token = c.create_org_token().await;
    let key = "sk-access-SENTINEL-ff66";

    for (method, path, body) in [
        (Method::GET, "/admin/v1/instance/model", None),
        (
            Method::PUT,
            "/admin/v1/instance/model",
            Some(json!({"url_base": "http://127.0.0.1:11434/v1", "model": "m", "api_key": key})),
        ),
        (
            Method::POST,
            "/admin/v1/instance/model/test",
            Some(json!({"url_base": "ftp://bad.example/v1", "model": "m", "api_key": key})),
        ),
    ] {
        let anonymous = c.ask(method.clone(), path, "", body.clone()).await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "{} {}",
            path,
            anonymous.raw
        );
        let org = c.ask(method.clone(), path, &org_token, body.clone()).await;
        assert_eq!(org.status, StatusCode::FORBIDDEN, "{} {}", path, org.raw);
        assert_eq!(code(&org.body), "forbidden");
        assert!(!org.raw.contains(key));
        assert!(!anonymous.raw.contains(key));
    }
    let global_get = c.get_model().await;
    assert_eq!(global_get.status, StatusCode::OK, "{}", global_get.raw);
    let global_test = c
        .test_model(Some(
            json!({"url_base": "ftp://bad.example/v1", "model": "m"}),
        ))
        .await;
    assert_eq!(global_test.status, StatusCode::OK, "{}", global_test.raw);
    assert_eq!(global_test.body["state"], "invalid_configuration");

    let plain = Scenario::with_options(
        "non-managed",
        SettingsOptions {
            managed: false,
            ..SettingsOptions::default()
        },
    )
    .await;
    for (method, path, body) in [
        (Method::GET, "/admin/v1/instance/model", None),
        (
            Method::PUT,
            "/admin/v1/instance/model",
            Some(json!({"url_base": "http://127.0.0.1:11434/v1", "model": "m"})),
        ),
        (
            Method::POST,
            "/admin/v1/instance/model/test",
            Some(json!({})),
        ),
    ] {
        let answer = plain.ask(method, path, TOKEN_GLOBAL, body).await;
        assert_eq!(
            answer.status,
            StatusCode::CONFLICT,
            "{} {}",
            path,
            answer.raw
        );
        assert_eq!(code(&answer.body), "managed_mode_required");
    }
}

#[tokio::test]
async fn secrets_stay_out_of_logs_responses_managed_file_and_audit() {
    let provider = FakeProvider::start().await;
    let c = Scenario::new("secrets").await;
    let (capture, _guard) = capture_logs();
    let key = "sk-lhn13-LOGSENTINEL-4c2d";
    let prefix = "sk-lhn13";
    let secret_marker = "LOGSENTINEL";

    let put = c
        .put_model(json!({
            "url_base": "http://127.0.0.1:11434/v1",
            "model": "secret-model",
            "api_key": key
        }))
        .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.raw);
    assert!(!put.raw.contains(key));
    assert!(!put.raw.contains(prefix));

    let refused = c
        .test_model(Some(json!({
            "url_base": provider.url("/unauthorized"),
            "model": "secret-model",
            "api_key": key
        })))
        .await;
    assert_eq!(refused.body["state"], "key_refused");
    assert!(!refused.raw.contains(key));
    assert!(!refused.raw.contains(PROVIDER_ERROR_BODY));

    let ok = c
        .test_model(Some(json!({
            "url_base": provider.url("/ok-tool"),
            "model": "secret-model",
            "api_key": key
        })))
        .await;
    assert_eq!(ok.body["state"], "ok_with_tool");
    assert!(!ok.raw.contains(key));

    let read = c.get_model().await;
    assert_eq!(read.status, StatusCode::OK);
    assert!(!read.raw.contains(key));
    assert!(!read.raw.contains(prefix));

    c.settings.confirm_reload(1).expect("confirms reload");
    let managed = fs::read_to_string(c.managed_path()).expect("reads managed.json");
    assert!(!managed.contains(key), "plaintext key in managed.json");
    assert!(!managed.contains(prefix), "key prefix in managed.json");
    assert!(!managed.contains(secret_marker));

    let audit = c.audit_globals();
    let update = audit
        .iter()
        .find(|entry| entry.action == "update" && entry.entity == "instance_model")
        .expect("update audit entry");
    assert_eq!(update.actor_id.as_deref(), Some("global:test"));
    assert_eq!(update.detail_json, "{}");
    let test_entries: Vec<_> = audit
        .iter()
        .filter(|entry| entry.action == "test" && entry.entity == "instance_model")
        .collect();
    assert_eq!(test_entries.len(), 2, "both provider tests are audited");
    for entry in &test_entries {
        assert_eq!(entry.actor_id.as_deref(), Some("global:test"));
        assert_eq!(entry.detail_json, "{}");
    }
    let audit_text = format!("{audit:?}");
    assert!(!audit_text.contains(key));
    assert!(!audit_text.contains(prefix));
    assert!(!audit_text.contains(PROVIDER_ERROR_BODY));

    let logs = capture.text();
    assert!(
        logs.contains("instance model settings saved"),
        "log capture did not receive the handler log: {logs}"
    );
    assert!(!logs.contains(key), "log leaked the key");
    assert!(!logs.contains(prefix), "log leaked a key prefix");
    assert!(
        !logs.contains(PROVIDER_ERROR_BODY),
        "log leaked the provider body"
    );
}
