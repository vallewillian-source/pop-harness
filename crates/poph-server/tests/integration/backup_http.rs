use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, SaltString};
use poph_server::{CipherKey, ServerState};
use poph_store::{
    AddressBookName, ContactObservation, Direction, IntegrationOwner, NewAgent, NewConversation,
    NewMessage, ObservationSource, Origin, Role, Store,
};
use poph_types::config::GlobalTokenConfig;
use poph_types::{HarnessConfig, IntegrationId, OrgId};
use rand_core::OsRng;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::oneshot;

const TOKEN_GLOBAL: &str = "pophg_teste-global-hr48e1";
const CIPHER_KEY: &str = "chave-de-teste-hr48e1";
const SENTINEL_SECRET: &str = "SENTINELA-SEGREDO-hr48e1";

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89";

fn hash_argon2(value: &str) -> String {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(value.as_bytes(), &sal)
        .expect("hash argon2")
        .to_string()
}

struct Scenario {
    base: String,
    client: Client,
    folder: PathBuf,
    store: Arc<Store>,
    disable: Option<oneshot::Sender<()>>,
}

impl Scenario {
    async fn new(label: &str) -> Self {
        Self::with_model(label, false).await
    }

    async fn with_model(label: &str, with_model: bool) -> Self {
        let timestamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let folder = std::env::temp_dir().join(format!(
            "poph-backup-http-{label}-{}-{timestamp}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("dados")).expect("data folder");
        if with_model && model_installed() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(repo_models_folder(), folder.join("dados").join("models"))
                .expect("enables the models folder");
        }

        let mut config = HarnessConfig::default();
        config.data.directory = folder.join("dados");
        config.server.port = 7480;
        config.admin.global_tokens = vec![GlobalTokenConfig {
            label: "teste".to_owned(),
            hash: hash_argon2(TOKEN_GLOBAL),
        }];
        config.validate().expect("valid configuration");

        let store = Arc::new(Store::open(&config).expect("opens the database"));
        let key = CipherKey::derive(CIPHER_KEY).expect("cipher key");
        let state = ServerState::new(Arc::clone(&store), config)
            .expect("server state")
            .with_encryption_key(Some(key));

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

        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client");
        let scenario = Self {
            base: format!("http://{address}"),
            client,
            folder,
            store,
            disable: Some(disable),
        };
        scenario.wait_boot().await;
        scenario
    }

    async fn wait_boot(&self) {
        let start = Instant::now();
        loop {
            match self
                .client
                .get(format!("{}/healthz", self.base))
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => return,
                _ if start.elapsed() < Duration::from_secs(20) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                other => panic!("server did not start: {other:?}"),
            }
        }
    }

    fn store(&self) -> &Store {
        &self.store
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = self.client.request(method, self.url(path));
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

    async fn download_backup(&self, org: &str, token: &str, query: &str) -> (StatusCode, Backups) {
        let response = self
            .client
            .get(self.url(&format!("/admin/v1/orgs/{org}/backup{query}")))
            .bearer_auth(token)
            .send()
            .await
            .expect("HTTP request");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.bytes().await.expect("corpo").to_vec();
        (status, Backups { headers, bytes })
    }

    async fn import(&self, org: &str, token: &str, bytes: &[u8]) -> (StatusCode, Value) {
        self.import_with(org, token, bytes, "").await
    }

    async fn import_with(
        &self,
        org: &str,
        token: &str,
        bytes: &[u8],
        query: &str,
    ) -> (StatusCode, Value) {
        let response = self
            .client
            .post(self.url(&format!("/admin/v1/orgs/{org}/backup/import{query}")))
            .bearer_auth(token)
            .header("content-type", "application/json")
            .body(bytes.to_vec())
            .send()
            .await
            .expect("HTTP request");
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let json = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    async fn create_org(&self, name: &str, slug: &str) -> Value {
        let (status, body) = self
            .send(
                Method::POST,
                "/admin/v1/orgs",
                TOKEN_GLOBAL,
                Some(json!({ "name": name, "slug": slug })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create org: {body}");
        body
    }

    async fn create_token(&self, org_id: &str, label: &str) -> String {
        let (status, body) = self
            .send(
                Method::POST,
                &format!("/admin/v1/orgs/{org_id}/tokens"),
                TOKEN_GLOBAL,
                Some(json!({ "label": label })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "create token: {body}");
        body["value"].as_str().expect("token value").to_owned()
    }

    async fn create(&self, path: &str, token: &str, body: Value) -> Value {
        let (status, json) = self.send(Method::POST, path, token, Some(body)).await;
        assert_eq!(status, StatusCode::CREATED, "{path}: {json}");
        json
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

struct Backups {
    headers: reqwest::header::HeaderMap,
    bytes: Vec<u8>,
}

impl Backups {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).expect("backup file is JSON")
    }

    fn header(&self, name: &str) -> String {
        self.headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_owned()
    }
}

fn repo_models_folder() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/models"))
}

fn model_installed() -> bool {
    let models = repo_models_folder();
    models.join("model_int8.onnx").is_file() && models.join("tokenizer.json").is_file()
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or("")
}

async fn build_org(c: &Scenario, slug: &str) -> (String, String, Value) {
    let org = c.create_org(&format!("Org {slug}"), slug).await;
    let id = org["id"].as_str().unwrap().to_owned();
    let token = c.create_token(&id, slug).await;
    let root = format!("/admin/v1/orgs/{id}");
    let agent = c
        .create(
            &format!("{root}/agents"),
            &token,
            json!({"name": "Bia", "slug": format!("bia-{slug}")}),
        )
        .await;
    let agent_id = agent["id"].as_str().unwrap().to_owned();
    c.create(
        &format!("{root}/agents/{agent_id}/instructions"),
        &token,
        json!({"markdown": "Answer with sympathy."}),
    )
    .await;
    let category = c
        .create(
            &format!("{root}/categories"),
            &token,
            json!({"name": format!("Categoria {slug}")}),
        )
        .await;
    c.create(
        &format!("{root}/departments"),
        &token,
        json!({"name": format!("Departamento {slug}")}),
    )
    .await;
    c.create(
        &format!("{root}/products"),
        &token,
        json!({"name": format!("Produto {slug}"), "price_cents": 1234, "category_id": category["id"]}),
    )
    .await;
    let group = c
        .create(
            &format!("{root}/knowledge"),
            &token,
            json!({"name": format!("Grupo {slug}")}),
        )
        .await;
    c.create(
        &format!("{root}/knowledge/{}/items", group["id"].as_str().unwrap()),
        &token,
        json!({"title": "Prazo de entrega", "content": "The deadline is 5 business days."}),
    )
    .await;
    let (status, link) = c
        .send(
            Method::POST,
            &format!(
                "{root}/agents/{agent_id}/knowledge/{}",
                group["id"].as_str().unwrap()
            ),
            &token,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "group link: {link}");
    let cifrado = CipherKey::derive(CIPHER_KEY)
        .expect("chave")
        .cifrar(&std::collections::BTreeMap::from([(
            "token".to_owned(),
            SENTINEL_SECRET.to_owned(),
        )]))
        .expect("cipher");
    c.store()
        .create_integration_with_config(
            id.parse().expect("org id"),
            agent_id.parse().expect("agent id"),
            "eco".to_owned(),
            "active".to_owned(),
            json!({"instance": "bia"}),
            Some(cifrado),
        )
        .expect("integration with secret");
    let response = c
        .client
        .post(c.url(&format!(
            "{root}/agents/{agent_id}/files?filename=catalogo.png"
        )))
        .bearer_auth(&token)
        .header("content-type", "application/octet-stream")
        .body(PNG.to_vec())
        .send()
        .await
        .expect("upload");
    assert_eq!(response.status(), StatusCode::CREATED, "file upload");
    let file: Value = response.json().await.expect("file json");
    (id, token, file)
}

#[tokio::test]
async fn export_returns_org_file_without_secret_or_path() {
    let c = Scenario::new("exporta").await;
    let (org, token, file) = build_org(&c, "origem").await;

    let (status, downloaded_file) = c.download_backup(&org, &token, "").await;
    assert_eq!(status, StatusCode::OK, "{}", downloaded_file.text());
    assert_eq!(downloaded_file.header("content-type"), "application/json");
    assert_eq!(downloaded_file.header("x-content-type-options"), "nosniff");
    let disposition = downloaded_file.header("content-disposition");
    assert!(
        disposition.starts_with("attachment; filename=\"origem-backup-"),
        "disposition: {disposition}"
    );
    assert!(
        disposition.ends_with(".json\""),
        "disposition: {disposition}"
    );

    let document = downloaded_file.json();
    assert_eq!(document["format"], "poph-backup-org");
    assert_eq!(document["format_version"], 2);
    assert_eq!(document["source_org"]["id"], org.as_str());
    assert_eq!(document["source_org"]["slug"], "origem");
    assert_eq!(document["with_conversations"], false);
    for table in [
        "conversations",
        "messages",
        "turns",
        "outbox",
        "inbox",
        "attachments",
        "carts",
        "cart_items",
    ] {
        assert!(
            document["tables"].get(table).is_none(),
            "table `{table}` should not be in the file when the conversations are not included"
        );
    }
    assert_eq!(document["tables"]["agents"].as_array().unwrap().len(), 1);
    assert_eq!(document["tables"]["products"].as_array().unwrap().len(), 1);
    let integration = &document["tables"]["integrations"][0];
    assert_eq!(integration["has_secret"], true);
    assert_eq!(integration["secret_fields"], json!(["token"]));
    assert_eq!(
        document["tables"]["file_library"][0]["sha256"],
        file["sha256"]
    );
    assert!(!document["blobs"].as_array().unwrap().is_empty());

    let raw = downloaded_file.text();
    for forbidden in [
        SENTINEL_SECRET,
        "secrets_enc",
        "blob_path",
        "blobs/",
        CIPHER_KEY,
    ] {
        assert!(
            !raw.contains(forbidden),
            "the exported file may not contain `{forbidden}`"
        );
    }

    let conversation = c
        .store()
        .conversations()
        .create(
            org.parse().expect("org id"),
            poph_store::NewConversation {
                agent_id: document["tables"]["agents"][0]["id"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .expect("agent id"),
                integration_id: None,
                channel: "cli".into(),
                external_peer: None,
                target_department: None,
            },
        )
        .expect("conversa");
    c.store()
        .messages()
        .write(
            org.parse().expect("org id"),
            poph_store::NewMessage {
                conversation_id: conversation.id,
                direction: poph_store::Direction::Inbound,
                role: poph_store::Role::User,
                text: "how are you?".to_owned(),
                attachments_json: "[]".to_owned(),
                external_id: None,
                turn_id: None,
                origin: poph_store::Origin::Agent,
                author_name: None,
            },
        )
        .expect("mensagem");
    let (status, with_conversations) = c
        .download_backup(&org, &token, "?with_conversations=true")
        .await;
    assert_eq!(status, StatusCode::OK);
    let document = with_conversations.json();
    assert_eq!(document["with_conversations"], true);
    assert_eq!(
        document["tables"]["conversations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(document["tables"]["messages"].as_array().unwrap().len(), 1);

    let (status, error) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{org}/backup?with_conversations=talvez"),
            &token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code(&error), "validation_error", "{error}");
}

async fn export_source(label: &str) -> (Vec<u8>, String) {
    let source = Scenario::new(&format!("origem-{label}")).await;
    let (org, token, _) = build_org(&source, "origem").await;
    let (status, file) = source.download_backup(&org, &token, "").await;
    assert_eq!(status, StatusCode::OK, "{}", file.text());
    let sha = file.json()["tables"]["file_library"][0]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    (file.bytes, sha)
}

#[tokio::test]
async fn import_rebuilds_org_keeps_blob_and_does_not_duplicate() {
    let (bytes, sha) = export_source("importa").await;
    let c = Scenario::new("destino-importa").await;

    let target = c.create_org("Destino", "destination").await;
    let target_id = target["id"].as_str().unwrap().to_owned();
    let target_token = c.create_token(&target_id, "destination").await;
    let neighbor = c.create_org("Vizinha", "vizinha").await;
    let neighbor_id = neighbor["id"].as_str().unwrap().to_owned();
    let neighbor_token = c.create_token(&neighbor_id, "vizinha").await;
    let (_, before_neighbor) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{neighbor_id}/agents"),
            &neighbor_token,
            None,
        )
        .await;

    let (status, report) = c.import(&target_id, &target_token, &bytes).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["org"]["id"], target_id.as_str());
    assert_eq!(report["org"]["created"], false);
    assert_eq!(report["with_conversations"], false);
    assert!(
        report["total"].as_u64().unwrap_or(0) > 0,
        "report without a total: {report}"
    );
    assert_eq!(report["secrets_to_reenter"], 1);
    if !model_installed() {
        assert!(
            report["notice"]
                .as_str()
                .is_some_and(|a| a.contains("poph kb reindex")),
            "the reindex warning is missing: {report}"
        );
        assert_eq!(report["index"]["knowledge_base"]["passages"], 0);
    }

    let (_, agents) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents"),
            &target_token,
            None,
        )
        .await;
    assert_eq!(agents["items"].as_array().unwrap().len(), 1, "{agents}");
    let agent = agents["items"][0]["id"].as_str().unwrap().to_owned();
    let (_, products) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/products"),
            &target_token,
            None,
        )
        .await;
    assert_eq!(products["items"].as_array().unwrap().len(), 1);
    let (_, files) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents/{agent}/files"),
            &target_token,
            None,
        )
        .await;
    assert_eq!(files["items"].as_array().unwrap().len(), 1);
    assert_eq!(files["items"][0]["sha256"], sha.as_str());
    let response = c
        .client
        .get(c.url(&format!(
            "/admin/v1/orgs/{target_id}/agents/{agent}/files/{}/content",
            files["items"][0]["id"].as_str().unwrap()
        )))
        .bearer_auth(&target_token)
        .send()
        .await
        .expect("download");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("x-content-sha256")
            .and_then(|v| v.to_str().ok()),
        Some(sha.as_str())
    );
    assert_eq!(
        response.bytes().await.expect("bytes").to_vec(),
        PNG.to_vec()
    );

    let (_, integrations) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents/{agent}/integrations"),
            &target_token,
            None,
        )
        .await;
    let integration = &integrations["items"][0];
    assert_eq!(integration["secrets_filled"], json!([]), "{integration}");
    assert_eq!(integration["configuration"]["instance"], "bia");

    let (status, refusal) = c.import(&target_id, &target_token, &bytes).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(code(&refusal), "import_overwrites");
    assert!(
        refusal["details"]["lines"].as_u64().unwrap_or(0) > 0,
        "{refusal}"
    );
    assert!(
        !refusal["details"]["examples"]
            .as_array()
            .expect("exemplos")
            .is_empty(),
        "{refusal}"
    );
    let (_, agents_after_refusal) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents"),
            &target_token,
            None,
        )
        .await;
    assert_eq!(agents_after_refusal["items"].as_array().unwrap().len(), 1);

    let (status, second) = c
        .import_with(&target_id, &target_token, &bytes, "?overwrite=true")
        .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    let inserted: u64 = second["tables"]
        .as_object()
        .unwrap()
        .values()
        .map(|t| t["inserted"].as_u64().unwrap_or(0))
        .sum();
    assert_eq!(inserted, 0, "the second import inserted a row: {second}");
    let (_, agents_after) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents"),
            &target_token,
            None,
        )
        .await;
    assert_eq!(agents_after["items"].as_array().unwrap().len(), 1);

    let (_, after_neighbor) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{neighbor_id}/agents"),
            &neighbor_token,
            None,
        )
        .await;
    assert_eq!(after_neighbor, before_neighbor);
}

#[tokio::test]
async fn slug_conflict_is_409_and_writes_nothing() {
    let (bytes, _) = export_source("conflito").await;
    let c = Scenario::new("destino-conflito").await;

    let target = c.create_org("Destino", "destination").await;
    let target_id = target["id"].as_str().unwrap().to_owned();
    let target_token = c.create_token(&target_id, "destination").await;
    c.create(
        &format!("/admin/v1/orgs/{target_id}/agents"),
        &target_token,
        json!({"name": "Another Bia", "slug": "bia-origem"}),
    )
    .await;

    let (status, error) = c.import(&target_id, &target_token, &bytes).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(code(&error), "conflict");
    let conflicts = error["details"]["conflicts"]
        .as_array()
        .expect("conflict list");
    assert!(!conflicts.is_empty(), "{error}");
    assert!(
        conflicts[0].as_str().unwrap().contains("bia-origem"),
        "{error}"
    );

    let (status, with_flag) = c
        .import_with(&target_id, &target_token, &bytes, "?overwrite=true")
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{with_flag}");
    assert_eq!(code(&with_flag), "conflict", "{with_flag}");
    assert!(
        !with_flag["details"]["conflicts"]
            .as_array()
            .expect("conflitos")
            .is_empty(),
        "{with_flag}"
    );

    let (_, categories) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/categories"),
            &target_token,
            None,
        )
        .await;
    assert!(categories["items"].as_array().unwrap().is_empty());
    let (_, products) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/products"),
            &target_token,
            None,
        )
        .await;
    assert!(products["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn import_same_instance_other_org_is_409() {
    let c = Scenario::new("mesma-instancia").await;
    let (source, source_token, _) = build_org(&c, "origem").await;
    let (_, file) = c.download_backup(&source, &source_token, "").await;
    let other = c.create_org("Other", "other").await;
    let other_id = other["id"].as_str().unwrap().to_owned();
    let other_token = c.create_token(&other_id, "other").await;

    let (status, error) = c.import(&other_id, &other_token, &file.bytes).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(code(&error), "conflict");
    assert!(
        error["details"]["conflicts"][0]
            .as_str()
            .unwrap_or("")
            .contains("already exists in this instance"),
        "{error}"
    );
    let (_, categories) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{other_id}/categories"),
            &other_token,
            None,
        )
        .await;
    assert!(categories["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn import_that_would_update_rows_is_refused_without_overwrite() {
    let c = Scenario::new("sobrescreve").await;
    let (org, token, _) = build_org(&c, "sobrescreve").await;
    let root = format!("/admin/v1/orgs/{org}");
    let (status, file) = c.download_backup(&org, &token, "").await;
    assert_eq!(status, StatusCode::OK, "{}", file.text());
    let bytes = file.bytes;

    let (_, agents) = c
        .send(Method::GET, &format!("{root}/agents"), &token, None)
        .await;
    let agent = agents["items"][0].clone();
    let agent_id = agent["id"].as_str().unwrap().to_owned();
    let version = agent["version"].as_i64().expect("agent version");
    let response = c
        .client
        .patch(c.url(&format!("{root}/agents/{agent_id}")))
        .bearer_auth(&token)
        .header("if-match", version.to_string())
        .json(&json!({"name": "Name After Backup"}))
        .send()
        .await
        .expect("altera o agente");
    assert_eq!(response.status(), StatusCode::OK);

    let (status, error) = c.import(&org, &token, &bytes).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(code(&error), "import_overwrites", "{error}");
    let rows = error["details"]["lines"].as_u64().unwrap_or(0);
    assert!(rows > 0, "{error}");
    let tables = error["details"]["tables"].as_object().expect("tabelas");
    assert_eq!(
        tables.get("agents").and_then(Value::as_u64),
        Some(1),
        "{error}"
    );
    let examples = error["details"]["examples"].as_array().expect("exemplos");
    assert!(!examples.is_empty() && examples.len() <= 5, "{error}");
    assert!(
        examples
            .iter()
            .any(|e| e.as_str().unwrap_or("").starts_with("agents: ")),
        "{error}"
    );
    let sum: u64 = tables.values().filter_map(Value::as_u64).sum();
    assert_eq!(
        sum, rows,
        "the total matches the sum of the tables: {error}"
    );
    let text = error.to_string();
    for forbidden in [SENTINEL_SECRET, "secrets_enc", "blob_path"] {
        assert!(!text.contains(forbidden), "vazou `{forbidden}`: {text}");
    }
    let (_, after) = c
        .send(
            Method::GET,
            &format!("{root}/agents/{agent_id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(
        after["name"], "Name After Backup",
        "the refusal must not have reverted the agent: {after}"
    );

    let (status, invalid) = c.import_with(&org, &token, &bytes, "?overwrite=xyz").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid}");
    assert_eq!(code(&invalid), "validation_error", "{invalid}");

    let (status, report) = c.import_with(&org, &token, &bytes, "?overwrite=true").await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["org"]["id"], org.as_str());
    let inserted: u64 = report["tables"]
        .as_object()
        .unwrap()
        .values()
        .map(|t| t["inserted"].as_u64().unwrap_or(0))
        .sum();
    assert_eq!(inserted, 0, "reimporting does not insert: {report}");
    let updated: u64 = report["tables"]
        .as_object()
        .unwrap()
        .values()
        .map(|t| t["updated"].as_u64().unwrap_or(0))
        .sum();
    assert_eq!(
        updated,
        report["total"].as_u64().expect("total"),
        "{report}"
    );
    let (_, revertido) = c
        .send(
            Method::GET,
            &format!("{root}/agents/{agent_id}"),
            &token,
            None,
        )
        .await;
    assert_eq!(
        revertido["name"], agent["name"],
        "with overwrite the agent goes back to the file value: {revertido}"
    );

    let clean = Scenario::new("sobrescreve-limpa").await;
    let target = clean.create_org("Destino", "destination").await;
    let target_id = target["id"].as_str().unwrap().to_owned();
    let target_token = clean.create_token(&target_id, "destination").await;
    let (status, report) = clean.import(&target_id, &target_token, &bytes).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["total"].as_u64().unwrap_or(0) > 0, "{report}");
}

#[tokio::test]
async fn corrupt_file_and_unknown_version_are_400_without_writing() {
    let c = Scenario::new("corrompido").await;
    let target = c.create_org("Destino", "destination").await;
    let target_id = target["id"].as_str().unwrap().to_owned();
    let token = c.create_token(&target_id, "destination").await;

    let (status, error) = c
        .import(&target_id, &token, b"this is not a backup {")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(code(&error), "invalid_backup");

    let new_version = json!({
        "format": "poph-backup-org",
        "format_version": 99,
        "org": {"id": target_id},
        "tables": {},
        "blobs": [],
    });
    let (status, error) = c
        .import(&target_id, &token, new_version.to_string().as_bytes())
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(code(&error), "invalid_backup");
    assert_eq!(error["details"]["version"], 99);

    let (_, agents) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{target_id}/agents"),
            &token,
            None,
        )
        .await;
    assert!(agents["items"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn requires_token_and_respects_token_org() {
    let c = Scenario::new("escopo").await;
    let org_a = c.create_org("Org A", "org-a").await;
    let org_b = c.create_org("Org B", "org-b").await;
    let (a, b) = (
        org_a["id"].as_str().unwrap().to_owned(),
        org_b["id"].as_str().unwrap().to_owned(),
    );
    let token_a = c.create_token(&a, "a").await;

    let (status, _) = c.download_backup(&b, "", "").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = c.import(&b, "", b"{}").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, error) = c.download_backup(&b, &token_a, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{}", error.text());
    let (status, error) = c.import(&b, &token_a, b"{}").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");
    assert_eq!(code(&error), "forbidden");

    let (status, _) = c.download_backup(&a, &token_a, "").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn body_over_limit_is_413() {
    let c = Scenario::new("limite").await;
    let org = c.create_org("Org", "org-limite").await;
    let id = org["id"].as_str().unwrap().to_owned();
    let token = c.create_token(&id, "limite").await;

    let large = vec![b' '; poph_server::api::LIMIT_IMPORT + 1];
    let (status, error) = c.import(&id, &token, &large).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{error}");
    assert_eq!(code(&error), "payload_too_large");
    assert!(
        error["message"].as_str().unwrap_or("").contains("limit"),
        "{error}"
    );
}

#[tokio::test]
async fn with_model_installed_imported_base_is_searchable() {
    if !model_installed() {
        return;
    }
    let source = Scenario::new("origem-modelo").await;
    let (org, source_token, _) = build_org(&source, "origem").await;
    let (_, file) = source.download_backup(&org, &source_token, "").await;

    let c = Scenario::with_model("modelo", true).await;
    let target = c.create_org("Destino", "destination").await;
    let target_id = target["id"].as_str().unwrap().to_owned();
    let target_token = c.create_token(&target_id, "destination").await;
    let (status, report) = c.import(&target_id, &target_token, &file.bytes).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["notice"].is_null(), "aviso inesperado: {report}");
    assert!(
        report["index"]["knowledge_base"]["passages"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "empty index after the import: {report}"
    );
}

#[tokio::test]
async fn backup_preserves_channel_without_assistant_and_conversation() {
    let source_c = Scenario::new("assistant-less-source").await;
    let source = source_c.create_org("Source", "source-less").await;
    let source_id = source["id"].as_str().unwrap().to_owned();
    let source_token = source_c.create_token(&source_id, "source").await;
    let (status, department) = source_c
        .send(
            Method::POST,
            &format!("/admin/v1/orgs/{source_id}/departments"),
            &source_token,
            Some(json!({"name": "Support"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{department}");
    let department_id = department["id"].as_str().unwrap().to_owned();
    let (status, integration) = source_c
        .send(
            Method::POST,
            &format!("/admin/v1/orgs/{source_id}/integrations"),
            &source_token,
            Some(json!({
                "kind": "whatsapp",
                "status": "active",
                "agent_id": null,
                "config_json": {"department_id": department_id},
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{integration}");
    assert!(integration["agent_id"].is_null(), "{integration}");
    let integration_id = integration["id"].as_str().unwrap().to_owned();
    let source_org: poph_types::OrgId = source_id.parse().unwrap();
    let anchor = source_c
        .store()
        .agents()
        .no_assistant_anchor(source_org)
        .expect("read anchor")
        .expect("anchor exists");
    let conversation = source_c
        .store()
        .conversations()
        .create(
            source_org,
            poph_store::NewConversation {
                agent_id: anchor,
                integration_id: Some(integration_id.parse().unwrap()),
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990000".to_owned()),
                target_department: Some(department_id.parse().unwrap()),
            },
        )
        .expect("anchor conversation");
    let conversation_id = conversation.id.to_string();
    let (status, file) = source_c
        .download_backup(&source_id, &source_token, "?with_conversations=true")
        .await;
    assert_eq!(status, StatusCode::OK, "{}", file.text());
    let document = file.json();
    assert_eq!(
        document["tables"]["integrations"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        document["tables"]["conversations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let bytes = file.bytes;
    drop(source_c);

    let c = Scenario::new("assistant-less-destination").await;
    let destination = c.create_org("Destination", "destination-less").await;
    let destination_id = destination["id"].as_str().unwrap().to_owned();
    let destination_token = c.create_token(&destination_id, "destination").await;
    let (status, report) = c.import(&destination_id, &destination_token, &bytes).await;
    assert_eq!(status, StatusCode::OK, "{report}");

    let (status, list) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{destination_id}/integrations"),
            &destination_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let items = list["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{list}");
    assert!(items[0]["agent_id"].is_null(), "{list}");
    assert_eq!(items[0]["id"], integration_id);
    assert_eq!(items[0]["configuration"]["department_id"], department_id);
    let (status, shown) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{destination_id}/integrations/{integration_id}"),
            &destination_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert!(shown["agent_id"].is_null(), "{shown}");
    let (status, detail) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{destination_id}/conversations/{conversation_id}"),
            &destination_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert!(detail["agent_id"].is_null(), "{detail}");
    assert!(detail["agent_name"].is_null(), "{detail}");
    let (status, agents) = c
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{destination_id}/agents"),
            &destination_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{agents}");
    assert!(
        agents["items"]
            .as_array()
            .expect("agents")
            .iter()
            .all(|agent| agent["slug"] != "no-assistant"),
        "{agents}"
    );
}

#[tokio::test]
async fn api_export_omits_personal_contacts_and_records_the_count() {
    let c = Scenario::new("personal-contacts").await;
    let org = c.create_org("Org personal", "personal").await;
    let org_id = org["id"].as_str().unwrap().to_owned();
    let token = c.create_token(&org_id, "personal").await;
    let parsed_org: OrgId = org_id.parse().expect("org id");
    let agent = c
        .store()
        .agents()
        .create(
            parsed_org,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");
    let company: IntegrationId = c
        .store()
        .create_org_integration(
            parsed_org,
            IntegrationOwner::Agent(agent.id),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "company" }),
            None,
        )
        .expect("creates company channel")
        .id
        .parse()
        .expect("integration id");
    let personal: IntegrationId = c
        .store()
        .create_org_integration(
            parsed_org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates personal channel")
        .id
        .parse()
        .expect("integration id");
    let phone_company = "5511999990901";
    let phone_personal = "5511999990902";
    c.store()
        .contacts()
        .apply_observations(
            parsed_org,
            company,
            &[ContactObservation {
                external_key: phone_company.to_owned(),
                phone: Some(phone_company.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Set("Company Secret".to_owned()),
                business_name: None,
                profile_name: Some("Company Profile".to_owned()),
                details: None,
                source: ObservationSource::AddressBookEvent,
                line_phone: None,
                observed_at: 1_800_000_000_000,
            }],
        )
        .expect("applies company contact");
    c.store()
        .contacts()
        .apply_observations(
            parsed_org,
            personal,
            &[ContactObservation {
                external_key: phone_personal.to_owned(),
                phone: Some(phone_personal.to_owned()),
                alias: None,
                address_book_name: AddressBookName::Set("Personal Secret".to_owned()),
                business_name: None,
                profile_name: Some("Personal Profile".to_owned()),
                details: None,
                source: ObservationSource::AddressBookEvent,
                line_phone: None,
                observed_at: 1_800_000_000_000,
            }],
        )
        .expect("applies personal contact");

    let (status, downloaded) = c
        .download_backup(&org_id, &token, "?with_conversations=true")
        .await;
    assert_eq!(status, StatusCode::OK, "{}", downloaded.text());
    let document = downloaded.json();
    assert_eq!(document["personal_contacts_omitted"], 1);
    let contacts = document["tables"]["channel_contacts"]
        .as_array()
        .expect("channel contacts");
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0]["integration_id"], company.to_string());
    let text = downloaded.text();
    assert!(!text.contains(phone_personal), "personal phone in API file");
    assert!(
        !text.contains("Personal Secret"),
        "personal name in API file"
    );
    assert!(
        !text.contains("Personal Profile"),
        "personal profile in API file"
    );
    assert!(text.contains("Company Secret"));

    let mut altered = document.clone();
    altered["tables"]["channel_contacts"][0]["id"] = json!("other-id");
    let bytes = serde_json::to_vec(&altered).expect("serializes");
    let (status, error) = c.import(&org_id, &token, &bytes).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    let body = error.to_string();
    assert!(!body.contains(phone_company), "company phone in refusal");
    assert!(!body.contains("Company Secret"), "company name in refusal");
    assert!(!body.contains(phone_personal), "personal phone in refusal");
    assert!(
        !body.contains("Personal Secret"),
        "personal name in refusal"
    );
}

#[tokio::test]
async fn api_backup_roundtrip_restores_company_saved_name_without_personal_contacts() {
    let c = Scenario::new("roundtrip-contacts").await;
    let org = c.create_org("Org roundtrip", "roundtrip").await;
    let org_id = org["id"].as_str().unwrap().to_owned();
    let token = c.create_token(&org_id, "roundtrip").await;
    let parsed_org: OrgId = org_id.parse().expect("org id");
    let agent = c
        .store()
        .agents()
        .create(
            parsed_org,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");
    let company: IntegrationId = c
        .store()
        .create_org_integration(
            parsed_org,
            IntegrationOwner::Agent(agent.id),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({ "evolution_instance_name": "company" }),
            None,
        )
        .expect("creates company channel")
        .id
        .parse()
        .expect("integration id");
    let personal: IntegrationId = c
        .store()
        .create_org_integration(
            parsed_org,
            IntegrationOwner::Member("user:alice".to_owned()),
            "whatsapp".to_owned(),
            "active".to_owned(),
            json!({}),
            None,
        )
        .expect("creates personal channel")
        .id
        .parse()
        .expect("integration id");
    let phone_company = "5511999990901";
    let phone_personal = "5511999990902";
    for (integration, phone, saved, profile) in [
        (company, phone_company, "Company Secret", "Company Profile"),
        (
            personal,
            phone_personal,
            "Personal Secret",
            "Personal Profile",
        ),
    ] {
        c.store()
            .contacts()
            .apply_observations(
                parsed_org,
                integration,
                &[ContactObservation {
                    external_key: phone.to_owned(),
                    phone: Some(phone.to_owned()),
                    alias: None,
                    address_book_name: AddressBookName::Set(saved.to_owned()),
                    business_name: None,
                    profile_name: Some(profile.to_owned()),
                    details: None,
                    source: ObservationSource::AddressBookEvent,
                    line_phone: None,
                    observed_at: 1_800_000_000_000,
                }],
            )
            .expect("applies contact");
    }

    let (status, downloaded) = c
        .download_backup(&org_id, &token, "?with_conversations=true")
        .await;
    assert_eq!(status, StatusCode::OK, "{}", downloaded.text());
    assert_eq!(downloaded.json()["personal_contacts_omitted"], 1);

    let dest_scenario = Scenario::new("roundtrip-destino").await;
    let dest = dest_scenario
        .create_org("Org destino", "roundtrip-destino")
        .await;
    let dest_id = dest["id"].as_str().unwrap().to_owned();
    let dest_token = dest_scenario.create_token(&dest_id, "destino").await;
    let (status, report) = dest_scenario
        .import(&dest_id, &dest_token, &downloaded.bytes)
        .await;
    assert_eq!(status, StatusCode::OK, "{report}");

    let (status, list) = dest_scenario
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{dest_id}/contacts?integration_id={company}&limit=200"),
            &dest_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let items = list["items"].as_array().expect("restored contacts");
    assert_eq!(items.len(), 1, "{list}");
    assert_eq!(items[0]["name"], "Company Secret");

    let contact_id = items[0]["id"].as_str().expect("restored contact id");
    let (status, detail) = dest_scenario
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{dest_id}/contacts/{contact_id}"),
            &dest_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let rendered = detail.to_string();
    assert!(!rendered.contains("Personal Secret"), "{detail}");
    assert!(!rendered.contains(phone_personal), "{detail}");

    let (status, personal_list) = dest_scenario
        .send(
            Method::GET,
            &format!("/admin/v1/orgs/{dest_id}/contacts?integration_id={personal}&limit=200"),
            &dest_token,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{personal_list}");
}

#[tokio::test]
async fn api_export_omits_personal_conversations_and_records_the_count() {
    let c = Scenario::new("personal-conversations").await;
    let org = c
        .create_org("Org personal conversations", "personal-conv")
        .await;
    let org_id = org["id"].as_str().expect("org id").to_owned();
    let token = c.create_token(&org_id, "personal-conv").await;
    let parsed_org: OrgId = org_id.parse().expect("org id");
    let agent = c
        .store()
        .agents()
        .create(
            parsed_org,
            NewAgent {
                name: "Bia".to_owned(),
                slug: "bia".to_owned(),
                ..NewAgent::default()
            },
        )
        .expect("creates the agent");
    let company = c
        .store()
        .conversations()
        .create(
            parsed_org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990701".to_owned()),
                target_department: None,
            },
        )
        .expect("company conversation");
    let personal = c
        .store()
        .conversations()
        .create(
            parsed_org,
            NewConversation {
                agent_id: agent.id,
                integration_id: None,
                channel: "whatsapp".to_owned(),
                external_peer: Some("5511999990702".to_owned()),
                target_department: None,
            },
        )
        .expect("personal conversation");
    rusqlite::Connection::open(c.store().harness_path())
        .expect("opens database")
        .execute(
            "UPDATE conversations SET personal_owner_id = ?1 WHERE id = ?2",
            rusqlite::params!["user:ana", personal.id.to_string()],
        )
        .expect("sets the personal owner");
    for (conversation, text) in [
        (company.id, "COMPANY-MESSAGE-MARKER"),
        (personal.id, "PERSONAL-MESSAGE-MARKER"),
    ] {
        c.store()
            .messages()
            .write(
                parsed_org,
                NewMessage {
                    conversation_id: conversation,
                    direction: Direction::Inbound,
                    role: Role::User,
                    origin: Origin::Agent,
                    author_name: None,
                    text: text.to_owned(),
                    attachments_json: "[]".to_owned(),
                    external_id: None,
                    turn_id: None,
                },
            )
            .expect("writes the message");
    }

    let (status, downloaded) = c
        .download_backup(&org_id, &token, "?with_conversations=true")
        .await;
    assert_eq!(status, StatusCode::OK, "{}", downloaded.text());
    let document = downloaded.json();
    assert_eq!(document["personal_conversations_omitted"], 1, "{document}");
    let conversations = document["tables"]["conversations"]
        .as_array()
        .expect("conversations");
    assert_eq!(conversations.len(), 1, "{document}");
    assert_eq!(conversations[0]["id"], company.id.to_string());
    let messages = document["tables"]["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1, "{document}");
    assert_eq!(messages[0]["conversation_id"], company.id.to_string());
    let personal_case = c
        .store()
        .cases()
        .by_conversation(parsed_org, personal.id)
        .expect("case query")
        .expect("personal case");
    assert!(
        document["tables"]["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .all(|case| case["conversation_id"] != personal.id.to_string()),
        "{document}"
    );
    let text = downloaded.text();
    assert!(
        !text.contains(&personal_case.id.to_string()),
        "personal case id leaked into the backup file"
    );
    assert!(
        !text.contains("PERSONAL-MESSAGE-MARKER"),
        "personal message text leaked into the backup file"
    );
    assert!(
        !text.contains(&personal.id.to_string()),
        "personal conversation id leaked into the backup file"
    );
    assert!(text.contains("COMPANY-MESSAGE-MARKER"));

    let (status, without) = c.download_backup(&org_id, &token, "").await;
    assert_eq!(status, StatusCode::OK, "{}", without.text());
    assert_eq!(without.json()["personal_conversations_omitted"], 0);
}
