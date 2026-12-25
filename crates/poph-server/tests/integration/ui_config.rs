use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_server::ServerState;
use poph_store::Store;
use poph_types::HarnessConfig;
use poph_types::config::{
    AuthMode, ExternalAuthConfig, GlobalTokenConfig, UiConfig, UiHelpConfig, UiLinkConfig,
    UiModuleConfig,
};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const ADMIN_TOKEN: &str = "pophg_ui-config";

fn hash_argon2(value: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &salt)
        .expect("argon2 hash")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(configure: impl FnOnce(&mut HarnessConfig)) -> Self {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!(
            "poph-ui-config-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "ui-config".to_owned(),
            hash: hash_argon2(ADMIN_TOKEN),
        }];
        configure(&mut config);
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
async fn route_answers_without_token_and_with_an_administrative_token() {
    let scenario = Scenario::new(|_| {}).await;

    let anonymous = scenario
        .client
        .get(scenario.url("/admin/v1/ui-config"))
        .send()
        .await
        .expect("anonymous GET");
    assert_eq!(anonymous.status(), StatusCode::OK);
    assert!(
        kind(&anonymous).starts_with("application/json"),
        "content type: `{}`",
        kind(&anonymous)
    );
    let body: Value = anonymous.json().await.expect("JSON body");
    assert_eq!(
        body,
        json!({
            "product_name": "POP Harness",
            "logo_url": "",
            "login_url": "",
            "plans_url": "",
            "return_param": "return_to",
            "token_param": "token",
            "help": { "text": "", "url": "" },
            "theme": {},
            "links": [],
            "auth_mode": "token",
            "pop_auth": false,
            "pop_flow": false,
            "default_locale": "",
            "max_file_bytes": 104_857_600
        }),
        "defaults of an absent [ui]"
    );

    let authenticated = scenario
        .client
        .get(scenario.url("/admin/v1/ui-config"))
        .bearer_auth(ADMIN_TOKEN)
        .send()
        .await
        .expect("authenticated GET");
    assert_eq!(authenticated.status(), StatusCode::OK);
    let authenticated_body: Value = authenticated.json().await.expect("JSON body");
    assert_eq!(authenticated_body, body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn route_publishes_the_configured_values() {
    let scenario = Scenario::new(|config| {
        config.media.max_file_bytes = 4_194_304;
        config.ui = UiConfig {
            product_name: "Example Clinic".to_owned(),
            logo_url: "https://cdn.example.com/logo.svg".to_owned(),
            login_url: "https://auth.example.com/login".to_owned(),
            plans_url: "https://example.com/plans".to_owned(),
            return_param: "return_to".to_owned(),
            token_param: "access_token".to_owned(),
            help: UiHelpConfig {
                text: "Talk to our support team".to_owned(),
                url: "https://help.example.com".to_owned(),
            },
            theme: [("accent".to_owned(), "#0af".to_owned())]
                .into_iter()
                .collect(),
            links: vec![UiLinkConfig {
                label: "Docs".to_owned(),
                url: "https://docs.example.com".to_owned(),
            }],
            pop_flow: true,
            pop_flow_section: Some("management".to_owned()),
            pop_flow_label: Some(
                [
                    ("en-US".to_owned(), "Example Flows".to_owned()),
                    ("pt-BR".to_owned(), "Exemplo".to_owned()),
                ]
                .into_iter()
                .collect(),
            ),
            default_locale: "pt-BR".to_owned(),
            modules: vec![{
                let mut module = UiModuleConfig::new(
                    "example-module",
                    "example",
                    [
                        ("en-US".to_owned(), "Example".to_owned()),
                        ("pt-BR".to_owned(), "Exemplo".to_owned()),
                    ]
                    .into_iter()
                    .collect(),
                    "grid",
                    "/_example-module/",
                    "/v1/example-module/",
                );
                module.section = Some("management".to_owned());
                module
            }],
        };
    })
    .await;

    let response = scenario
        .client
        .get(scenario.url("/admin/v1/ui-config"))
        .send()
        .await
        .expect("GET");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("JSON body");
    assert_eq!(
        body,
        json!({
            "product_name": "Example Clinic",
            "logo_url": "https://cdn.example.com/logo.svg",
            "login_url": "https://auth.example.com/login",
            "plans_url": "https://example.com/plans",
            "return_param": "return_to",
            "token_param": "access_token",
            "help": {
                "text": "Talk to our support team",
                "url": "https://help.example.com"
            },
            "theme": { "accent": "#0af" },
            "links": [{ "label": "Docs", "url": "https://docs.example.com" }],
            "auth_mode": "token",
            "pop_auth": false,
            "pop_flow": true,
            "pop_flow_section": "management",
            "pop_flow_label": { "en-US": "Example Flows", "pt-BR": "Exemplo" },
            "default_locale": "pt-BR",
            "max_file_bytes": 4_194_304,
            "modules": [{
                "id": "example-module",
                "route": "example",
                "label": { "en-US": "Example", "pt-BR": "Exemplo" },
                "icon": "grid",
                "assets": "/_example-module/",
                "api": "/v1/example-module/",
                "credential": "session",
                "section": "management"
            }]
        })
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn route_publishes_the_pop_auth_flag_of_the_installation() {
    let scenario = Scenario::new(|config| {
        config.auth.mode = AuthMode::TokenAndExternal;
        config.auth.pop_auth = true;
        config.auth.external = ExternalAuthConfig {
            issuer: "https://auth.example.com".to_owned(),
            audience: "pop-harness".to_owned(),
            jwks_url: Some("https://auth.example.com/.well-known/jwks.json".to_owned()),
            ..ExternalAuthConfig::default()
        };
    })
    .await;

    let response = scenario
        .client
        .get(scenario.url("/admin/v1/ui-config"))
        .send()
        .await
        .expect("GET");
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await.expect("JSON body");
    assert_eq!(body["auth_mode"], "token+external");
    assert_eq!(body["pop_auth"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_method_keeps_the_json_error_format() {
    let scenario = Scenario::new(|_| {}).await;
    let response = scenario
        .client
        .request(Method::POST, scenario.url("/admin/v1/ui-config"))
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .expect("POST");
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(kind(&response).starts_with("application/json"));
    let body: Value = response.json().await.expect("error JSON");
    assert_eq!(body["code"], "method_not_allowed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn openapi_publishes_the_route_and_its_schema() {
    let scenario = Scenario::new(|_| {}).await;
    let response = scenario
        .client
        .get(scenario.url("/admin/v1/openapi.json"))
        .send()
        .await
        .expect("openapi");
    assert_eq!(response.status(), StatusCode::OK);
    let document: Value = response.json().await.expect("OpenAPI JSON");

    let operation = &document["paths"]["/admin/v1/ui-config"]["get"];
    assert_eq!(operation["operationId"], "operation_ui_config");
    assert!(
        operation["tags"]
            .as_array()
            .is_some_and(|tags| tags.iter().any(|tag| tag == "operation")),
        "tags: {}",
        operation["tags"]
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/UiConfigJson"
    );
    assert!(document["components"]["schemas"]["UiConfigJson"].is_object());
    assert!(document["components"]["schemas"]["UiHelpJson"].is_object());
    assert!(document["components"]["schemas"]["UiLinkJson"].is_object());
    assert!(document["components"]["schemas"]["UiModuleJson"].is_object());
    let module_schema = &document["components"]["schemas"]["UiModuleJson"];
    for field in [
        "id",
        "route",
        "label",
        "icon",
        "assets",
        "api",
        "credential",
        "section",
    ] {
        assert!(
            module_schema["properties"][field].is_object(),
            "field {field}"
        );
    }
    assert!(document["components"]["schemas"]["UiConfigJson"]["properties"]["modules"].is_object());
    let config_schema = &document["components"]["schemas"]["UiConfigJson"];
    for field in ["pop_flow_section", "pop_flow_label"] {
        assert!(
            config_schema["properties"][field].is_object(),
            "field {field}"
        );
    }
}
