use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use poph_server::ServerState;
use poph_store::Store;
use poph_types::HarnessConfig;
use reqwest::{Client, Method, StatusCode};
use tokio::sync::oneshot;

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new() -> Self {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-console-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.validate().expect("valid configuration");

        let store = std::sync::Arc::new(Store::open(&config).expect("opens the database"));
        let state = ServerState::new(store, config).expect("server state");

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

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.client
            .get(self.url(path))
            .send()
            .await
            .expect("GET request")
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

fn kind(response: &reqwest::Response) -> String {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn root_serves_console_or_notice_page() {
    let scenario = Scenario::new().await;
    let response = scenario.get("/").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        kind(&response).starts_with("text/html"),
        "a raiz tem de ser HTML, veio `{}`",
        kind(&response)
    );
    let body = response.text().await.expect("corpo");
    if poph_server::console::has_bundle() {
        assert!(
            body.contains("<div id=\"root\">"),
            "without the SPA mount point: {body}"
        );
    } else {
        assert!(
            body.contains("Console not compiled"),
            "without a bundle, the page explains how to generate it: {body}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_route_falls_back_to_index() {
    let scenario = Scenario::new().await;
    let root = scenario.get("/").await.text().await.expect("corpo da raiz");
    for route in [
        "/orgs",
        "/orgs/algum-id",
        "/login",
        "/qualquer/rota/profunda",
    ] {
        let response = scenario.get(route).await;
        assert_eq!(response.status(), StatusCode::OK, "route {route}");
        assert!(kind(&response).starts_with("text/html"), "route {route}");
        let body = response.text().await.expect("corpo");
        assert_eq!(body, root, "a rota {route} tem de servir o index.html");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_asset_is_not_page() {
    let scenario = Scenario::new().await;
    let response = scenario.get("/assets/nao-existe.js").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(
        kind(&response).starts_with("application/json"),
        "veio `{}`",
        kind(&response)
    );
    let body: serde_json::Value = response.json().await.expect("error JSON");
    assert_eq!(body["code"], "not_found");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_routes_are_not_shadowed() {
    let scenario = Scenario::new().await;

    let api = scenario.get("/admin/v1/orgs").await;
    assert_eq!(api.status(), StatusCode::UNAUTHORIZED);
    assert!(kind(&api).starts_with("application/json"));

    let missing = scenario.get("/admin/v1/nao-existe").await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    assert!(kind(&missing).starts_with("application/json"));
    let body: serde_json::Value = missing.json().await.expect("error JSON");
    assert_eq!(body["code"], "not_found");
    assert_eq!(body["details"]["path"], "/admin/v1/nao-existe");

    let health = scenario.get("/healthz").await;
    assert_eq!(health.status(), StatusCode::OK);
    assert!(kind(&health).starts_with("application/json"));

    let metrics = scenario.get("/metrics").await;
    assert_eq!(metrics.status(), StatusCode::OK);
    assert!(
        kind(&metrics).starts_with("text/plain"),
        "veio `{}`",
        kind(&metrics)
    );

    let webhook = scenario.get("/webhook/evolution/org/instancia").await;
    assert_ne!(webhook.status(), StatusCode::OK);
    assert!(kind(&webhook).starts_with("application/json"));

    let openapi = scenario.get("/admin/v1/openapi.json").await;
    assert_eq!(openapi.status(), StatusCode::OK);
    assert!(kind(&openapi).starts_with("application/json"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn non_get_method_does_not_get_console() {
    let scenario = Scenario::new().await;
    let response = scenario
        .client
        .request(Method::POST, scenario.url("/orgs"))
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .expect("POST /orgs");
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(kind(&response).starts_with("application/json"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sofa_ui_fonts_come_from_binary() {
    let scenario = Scenario::new().await;
    let response = scenario
        .get("/res/fonts/IBMPlexSans/latin-400-normal.woff2")
        .await;
    if poph_server::console::has_bundle() {
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(kind(&response), "font/woff2");
        let body = response.bytes().await.expect("corpo da fonte");
        assert!(body.len() > 1_000, "fonte vazia ou truncada");
        assert_eq!(&body[..4], b"wOF2");
    } else {
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(kind(&response).starts_with("application/json"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn security_headers_accompany_page() {
    let scenario = Scenario::new().await;
    let response = scenario.get("/").await;
    let headers = response.headers();
    let csp = headers
        .get("content-security-policy")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    assert_eq!(
        csp,
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob: https:; media-src 'self' blob:; \
         font-src 'self' data:; connect-src 'self'; \
         worker-src 'self'; manifest-src 'self'; \
         frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        "CSP changed outside the expected policy"
    );
    assert_eq!(
        headers
            .get("x-content-type-options")
            .and_then(|value| value.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers
            .get("referrer-policy")
            .and_then(|value| value.to_str().ok()),
        Some("no-referrer")
    );
    assert_eq!(
        headers
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-cache")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pwa_manifest_and_service_worker_are_served_from_the_root() {
    let scenario = Scenario::new().await;
    let manifest = scenario.get("/manifest.webmanifest").await;
    if poph_server::console::has_bundle() {
        assert_eq!(manifest.status(), StatusCode::OK);
        assert_eq!(kind(&manifest), "application/manifest+json");
        let body: serde_json::Value = manifest.json().await.expect("manifest JSON");
        assert_eq!(body["scope"], "/");
        assert_eq!(body["start_url"], "/");
        assert_eq!(body["display"], "standalone");

        let worker = scenario.get("/sw.js").await;
        assert_eq!(worker.status(), StatusCode::OK);
        assert_eq!(kind(&worker), "text/javascript; charset=utf-8");
        let source = worker.text().await.expect("service worker");
        assert!(
            source.contains("notificationclick"),
            "without the click handler"
        );
        assert!(
            source.contains("showNotification"),
            "without the push notification handler"
        );
    } else {
        assert_eq!(manifest.status(), StatusCode::NOT_FOUND);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn public_document_link_is_not_the_console() {
    let scenario = Scenario::new().await;
    let response = scenario.get("/d/unknown-token").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(kind(&response).starts_with("text/html"));
    let headers = response.headers().clone();
    assert_eq!(
        headers
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers
            .get("x-robots-tag")
            .and_then(|value| value.to_str().ok()),
        Some("noindex")
    );
    let body = response.text().await.expect("corpo");
    assert!(body.contains("Link indispon\u{ed}vel"), "{body}");
    assert!(body.contains("Link unavailable"), "{body}");
    assert!(
        !body.contains("<div id=\"root\">"),
        "the Console index answered the link route: {body}"
    );
    assert!(
        !body.contains("Console not compiled"),
        "the Console notice answered the link route: {body}"
    );

    for route in ["/d/", "/d/unknown-token/extra"] {
        let response = scenario.get(route).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "route {route}");
        assert!(
            kind(&response).starts_with("application/json"),
            "route {route} fell into the Console page: `{}`",
            kind(&response)
        );
        let body: serde_json::Value = response.json().await.expect("error JSON");
        assert_eq!(body["code"], "not_found", "route {route}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn head_returns_same_headers_without_body() {
    let scenario = Scenario::new().await;
    let response = scenario
        .client
        .head(scenario.url("/"))
        .send()
        .await
        .expect("HEAD /");
    assert_eq!(response.status(), StatusCode::OK);
    assert!(kind(&response).starts_with("text/html"));
    let body = response.bytes().await.expect("corpo do HEAD");
    assert!(body.is_empty(), "HEAD does not return a body");
}
