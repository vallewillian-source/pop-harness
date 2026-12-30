use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use poph_server::ServerState;
use poph_server::update_check::{CACHE_FILE, UpdateCheck};
use poph_store::Store;
use poph_types::HarnessConfig;
use poph_types::config::{AuthMode, ExternalAuthConfig, GlobalTokenConfig};
use rand_core::OsRng;
use reqwest::Client;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TOKEN_GLOBAL: &str = "pophg_ld-0-7-update";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn newer_than_current() -> String {
    let current: Vec<u64> = env!("CARGO_PKG_VERSION")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect();
    format!("{}.0.0", current.first().copied().unwrap_or(0) + 100)
}

#[derive(Clone)]
struct FakeUpdate {
    status: StatusCode,
    body: String,
    delay: Option<Duration>,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    counter: Arc<AtomicUsize>,
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    uri: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

async fn handle_update(
    State(fake): State<FakeUpdate>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    fake.counter.fetch_add(1, Ordering::SeqCst);
    fake.requests
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .push(RecordedRequest {
            method: method.to_string(),
            uri: uri.to_string(),
            headers: headers
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .to_str()
                        .ok()
                        .map(|value| (name.to_string(), value.to_owned()))
                })
                .collect(),
            body: body.to_vec(),
        });
    if let Some(delay) = fake.delay {
        tokio::time::sleep(delay).await;
    }
    (
        fake.status,
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        fake.body.clone(),
    )
        .into_response()
}

struct FakeServer {
    url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    counter: Arc<AtomicUsize>,
}

impl FakeServer {
    async fn start(status: StatusCode, body: &str, delay: Option<Duration>) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake update server");
        let address = listener.local_addr().expect("local address");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let counter = Arc::new(AtomicUsize::new(0));
        let fake = FakeUpdate {
            status,
            body: body.to_owned(),
            delay,
            requests: Arc::clone(&requests),
            counter: Arc::clone(&counter),
        };
        let app = Router::new()
            .route("/update.json", get(handle_update))
            .with_state(fake);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            url: format!("http://{address}/update.json"),
            requests,
            counter,
        }
    }

    fn count(&self) -> usize {
        self.counter.load(Ordering::SeqCst)
    }

    fn recorded(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

struct ScenarioOptions<F> {
    configure: F,
    update_url: Option<String>,
    check_timeout: Duration,
    seed_cache: Option<String>,
}

impl<F: FnOnce(&mut HarnessConfig)> ScenarioOptions<F> {
    fn new(configure: F) -> Self {
        Self {
            configure,
            update_url: None,
            check_timeout: Duration::from_millis(500),
            seed_cache: None,
        }
    }
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    data_dir: PathBuf,
    check_started: bool,
    boot_elapsed: Duration,
    check_task: Option<JoinHandle<()>>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new<F: FnOnce(&mut HarnessConfig)>(label: &str, options: ScenarioOptions<F>) -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-instance-update-{label}-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        let data_dir = folder.join("data");
        fs::create_dir_all(&data_dir).expect("data folder");
        if let Some(seed) = options.seed_cache {
            fs::write(data_dir.join(CACHE_FILE), seed).expect("seed cache");
        }

        let mut config = HarnessConfig::default();
        config.data.directory = data_dir.clone();
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "update".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        (options.configure)(&mut config);
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let mut state = ServerState::new(store, config).expect("server state");
        if let Some(update_url) = options.update_url {
            let cache_path = data_dir.join(CACHE_FILE);
            let enabled = state.update_check().is_enabled();
            state = state.with_update_check(UpdateCheck::for_test(
                update_url,
                Some(cache_path),
                enabled,
                options.check_timeout,
            ));
        }
        let check_task = poph_server::update_check::start(&state);
        let check_started = check_task.is_some();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (shutdown, signal) = oneshot::channel();
        let boot_started = Instant::now();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = signal.await;
            })
            .await;
        });
        let mut scenario = Self {
            base: format!("http://{address}"),
            client: Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(20))
                .build()
                .expect("HTTP client"),
            folder,
            data_dir,
            check_started,
            boot_elapsed: Duration::ZERO,
            check_task,
            shutdown: Some(shutdown),
        };
        scenario.wait_until_up().await;
        scenario.boot_elapsed = boot_started.elapsed();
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

    async fn get_update(&self, token: &str) -> (StatusCode, Value) {
        self.request(Method::GET, "/admin/v1/instance/update", token, None)
            .await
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
                Some(json!({ "label": "org token" })),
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
        if let Some(task) = self.check_task.take() {
            task.abort();
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_sees_available_update_and_non_admin_does_not() {
    let upcoming = newer_than_current();
    let body = json!({
        "version": upcoming,
        "urgent": true,
        "notes": {"en": "Faster replies", "pt-BR": "Respostas mais rapidas"},
        "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v99",
        "command": "bash deploy/update.sh"
    })
    .to_string();
    let fake = FakeServer::start(StatusCode::OK, &body, None).await;
    let scenario = Scenario::new(
        "available",
        ScenarioOptions {
            update_url: Some(fake.url.clone()),
            ..ScenarioOptions::new(|_: &mut HarnessConfig| {})
        },
    )
    .await;
    assert!(scenario.check_started);
    assert!(
        scenario.boot_elapsed < Duration::from_secs(3),
        "boot waited for the check: {:?}",
        scenario.boot_elapsed
    );

    let started = Instant::now();
    let update = loop {
        let (status, body) = scenario.get_update(TOKEN_GLOBAL).await;
        if status == StatusCode::OK && body["latest_version"] == json!(upcoming) {
            break body;
        }
        if started.elapsed() > Duration::from_secs(5) {
            panic!("update state did not arrive: {status} {body}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let checked_at = update["checked_at"].clone();
    assert!(checked_at.as_i64().is_some_and(|value| value > 0));
    assert_eq!(
        update,
        json!({
            "enabled": true,
            "current_version": env!("CARGO_PKG_VERSION"),
            "latest_version": upcoming,
            "available": true,
            "urgent": true,
            "checked_at": checked_at,
            "notes": {"en": "Faster replies", "pt-BR": "Respostas mais rapidas"},
            "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v99",
            "command": "bash deploy/update.sh"
        })
    );

    let (status, _) = scenario.get_update("").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let org = scenario.create_org("update-org").await;
    let org_token = scenario.create_token(&org).await;
    let (status, body) = scenario.get_update(&org_token).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    let recorded = fake.recorded();
    assert_eq!(recorded.len(), 1);
    let request = &recorded[0];
    assert_eq!(request.method, "GET");
    assert_eq!(request.uri, "/update.json");
    assert!(request.body.is_empty());
    let prohibited = [
        env!("CARGO_PKG_VERSION").to_owned(),
        "POP Harness".to_owned(),
        "pop-harness".to_owned(),
    ];
    for (name, value) in &request.headers {
        let lower = name.to_ascii_lowercase();
        assert_ne!(lower, "authorization");
        assert_ne!(lower, "cookie");
        assert_ne!(lower, "user-agent");
        for token in &prohibited {
            assert!(
                !value.contains(token.as_str()),
                "header {name} leaks {token}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_flag_and_account_login_make_zero_requests() {
    let fake = FakeServer::start(StatusCode::OK, "{}", None).await;
    let disabled = Scenario::new(
        "disabled",
        ScenarioOptions {
            update_url: Some(fake.url.clone()),
            ..ScenarioOptions::new(|config: &mut HarnessConfig| {
                config.update_check.enabled = Some(false);
            })
        },
    )
    .await;
    assert!(!disabled.check_started);
    let (status, body) = disabled.get_update(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "enabled": false,
            "current_version": env!("CARGO_PKG_VERSION"),
            "latest_version": null,
            "available": false,
            "urgent": false,
            "checked_at": null,
            "notes": {},
            "url": null,
            "command": null
        })
    );

    let account_login = Scenario::new(
        "account-login",
        ScenarioOptions {
            update_url: Some(fake.url.clone()),
            ..ScenarioOptions::new(|config: &mut HarnessConfig| {
                config.auth.mode = AuthMode::TokenAndExternal;
                config.auth.pop_auth = true;
                config.auth.external = ExternalAuthConfig {
                    issuer: "https://auth.example.com".to_owned(),
                    audience: "pop-harness".to_owned(),
                    jwks_url: Some("https://auth.example.com/.well-known/jwks.json".to_owned()),
                    ..ExternalAuthConfig::default()
                };
            })
        },
    )
    .await;
    assert!(!account_login.check_started);
    let (status, body) = account_login.get_update(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], false);
    assert_eq!(fake.count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn enabled_check_offline_or_slow_never_blocks_boot_or_routes() {
    let fake = FakeServer::start(StatusCode::OK, "{}", Some(Duration::from_secs(5))).await;
    let scenario = Scenario::new(
        "slow",
        ScenarioOptions {
            update_url: Some(fake.url.clone()),
            check_timeout: Duration::from_millis(250),
            ..ScenarioOptions::new(|_: &mut HarnessConfig| {})
        },
    )
    .await;
    assert!(scenario.check_started);
    assert!(
        scenario.boot_elapsed < Duration::from_secs(2),
        "boot waited for the slow check: {:?}",
        scenario.boot_elapsed
    );

    let started = Instant::now();
    let (status, body) = scenario.get_update(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(body["enabled"], true);
    assert_eq!(body["latest_version"], Value::Null);
    assert_eq!(body["available"], false);
    assert_eq!(body["checked_at"], Value::Null);

    tokio::time::sleep(Duration::from_millis(400)).await;
    let cache_path = scenario.data_dir.join(CACHE_FILE);
    let cache_deadline = Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(&cache_path) {
            let cache: Value = serde_json::from_str(&text).expect("cache json");
            if cache["last_attempt_at"].as_i64().is_some() {
                assert_eq!(cache["latest_version"], Value::Null);
                break;
            }
        }
        if cache_deadline.elapsed() > Duration::from_secs(3) {
            panic!("failed check did not record its attempt timestamp");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(fake.count(), 1);

    let response = scenario
        .client
        .get(format!("{}/healthz", scenario.base))
        .send()
        .await
        .expect("health after failed check");
    assert_eq!(response.status(), StatusCode::OK);
    let (status, body) = scenario.get_update(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["latest_version"], Value::Null);
    assert_eq!(body["available"], false);
    assert_eq!(fake.count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cached_release_is_exposed_without_another_request() {
    let upcoming = newer_than_current();
    let checked_at = now_ms();
    let cache = json!({
        "last_attempt_at": checked_at + 3_600_000,
        "checked_at": checked_at,
        "latest_version": upcoming,
        "urgent": true,
        "notes": {"en": "Security fix"},
        "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v99",
        "command": "bash deploy/update.sh"
    })
    .to_string();
    let scenario = Scenario::new(
        "cache",
        ScenarioOptions {
            seed_cache: Some(cache),
            ..ScenarioOptions::new(|_: &mut HarnessConfig| {})
        },
    )
    .await;
    assert!(scenario.check_started);
    let (status, body) = scenario.get_update(TOKEN_GLOBAL).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "enabled": true,
            "current_version": env!("CARGO_PKG_VERSION"),
            "latest_version": upcoming,
            "available": true,
            "urgent": true,
            "checked_at": checked_at,
            "notes": {"en": "Security fix"},
            "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v99",
            "command": "bash deploy/update.sh"
        })
    );
}
