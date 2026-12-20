use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::Arc;

use poph_server::ServerState;
use poph_store::Store;
use poph_types::HarnessConfig;
use reqwest::StatusCode;
use serde_json::Value;
use tokio::sync::oneshot;

struct Scenario {
    dir: PathBuf,
    data: PathBuf,
}

impl Scenario {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("poph-token-api-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let data = dir.join("dados");
        fs::create_dir_all(&data).expect("pasta de dados");
        Self { dir, data }
    }

    fn poph(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_poph"))
            .args(args)
            .current_dir(&self.dir)
            .env_clear()
            .env("POPH_DATA_DIRECTORY", &self.data)
            .output()
            .expect("executa o poph")
    }

    fn create_org(&self, slug: &str) -> String {
        let output = self.poph(&[
            "--offline",
            "org",
            "create",
            "--name",
            &format!("Org {slug}"),
            "--slug",
            slug,
            "--json",
        ]);
        assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
        json(&output)["org"]["id"]
            .as_str()
            .expect("id da org")
            .to_owned()
    }

    fn create_token(&self, slug: &str) -> String {
        let output = self.poph(&[
            "--offline",
            "--org",
            slug,
            "token",
            "create",
            "--label",
            "api",
            "--json",
        ]);
        assert_eq!(exit_code(&output), 0, "{}", text(&output.stderr));
        json(&output)["valor_do_token"]
            .as_str()
            .expect("valor do token")
            .to_owned()
    }

    async fn start_server(&self) -> (String, oneshot::Sender<()>) {
        let mut config = HarnessConfig::default();
        config.data.directory = self.data.clone();
        config.validate().expect("valid configuration");
        let store = Arc::new(Store::open(&config).expect("abre o banco"));
        let state = ServerState::new(store, config).expect("estado do servidor");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral port");
        let address = listener.local_addr().expect("local address");
        let (disable, shutdown) = oneshot::channel();
        tokio::spawn(async move {
            let _ = poph_server::serve_at(listener, state, async {
                let _ = shutdown.await;
            })
            .await;
        });
        let client = reqwest::Client::new();
        let base = format!("http://{address}");
        let started = std::time::Instant::now();
        loop {
            match client.get(format!("{base}/healthz")).send().await {
                Ok(response) if response.status().is_success() => break,
                _ if started.elapsed() < std::time::Duration::from_secs(10) => {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
        (base, disable)
    }
}

impl Drop for Scenario {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn exit_code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn json(output: &Output) -> Value {
    serde_json::from_str(&text(&output.stdout))
        .unwrap_or_else(|error| panic!("output is not JSON ({error}): {}", text(&output.stdout)))
}

async fn request(client: &reqwest::Client, url: &str, token: &str) -> (StatusCode, Value) {
    let response = client
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .expect("pedido HTTP");
    let status = response.status();
    let json = response.json().await.unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test(flavor = "multi_thread")]
async fn token_created_by_cli_authenticates_against_api() {
    let scenario = Scenario::new("e2e");
    let org_id = scenario.create_org("test-store");
    let other_org = scenario.create_org("other-store");
    let token = scenario.create_token("test-store");

    let rest = token.strip_prefix("poph_").expect("prefixo poph_");
    let (id, secret) = rest.split_once('_').expect("uuid e segredo");
    assert!(id.len() == 36 && secret.len() >= 20, "valor: {token}");
    assert!(!other_org.is_empty() && !org_id.is_empty());

    let (base, disable) = scenario.start_server().await;
    let client = reqwest::Client::new();

    let (status, body) = request(&client, &format!("{base}/admin/v1/orgs"), &token).await;
    assert_eq!(status, StatusCode::OK, "listar orgs: {body}");
    let orgs = body["items"].as_array().expect("lista de orgs");
    assert_eq!(orgs.len(), 1, "an org token saw more than one org: {body}");
    assert_eq!(orgs[0]["id"].as_str(), Some(org_id.as_str()));

    let (status, _) = request(&client, &format!("{base}/admin/v1/orgs/{org_id}"), &token).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = request(
        &client,
        &format!("{base}/admin/v1/orgs/{other_org}"),
        &token,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "other org: {body}");

    let wrong = format!("poph_{id}_wrong-secret-not-the-right-one");
    let (status, _) = request(&client, &format!("{base}/admin/v1/orgs"), &wrong).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let missing = format!("poph_01920000-0000-7000-8000-000000000000_{secret}");
    let (status, _) = request(&client, &format!("{base}/admin/v1/orgs"), &missing).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let list = scenario.poph(&[
        "--offline",
        "--org",
        "test-store",
        "token",
        "list",
        "--json",
    ]);
    assert_eq!(exit_code(&list), 0, "{}", text(&list.stderr));
    assert!(
        !text(&list.stdout).contains(secret),
        "o segredo vazou na lista: {}",
        text(&list.stdout)
    );
    let show = scenario.poph(&[
        "--offline",
        "--org",
        "test-store",
        "token",
        "show",
        id,
        "--json",
    ]);
    assert_eq!(exit_code(&show), 0, "{}", text(&show.stderr));
    assert!(!text(&show.stdout).contains(secret));

    let _ = disable.send(());
}

#[test]
fn cli_token_create_and_list_carry_level_and_audience() {
    let scenario = Scenario::new("levels");
    let org_id = scenario.create_org("level-store");
    assert!(!org_id.is_empty());

    let created = scenario.poph(&[
        "--offline",
        "--org",
        "level-store",
        "token",
        "create",
        "--label",
        "mcp read",
        "--level",
        "read",
        "--audience",
        "mcp",
        "--json",
    ]);
    assert_eq!(exit_code(&created), 0, "{}", text(&created.stderr));
    let created_json = json(&created);
    assert_eq!(created_json["token"]["access_level"], "read");
    assert_eq!(created_json["token"]["audience"], "mcp");
    let value = created_json["valor_do_token"]
        .as_str()
        .expect("token value")
        .to_owned();

    let listed = scenario.poph(&[
        "--offline",
        "--org",
        "level-store",
        "token",
        "list",
        "--json",
    ]);
    assert_eq!(exit_code(&listed), 0, "{}", text(&listed.stderr));
    let listed_json = json(&listed);
    let tokens = listed_json["tokens"].as_array().expect("tokens");
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["access_level"], "read");
    assert_eq!(tokens[0]["audience"], "mcp");
    assert!(!text(&listed.stdout).contains(&value));

    let plain = scenario.poph(&["--offline", "--org", "level-store", "token", "list"]);
    assert_eq!(exit_code(&plain), 0, "{}", text(&plain.stderr));
    let plain_text = text(&plain.stdout);
    assert!(plain_text.contains("read"), "{plain_text}");
    assert!(plain_text.contains("mcp"), "{plain_text}");
    assert!(!plain_text.contains(&value), "{plain_text}");

    let default = scenario.poph(&[
        "--offline",
        "--org",
        "level-store",
        "token",
        "create",
        "--label",
        "default api",
        "--json",
    ]);
    assert_eq!(exit_code(&default), 0, "{}", text(&default.stderr));
    let default_json = json(&default);
    assert!(default_json["token"]["access_level"].is_null());
    assert_eq!(default_json["token"]["audience"], "api");
}
